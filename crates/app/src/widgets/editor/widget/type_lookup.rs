//! Finds types and their members in the project's sources and its libraries.

mod by_name;
mod declarations;
mod extensions;
mod steps;

use std::cell::{OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;

use fg_core::{Language, Project};
use fg_extension::{CallTarget, TypeLibrary};
use syntax::{FreeMember, MemberKind, MemberStep, MemberView, ReceiverType, StepKind, Tree, TypeMember, Visibility};

use super::completion_sources::inherited_view;
use crate::free_members::FreeMembers;
use crate::widgets::editor::completion::CompletionItem;

pub(in crate::widgets::editor) use by_name::{StaticMember, TypesByName};
pub(in crate::widgets::editor) use declarations::read_and_parse;
use declarations::{import_of, is_overridden_by};

/// What tells `library` from another one opened later.
pub(super) fn address_of(library: &std::sync::Arc<dyn TypeLibrary>) -> usize {
    std::sync::Arc::as_ptr(library).addr()
}

/// Where the types a file uses are told, apart from the file itself.
#[derive(Clone, Copy)]
pub(super) struct KnownTypes<'a> {
    pub(super) project: Option<&'a Project>,
    pub(super) library: Option<&'a dyn TypeLibrary>,
    pub(super) free_members: &'a FreeMembers,
    /// The file being edited, whose text on disk may be an old one.
    pub(super) path: &'a Path,
}

/// How many members are followed to a receiver's type. Bounded, as two can each
/// be given the other's value, and a lambda's value is followed again for each
/// one after it.
const MAX_MEMBER_STEPS: usize = 256;

/// How many types those of one file may extend for the names they have to be
/// looked for.
const MAX_ANCESTORS: usize = 200;

/// How many types a type's inherited members are looked for in.
const MAX_SUPERTYPES: usize = 32;

pub(in crate::widgets::editor) struct ParsedFile {
    pub language: Language,
    pub tree: Tree,
    pub source: String,
}

/// Where a type's members are told.
#[derive(Clone)]
pub(super) enum TypePlace {
    /// Its declaration in a source of the project.
    Source { type_name: String, file: Rc<ParsedFile> },
    /// A library that has a type of this name. The project's types among its
    /// arguments are names of `file`.
    Library { type_name: String, file: Rc<ParsedFile> },
}

impl TypePlace {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Source { type_name, file }, Self::Source { type_name: name, file: other }) => type_name == name && Rc::ptr_eq(file, other),
            (Self::Library { type_name, .. }, Self::Library { type_name: name, .. }) => type_name == name,
            _ => false,
        }
    }

    /// `is`, whatever the type arguments.
    fn is_of_type(&self, other: &Self) -> bool {
        let without_arguments = |place: &Self| match place.clone() {
            Self::Source { type_name, file } => Self::Source { type_name: before_arguments(&type_name), file },
            Self::Library { type_name, file } => Self::Library { type_name: before_arguments(&type_name), file },
        };
        without_arguments(self).is(&without_arguments(other))
    }
}

pub(super) fn before_arguments(type_name: &str) -> String {
    type_name.split('<').next().unwrap_or_default().to_string()
}

/// A type whose members another has.
struct Ancestor {
    place: TypePlace,
    /// Set where the other does not extend it, but hands calls on to one: only
    /// the methods are its own too, and none of these.
    delegate: Option<Rc<Vec<TypeMember>>>,
}

impl Ancestor {
    /// Those of its `members` that the other has too.
    fn handed_on(&self, mut members: Vec<TypeMember>) -> Vec<TypeMember> {
        if let Some(excluded) = &self.delegate {
            members.retain(|member| member.kind == MemberKind::Method && !excluded.iter().any(|known| is_overridden_by(member, known)));
        }
        members
    }

    /// Whether the other has `step` where this one does.
    fn hands_on(&self, step: &MemberStep) -> bool {
        let Some(excluded) = &self.delegate else { return true };
        let is_it = |known: &TypeMember| known.name == step.name && Some(known.params.len()) == step.arguments;
        step.arguments.is_some() && !excluded.iter().any(is_it)
    }
}

/// Finds the types dot-completion goes through in the project's files and its
/// libraries.
pub(super) struct TypeLookup<'a> {
    /// Of the file being edited, whose words the members are listed in.
    reader: Language,
    known: KnownTypes<'a>,
    /// The functions and properties the edited file declares outside of any
    /// type.
    edited_free_members: OnceCell<Vec<FreeMember>>,
    /// The files gone through, by the name of the type each was looked up for,
    /// `None` when the project has none. The one being edited comes first.
    files: RefCell<Vec<(String, Option<Rc<ParsedFile>>)>>,
    /// What `this` is in each function asked about (`StepKind::This`).
    functions: RefCell<Vec<ThisIn>>,
    /// What the last function found that says what `this` is in another has to
    /// be imported by.
    to_import: RefCell<Option<String>>,
    /// The byte of the edited file that is asked about.
    at: Option<usize>,
    /// Each `this` there, once all are found.
    around: RefCell<Option<Rc<Vec<Found>>>>,
    /// What each type gone through has for values of others, by where it is told
    /// of.
    extending_in: RefCell<Vec<(TypePlace, Rc<Vec<FreeMember>>)>>,
    /// What each type that others hold is, by its name.
    up_from_names: RefCell<Vec<(String, Vec<String>)>>,
}

