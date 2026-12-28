//! Finds where a type is declared, and the types it inherits from.

use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;

use fg_core::Language;
use syntax::{FreeMember, IncrementalParser, MemberKind, MemberView, ReceiverType, TypeMember, Visibility};

use super::{
    Ancestor, MAX_ANCESTORS, MAX_MEMBER_STEPS, MAX_SUPERTYPES, ParsedFile, TypeLookup, TypePlace, before_arguments,
};
use crate::free_members::FreeMembers;
use crate::widgets::editor::codegen;

impl<'a> TypeLookup<'a> {
    /// The names of `found` and of every type it extends, the nearest first.
    pub(super) fn names_up_from(&self, found: &ReceiverType, places: &[TypePlace], language: Language) -> Vec<String> {
        // Its own too when no place tells of it: its file may be named after
        // another type.
        let mut names: Vec<String> = Some(found.type_name.clone()).filter(|name| !name.is_empty()).into_iter().collect();
        for ancestor in self.up_from(places.to_vec()).filter(|ancestor| ancestor.delegate.is_none()) {
            match (ancestor.place, self.known.library) {
                (TypePlace::Source { type_name, .. }, _) => names.push(type_name),
                (TypePlace::Library { type_name, .. }, Some(library)) => {
                    names.extend(library.type_and_supertypes(language.id(), &type_name));
                }
                (TypePlace::Library { .. }, None) => {}
            }
        }
        let mut seen = HashSet::new();
        names.retain(|name| seen.insert(name.clone()));
        names
    }

    /// `names_up_from`, for a type an answer names in full.
    pub(super) fn up_from_name(&self, name: &str, language: Language) -> Vec<String> {
        if let Some((_, known)) = self.up_from_names.borrow().iter().find(|(known, _)| known == name) {
            return known.clone();
        }
        let edited = self.edited();
        let found = syntax::written_type(&edited.tree, &edited.source, edited.language, name, MemberView::Outside);
        let followed = found.and_then(|found| self.follow_to_places(found, &edited, &mut MAX_MEMBER_STEPS.clone()));
        let names = followed.map(|(found, places)| self.names_up_from(&found, &places, language)).unwrap_or_default();
        self.up_from_names.borrow_mut().push((name.to_string(), names.clone()));
        names
    }

    pub(in crate::widgets::editor::widget) fn edited(&self) -> Rc<ParsedFile> {
        self.files.borrow().first().and_then(|(_, file)| file.clone()).expect("the edited file comes first")
    }

    /// Where the type an answer about `asked` names is: a project file named
    /// after it, else one already gone through, as `List<Line>` may have been
    /// read next to `Line`, else a library. A library's type that the extension
    /// itself knows some members of (`in_this_file`) is in two places.
    pub(super) fn places_of(&self, found: &ReceiverType, asked: &Rc<ParsedFile>) -> Vec<TypePlace> {
        let place = |file: &Rc<ParsedFile>| TypePlace::Source { type_name: found.type_name.clone(), file: file.clone() };
        let source = if found.in_this_file {
            Some(place(asked))
        } else {
            let of_its_name = self.parse_type_source(&found.source_name);
            of_its_name.or_else(|| self.parse_declaration(found, asked)).map(|file| place(&file)).or_else(|| {
                let files = self.files.borrow();
                let gone_through = files.iter().filter_map(|(_, file)| file.as_ref()).map(place);
                gone_through.into_iter().find(|place| !self.members(place, MemberView::Inside).is_empty())
            })
        };
        let of_project = source.is_some() && !found.in_this_file;
        let known = self.known.library.filter(|_| !of_project).and_then(|library| {
            found.library_names.iter().find(|name| library.has_type(name))
        });
        let known = known.cloned().or_else(|| self.of_a_whole_package(found).filter(|_| source.is_none()));
        let library = known.map(|type_name| TypePlace::Library { type_name, file: asked.clone() });
        source.into_iter().chain(library).collect()
    }

    /// The library's name of the type `found`, by the packages that the files
    /// gone through import whole: `LocalDate` for `T` came from one with an
    /// `import java.time.*`, and the file that declares `T` knows nothing of it.
    fn of_a_whole_package(&self, found: &ReceiverType) -> Option<String> {
        let library = self.known.library.filter(|_| !found.type_name.is_empty() && !before_arguments(&found.type_name).contains('.'))?;
        let files: Vec<Rc<ParsedFile>> = self.files.borrow().iter().filter_map(|(_, file)| file.clone()).collect();
        files.iter().find_map(|file| {
            let told = syntax::written_type(&file.tree, &file.source, file.language, &found.type_name, found.view)?;
            told.library_names.into_iter().find(|name| library.has_type(name))
        })
    }

