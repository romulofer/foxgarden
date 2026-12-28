//! Tells of a type known by its name whether a member of it is static.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use fg_core::Language;
use fg_extension::TypeLibrary;
use syntax::{MemberKind, MemberView, Tree, split_name};

use super::{KnownTypes, ParsedFile, TypeLookup, TypePlace};
use crate::free_members::FreeMembers;

/// What a type has of a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::widgets::editor) enum StaticMember {
    /// One at least is static.
    Static,
    /// None is, but its values have one.
    OfValues,
    Missing,
    /// Not all that the type extends was found, or it cannot be told.
    Unknown,
}

pub(in crate::widgets::editor) struct TypesByName<'a> {
    types: TypeLookup<'a>,
    free_members: &'a FreeMembers,
    library: Option<&'a dyn TypeLibrary>,
    /// Of the edited file's types and of others, in full, once they were asked
    /// for: `None` for a type not told of.
    own: RefCell<HashMap<String, Rc<Option<Members>>>>,
    others: RefCell<HashMap<String, Rc<Vec<Option<Members>>>>>,
}

/// By name, and whether it is a method.
type Named = HashSet<(String, bool)>;

/// What a type has with all it extends.
struct Members {
    statics: Named,
    /// Static ones too.
    all: Named,
}

impl<'a> TypesByName<'a> {
    /// Those that the file at `path` may name, whose text is `source`.
    pub fn new(
        language: Language,
        tree: &Tree,
        source: &str,
        library: Option<&'a dyn TypeLibrary>,
        free_members: &'a FreeMembers,
        path: &'a Path,
    ) -> Self {
        let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
        let types = TypeLookup::new(language, KnownTypes { project: None, library, free_members, path }, edited);
        Self { types, free_members, library, own: RefCell::default(), others: RefCell::default() }
    }

    pub fn edited(&self) -> Rc<ParsedFile> {
        self.types.edited()
    }

    /// The member `name`, a method or a field, of the type `type_name` of the
    /// edited file.
    pub fn own_member(&self, type_name: &str, name: &str, is_method: bool) -> StaticMember {
        let known = self.own.borrow().get(type_name).cloned();
        let members = known.unwrap_or_else(|| {
            let place = TypePlace::Source { type_name: type_name.to_string(), file: self.edited() };
            let members = Rc::new(self.members(place));
            self.own.borrow_mut().insert(type_name.to_string(), members.clone());
            members
        });
        told(members.as_ref().as_ref(), name, &[is_method])
    }

    /// The member `name` of the type `owner`, given in full.
    pub fn member_of(&self, owner: &str, name: &str) -> StaticMember {
        // Libraries' names with one are not listed, as most are the compiler's.
        if name.contains('$') {
            return StaticMember::Unknown;
        }
        let known = self.others.borrow().get(owner).cloned();
        let types = known.unwrap_or_else(|| {
            let types: Rc<Vec<Option<Members>>> = Rc::new(self.places_named(owner).into_iter().map(|place| self.members(place?)).collect());
            self.others.borrow_mut().insert(owner.to_string(), types.clone());
            types
        });
        let told: Vec<StaticMember> = types.iter().map(|members| told(members.as_ref(), name, &[true, false])).collect();
        let first = [StaticMember::Static, StaticMember::Unknown, StaticMember::OfValues].into_iter().find(|one| told.contains(one));
        first.unwrap_or(if told.is_empty() { StaticMember::Unknown } else { StaticMember::Missing })
    }

    /// Where the type `owner` is declared: in the project, maybe in two modules,
    /// else in a library. `None` for a file that cannot be read.
    fn places_named(&self, owner: &str) -> Vec<Option<TypePlace>> {
        let edited_path = self.types.known.path;
        let declared_in = |path: &Path, file: Rc<ParsedFile>| {
            let types = syntax::declared_types(path, &file.source, file.language);
            let package = types.first().map_or("", |first| split_name(&first.qualified_name).0);
            let is_there = types.iter().any(|free| free.holder.is_none() && free.qualified_name == owner);
            is_there.then(|| TypePlace::Source { type_name: owner[package.len()..].trim_start_matches('.').to_string(), file })
        };
        let mut places: Vec<Option<TypePlace>> = declared_in(edited_path, self.edited()).into_iter().map(Some).collect();
        let others = self.free_members.types_seen_from(self.types.reader);
        for (path, language, _) in others.filter(|(path, _, free)| *path != edited_path && free.qualified_name == owner) {
            places.push(self.types.parse_file(path, language).and_then(|file| declared_in(path, file)));
        }
        if places.is_empty() && self.library.is_some_and(|library| library.has_type(owner)) {
            places.push(Some(TypePlace::Library { type_name: owner.to_string(), file: self.edited() }));
        }
        places
    }

    /// `None` where not all that `own` extends is found.
    fn members(&self, own: TypePlace) -> Option<Members> {
        let places = self.types.with_all_above(vec![own])?;
        let named = |place: &TypePlace, view| {
            let members = self.types.members(place, view).into_iter();
            members.map(|member| (member.name, member.kind == MemberKind::Method)).collect::<Vec<_>>()
        };
        let mut statics: Named = places.first().map(|own| named(own, MemberView::StaticInside)).into_iter().flatten().collect();
        statics.extend(places.iter().flat_map(|place| named(place, MemberView::InheritedStatic)));
        Some(Members { statics, all: places.iter().flat_map(|place| named(place, MemberView::Inside)).collect() })
    }
}

/// What `members` have called `name`: methods, fields or either.
fn told(members: Option<&Members>, name: &str, are_methods: &[bool]) -> StaticMember {
    let Some(members) = members else { return StaticMember::Unknown };
    let has = |named: &Named| are_methods.iter().any(|is_method| named.contains(&(name.to_string(), *is_method)));
    if has(&members.statics) {
        StaticMember::Static
    } else if has(&members.all) {
        StaticMember::OfValues
    } else {
        StaticMember::Missing
    }
}