/// A type, and where its members are told.
type Found = (ReceiverType, Vec<TypePlace>);

/// What `this` is in the function that starts at byte `at` of `file`.
struct ThisIn {
    file: Rc<ParsedFile>,
    at: usize,
    /// `None` while it is looked for.
    told: Option<Option<Found>>,
    /// What `file` has to import for that: `http { }` calls an `invoke`.
    import: Option<String>,
}

/// How many functions in each other are looked at for what `this` is in the
/// innermost.
const MAX_FUNCTIONS: usize = 40;

impl<'a> TypeLookup<'a> {
    pub(super) fn new(
        reader: Language,
        known: KnownTypes<'a>,
        edited: Rc<ParsedFile>,
    ) -> Self {
        Self {
            reader,
            known,
            edited_free_members: OnceCell::new(),
            files: RefCell::new(vec![(String::new(), Some(edited))]),
            functions: RefCell::default(),
            to_import: RefCell::default(),
            at: None,
            around: RefCell::default(),
            extending_in: RefCell::default(),
            up_from_names: RefCell::default(),
        }
    }

    /// Also finds what only extends a type where `this` is what it is at byte
    /// `at` of the edited file.
    pub(super) fn seen_from(self, at: usize) -> Self {
        Self { at: Some(at), ..self }
    }