    pub(in crate::widgets::editor::widget) fn members(&self, place: &TypePlace, view: MemberView) -> Vec<TypeMember> {
        match place {
            TypePlace::Source { type_name, file } => {
                syntax::type_members(&file.tree, &file.source, file.language, type_name, view, self.reader)
            }
            TypePlace::Library { type_name, .. } => {
                let members = self.known.library.and_then(|library| library.members(self.reader.id(), type_name, view));
                members.unwrap_or_default()
            }
        }
    }

    /// `places`, then those of every supertype, the project's from the nearest
    /// on and then the libraries', which tell what they inherit themselves.
    pub(super) fn up_from(&self, places: Vec<TypePlace>) -> impl Iterator<Item = Ancestor> {
        let mut seen = places.clone();
        let own = places.into_iter().map(|place| Ancestor { place, delegate: None });
        let is_source = |ancestor: &Ancestor| matches!(ancestor.place, TypePlace::Source { .. });
        let (mut next, mut of_libraries): (VecDeque<_>, VecDeque<_>) = own.partition(is_source);
        std::iter::from_fn(move || {
            let ancestor = next.pop_front().or_else(|| of_libraries.pop_front())?;
            if let TypePlace::Source { type_name, file } = &ancestor.place {
                for supertype in syntax::supertypes(&file.tree, &file.source, file.language, type_name) {
                    let is_delegate = supertype.view == MemberView::Outside;
                    let delegate = ancestor.delegate.clone().or_else(|| is_delegate.then(|| Rc::new(self.excluded_by(&supertype, file))));
                    for place in self.places_of(&supertype, file) {
                        if seen.iter().any(|known| known.is(&place)) {
                            continue;
                        }
                        seen.push(place.clone());
                        let found = Ancestor { place, delegate: delegate.clone() };
                        if is_source(&found) { next.push_back(found) } else { of_libraries.push_back(found) }
                    }
                }
            }
            Some(ancestor)
        })
        .take(MAX_SUPERTYPES)
    }

    /// What the types that the edited file declares are and extend. `None` when
    /// one of those is not found.
    pub(in crate::widgets::editor::widget) fn ancestors(&self) -> Option<Vec<TypePlace>> {
        let file = self.edited();
        let own = syntax::declared_types(self.known.path, &file.source, file.language).into_iter();
        let own: Vec<FreeMember> = own.filter(|free| free.member.kind == MemberKind::Type && free.visibility != Visibility::OtherLanguages).collect();
        let package = own.first().map(|first| syntax::split_name(&first.qualified_name).0.to_string()).unwrap_or_default();
        let path = |free: &FreeMember| free.qualified_name[package.len()..].trim_start_matches('.').to_string();
        self.with_all_above(own.iter().map(|free| TypePlace::Source { type_name: path(free), file: file.clone() }).collect())
    }

    /// `places` and all that they extend. `None` when one of those is not found.
    pub(super) fn with_all_above(&self, mut places: Vec<TypePlace>) -> Option<Vec<TypePlace>> {
        let mut at = 0;
        while let Some(place) = places.get(at).cloned() {
            at += 1;
            let TypePlace::Source { type_name, file } = place else { continue };
            for supertype in syntax::supertypes(&file.tree, &file.source, file.language, &type_name) {
                let found = self.places_of(&supertype, &file);
                if found.is_empty() || places.len() > MAX_ANCESTORS {
                    return None;
                }
                for place in found {
                    if !places.iter().any(|known| known.is_of_type(&place)) {
                        places.push(place);
                    }
                }
            }
        }
        Some(places)
    }

    /// The methods of the types that `supertype`, told of in `file`, excludes.
    fn excluded_by(&self, supertype: &ReceiverType, file: &Rc<ParsedFile>) -> Vec<TypeMember> {
        let places: Vec<TypePlace> = supertype.excluded.iter().flat_map(|excluded| self.places_of(excluded, file)).collect();
        if places.is_empty() {
            return Vec::new();
        }
        let all: Vec<Ancestor> = self.up_from(places).collect();
        all.iter().flat_map(|ancestor| self.members(&ancestor.place, MemberView::Outside)).collect()
    }