    /// The type at the end of `found.steps`, and where its members are told,
    /// nowhere when neither the project nor a library has it. `found` is an
    /// answer about `asked`. `None` when a member on the way is not found,
    /// whichever of the types it may be is meant.
    pub(super) fn follow(
        &self,
        found: ReceiverType,
        asked: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<Found> {
        found.each().into_iter().find_map(|found| self.follow_one(found, asked, steps_left))
    }

    /// The members of what `found`, an answer about the file `edited`, leads
    /// to, with what the project and its libraries add to that type. `None` for
    /// a type that is not found.
    pub(super) fn offered(&self, found: ReceiverType, edited: &Rc<ParsedFile>) -> Option<Vec<CompletionItem>> {
        let mut steps_left = MAX_MEMBER_STEPS;
        let (mut resolved, places) = self.follow(found, edited, &mut steps_left)?;
        resolved.view = self.view_of(&resolved, &places);

        let own: Vec<TypeMember> = places.iter().flat_map(|place| self.members(place, resolved.view)).collect();
        let inherited_view = inherited_view(resolved.view);
        let extending = match resolved.view {
            MemberView::Inside | MemberView::Outside => self.extending(&resolved, &places, edited),
            _ => Vec::new(),
        };
        let mut members = own;
        if let Some(view) = inherited_view {
            let own_places = places.len();
            for ancestor in self.up_from(places).skip(own_places) {
                let view = if ancestor.delegate.is_some() { MemberView::Outside } else { view };
                let mut inherited = ancestor.handed_on(self.members(&ancestor.place, view));
                inherited.retain(|member| !members.iter().any(|own| is_overridden_by(member, own)));
                members.extend(inherited);
            }
        }

        self.tell_lambdas(&mut members, edited);

        // A type's own member is the one meant.
        let extending = extending.into_iter().filter(|(free, _)| !members.iter().any(|own| is_overridden_by(&free.member, own)));
        let extending: Vec<CompletionItem> =
            extending.map(|(free, import)| CompletionItem { import, ..CompletionItem::of_member(free.member) }).collect();
        Some(members.into_iter().map(CompletionItem::of_member).chain(extending).collect())
    }

    /// How the members of `found`, told of in `places`, are seen: by the name of
    /// a type in a language that hands them down, those it inherits too.
    fn view_of(&self, found: &ReceiverType, places: &[TypePlace]) -> MemberView {
        let hands_down = |place: &TypePlace| matches!(place, TypePlace::Source { file, .. } if file.language != self.reader && syntax::hands_down_statics(file.language));
        match found.view {
            MemberView::Static if places.first().is_some_and(hands_down) => MemberView::StaticWithInherited,
            view => view,
        }
    }

    /// What `this` is in the function that starts at byte `at` of `file`. Each is
    /// followed once: a name in it may be a member of any `this` around it, which
    /// is told by a function that may be one of any around that.
    fn this_in_function(&self, file: &Rc<ParsedFile>, at: usize) -> Option<Found> {
        let known = |functions: &[ThisIn]| functions.iter().position(|known| Rc::ptr_eq(&known.file, file) && known.at == at);
        let mut functions = self.functions.borrow_mut();
        if let Some(known) = known(&functions) {
            return functions[known].told.clone()?;
        }
        if functions.iter().filter(|known| known.told.is_none()).count() >= MAX_FUNCTIONS {
            return None;
        }
        functions.push(ThisIn { file: file.clone(), at, told: None, import: None });
        drop(functions);
        let this = syntax::this_in_function(&file.tree, &file.source, file.language, at);
        let of_other = self.to_import.take();
        let told = this.and_then(|this| self.follow(this, file, &mut MAX_MEMBER_STEPS.clone()));
        let import = self.to_import.replace(of_other);
        let mut functions = self.functions.borrow_mut();
        let known = known(&functions).expect("added above");
        functions[known].told = Some(told.clone());
        functions[known].import = import;
        told
    }

    /// What the edited file has to import for `receiver`, what `this` is in a
    /// function around, to be that.
    pub(super) fn import_of_this(&self, receiver: &ReceiverType) -> Option<String> {
        let Some(StepKind::This { at }) = receiver.steps.first().map(|step| &step.kind) else { return None };
        let (functions, edited) = (self.functions.borrow(), self.edited());
        let known = functions.iter().find(|known| known.at == *at && Rc::ptr_eq(&known.file, &edited))?;
        known.told.as_ref()?.as_ref()?;
        known.import.clone()
    }

    /// Keeps what `written_in` has to import `free` by, a function that `step`
    /// asks for what `this` is in the one it is given.
    fn keep_import(&self, step: &MemberStep, free: &FreeMember, written_in: &ParsedFile) {
        if matches!(step.kind, StepKind::LambdaReceiver { .. }) {
            *self.to_import.borrow_mut() = import_of(free, written_in);
        }
    }

    /// Everything that `target`, an answer about `asked`, may call.
    pub(super) fn overloads(&self, target: CallTarget, asked: &Rc<ParsedFile>) -> Vec<TypeMember> {
        let name = target.name;
        let mut steps_left = MAX_MEMBER_STEPS;
        let Some((mut owner, places)) = self.follow(target.owner, asked, &mut steps_left) else { return Vec::new() };
        owner.view = self.view_of(&owner, &places);
        let named = |place: &TypePlace, view: MemberView| match place {
            TypePlace::Source { .. } => {
                // `this(1)` calls the constructor by another name.
                let is_it = |member: &TypeMember| member.kind == MemberKind::Method && (view == MemberView::Constructors || member.name == name);
                self.members(place, view).into_iter().filter(is_it).collect()
            }
            TypePlace::Library { type_name, .. } => {
                self.known.library.map(|library| library.overloads(self.reader.id(), type_name, view, &name)).unwrap_or_default()
            }
        };
        let mut found: Vec<TypeMember> = Vec::new();
        let mut add = |members: Vec<TypeMember>| {
            for member in members {
                let types = |member: &TypeMember| member.params.iter().map(|(type_, _)| type_.clone()).collect::<Vec<_>>();
                if !found.iter().any(|known| types(known) == types(&member)) {
                    found.push(member);
                }
            }
        };
        places.iter().for_each(|place| add(named(place, owner.view)));
        if let Some(view) = inherited_view(owner.view) {
            for ancestor in self.up_from(places.clone()).skip(places.len()) {
                let view = if ancestor.delegate.is_some() { MemberView::Outside } else { view };
                add(ancestor.handed_on(named(&ancestor.place, view)));
            }
            let extending = self.extending(&owner, &places, asked).into_iter().map(|(free, _)| free.member);
            add(extending.filter(|member| member.kind == MemberKind::Method && member.name == name).collect());
        }
        found
    }

    /// The functions `name` that files declare outside of any type: those
    /// `reading` can call as it is, else those it has to import first.
    pub(super) fn free_overloads(&self, name: &str, reading: &ParsedFile) -> Vec<TypeMember> {
        let is_it = |free: &FreeMember| free.extends.is_empty() && free.member.kind == MemberKind::Method && free.member.name == name;
        let named = self.free_members(reading.language).map(|(_, free)| free).filter(|free| is_it(free));
        let (at_hand, others): (Vec<&FreeMember>, Vec<&FreeMember>) = named.partition(|free| import_of(free, reading).is_none());
        let kept = if at_hand.is_empty() { others } else { at_hand };
        kept.into_iter().map(|free| free.member.clone()).collect()
    }

    /// The functions and properties that files in `language` declare outside of
    /// any type and the edited one can use, each with its file, `None` for the
    /// edited one's own.
    pub(super) fn free_members(&self, language: Language) -> impl Iterator<Item = (Option<&'a Path>, &FreeMember)> {
        let own = (language == self.reader).then(|| {
            self.edited_free_members.get_or_init(|| {
                let edited = self.edited();
                syntax::free_members(self.known.path, &edited.tree, &edited.source, edited.language)
            })
        });
        let of_others = self.known.free_members.of(language).filter(|(path, free)| *path != self.known.path && free.visibility != Visibility::File);
        own.into_iter().flatten().map(|free| (None, free)).chain(of_others.map(|(path, free)| (Some(path), free)))
    }
}