    /// The methods that the type `type_name` of the edited file can still
    /// override, each with whether the project declares it. `None` when no type
    /// it extends is found.
    pub(in crate::widgets::editor::widget) fn overridable(&self, type_name: &str) -> Option<Vec<(TypeMember, bool)>> {
        let own = TypePlace::Source { type_name: type_name.to_string(), file: self.edited() };
        let methods = |place: &TypePlace, view| {
            let members = self.members(place, view).into_iter();
            members.filter(|member| member.kind == MemberKind::Method).collect::<Vec<_>>()
        };
        // By name and number of parameters: overridden already, or not to be.
        let of = |method: &TypeMember| (method.name.clone(), method.params.len());
        let mut settled: HashSet<(String, usize)> = methods(&own, MemberView::Inside).iter().map(of).collect();
        let mut above = self.up_from(vec![own]).skip(1).filter(|ancestor| ancestor.delegate.is_none()).peekable();
        above.peek()?;
        let mut found = Vec::new();
        for Ancestor { place, .. } in above {
            let mut open = methods(&place, MemberView::Overridable);
            open.retain(|method| !method.is_common && !settled.contains(&of(method)));
            settled.extend(methods(&place, MemberView::Inherited).iter().chain(&open).map(of));
            let is_the_projects = matches!(place, TypePlace::Source { .. });
            found.extend(open.into_iter().map(|method| (method, is_the_projects)));
        }
        Some(found)
    }

    /// The parse of the project file named after `type_name`.
    fn parse_type_source(&self, type_name: &str) -> Option<Rc<ParsedFile>> {
        self.gone_through(type_name, || {
            let mut languages = vec![self.reader];
            languages.extend(syntax::languages_read_by(self.reader));
            let (path, language) = codegen::find_type_source_of_any(&self.known.project?.tree, type_name, &languages)?;
            if path == self.known.path {
                return Some(self.edited());
            }
            read_and_parse(self.known.free_members, &path, language)
        })
    }

    /// The parse of a file named after another type that declares the one
    /// `found`, an answer about `asked`, is in: one that `asked` can use as it
    /// is.
    fn parse_declaration(&self, found: &ReceiverType, asked: &Rc<ParsedFile>) -> Option<Rc<ParsedFile>> {
        let is_the_librarys = || self.known.library.is_some_and(|library| found.library_names.iter().any(|name| library.has_type(name)));
        let mut declared = self.known.free_members.types_named(self.reader, &found.source_name).filter(|(.., free)| {
            free.visibility != Visibility::File && import_of(free, asked).is_none()
        });
        let (path, language, _) = declared.next().filter(|_| !is_the_librarys())?;
        if path == self.known.path { Some(self.edited()) } else { self.parse_file(path, language) }
    }

    /// The parse of the file at `path`, kept under that name: no type has it.
    pub(super) fn parse_file(&self, path: &Path, language: Language) -> Option<Rc<ParsedFile>> {
        self.gone_through(&path.to_string_lossy(), || read_and_parse(self.known.free_members, path, language))
    }

    /// The file kept as `name`, else what `read` gives, kept from then on.
    fn gone_through(&self, name: &str, read: impl FnOnce() -> Option<Rc<ParsedFile>>) -> Option<Rc<ParsedFile>> {
        let known = self.files.borrow().iter().find(|(known, _)| known == name).map(|(_, file)| file.clone());
        known.unwrap_or_else(|| {
            let file = read();
            self.files.borrow_mut().push((name.to_string(), file.clone()));
            file
        })
    }
}

pub(in crate::widgets::editor) fn read_and_parse(files: &FreeMembers, path: &Path, language: Language) -> Option<Rc<ParsedFile>> {
    let source = files.text_of(path)?;
    let mut parser = IncrementalParser::new(language)?;
    let tree = parser.parse(&source).clone();
    Some(Rc::new(ParsedFile { language, tree, source }))
}

/// What `reading` has to import to use `free`, `None` when it can already.
pub(super) fn import_of(free: &FreeMember, reading: &ParsedFile) -> Option<String> {
    syntax::import_edit(&reading.tree, &reading.source, reading.language, &free.qualified_name)
        .map(|_| free.qualified_name.clone())
}

/// Whether `own`, of a subtype, takes the place of `inherited`. Parameters are
/// told apart by their number alone: a type argument changes how they are
/// written.
pub(super) fn is_overridden_by(inherited: &TypeMember, own: &TypeMember) -> bool {
    (inherited.kind, &inherited.name, inherited.params.len()) == (own.kind, &own.name, own.params.len())
}
