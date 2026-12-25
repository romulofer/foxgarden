//! Members that types are given from outside: functions that extend them.

use std::cell::OnceCell;
use std::path::Path;
use std::rc::Rc;

use fg_core::Language;
use syntax::{FreeMember, MemberKind, MemberStep, ReceiverType, StepKind, TypeMember, Visibility};

use super::declarations::{import_of, is_overridden_by};
use super::{Ancestor, Found, MAX_MEMBER_STEPS, ParsedFile, TypeLookup, TypePlace};
use crate::widgets::editor::function_types::FunctionTypes;

impl<'a> TypeLookup<'a> {
    /// Whether `place` tells more of `step`, in a file in `reader`, once the
    /// types of the values it is given are known.
    pub(in crate::widgets::editor::widget) fn depends_on_arguments(&self, place: &TypePlace, step: &MemberStep, reader: Language) -> bool {
        match place {
            TypePlace::Source { type_name, file } => {
                syntax::member_depends_on_arguments(&file.tree, &file.source, file.language, type_name, step)
            }
            TypePlace::Library { type_name, .. } => {
                self.known.library.is_some_and(|library| library.depends_on_arguments(reader.id(), type_name, step))
            }
        }
    }

    /// The type of the member `step`, written in `written_in`, that a file of
    /// the project declares outside of any type: one that extends `found`, told
    /// of in `places`, or a function `step` calls on nothing. One that
    /// `written_in` imports comes before the others.
    pub(super) fn free_member_type(
        &self,
        found: &ReceiverType,
        places: &[TypePlace],
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let language = written_in.language;
        let kind = if step.arguments.is_some() { MemberKind::Method } else { MemberKind::Field };
        let types = OnceCell::new();
        let candidates = self.free_members(language).filter(|(_, free)| free.member.name == step.name).filter_map(|(path, free)| {
            // Those that extend a type first, the nearest one's before others'.
            let nearness = if free.extends.is_empty() {
                step.is_unqualified.then_some(usize::MAX)?
            } else {
                syntax::extended_type(language, free, types.get_or_init(|| self.names_up_from(found, places, language)), &|name| self.up_from_name(name, language))?
            };
            // `Order::toDto` names a function without calling it.
            let is_other_kind = free.member.kind != kind;
            if is_other_kind && step.arguments.is_some() {
                return None;
            }
            let takes_others = step.arguments.is_some_and(|count| count != free.member.params.len());
            let is_to_be_imported = import_of(free, written_in).is_some();
            Some(((nearness, is_other_kind, takes_others, is_to_be_imported), path, free))
        });
        let (_, path, free) = candidates.min_by_key(|(rank, ..)| *rank)?;
        let file = match path {
            Some(path) => self.parse_file(path, language)?,
            None => self.edited(),
        };
        self.find_given(step, written_in, steps_left, |step| {
            syntax::free_member_depends_on_arguments(&file.tree, &file.source, language, free, step)
        });
        let types = if free.extends.is_empty() { &[][..] } else { types.get_or_init(|| self.names_up_from(found, places, language)) };
        let told = syntax::free_member_type(&file.tree, &file.source, language, free, step, types)?;
        self.keep_import(step, free, written_in);
        Some((told, file))
    }

    /// The type of the member `step`, written in `written_in`, that a library
    /// declares outside of any type for the type told of in `places` or one that
    /// extends it. One that `written_in` imports comes before the others.
    pub(super) fn library_extension_type(
        &self,
        places: &[TypePlace],
        step: &MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let library = self.known.library?;
        self.up_from(places.to_vec()).find_map(|ancestor| {
            let TypePlace::Library { type_name, .. } = &ancestor.place else { return None };
            let mut found = library.extending(written_in.language.id(), type_name, Some(&step.name));
            found.dedup_by(|a, b| a.qualified_name == b.qualified_name);
            found.sort_by_key(|free| import_of(free, written_in).is_some());
            found.into_iter().find_map(|free| {
                let mut step = MemberStep { name: free.qualified_name.clone(), ..step.clone() };
                let told = self.member_type(&ancestor.place, &mut step, written_in, steps_left)?;
                self.keep_import(&step, &free, written_in);
                Some(told)
            })
        })
    }

    /// Each `this` at the byte asked about, the nearest first, with where it is
    /// told of. While what `this` is in a function is looked for, only those
    /// around that function.
    pub(super) fn around(&self) -> Rc<Vec<Found>> {
        if let Some(known) = &*self.around.borrow() {
            return known.clone();
        }
        let Some(at) = self.at else { return Rc::default() };
        let edited = self.edited();
        let looked_for = self.functions.borrow().iter().filter(|known| known.told.is_none() && Rc::ptr_eq(&known.file, &edited)).map(|known| known.at).min();
        let is_around = |receiver: &ReceiverType| match (receiver.steps.first().map(|step| &step.kind), looked_for) {
            (Some(StepKind::This { at }), Some(looked_for)) => *at < looked_for,
            _ => true,
        };
        let receivers = syntax::receivers_around(&edited.tree, &edited.source, edited.language, at);
        let mut around: Vec<Found> = Vec::new();
        for receiver in receivers.into_iter().filter(is_around) {
            let told = self.follow(receiver, &edited, &mut MAX_MEMBER_STEPS.clone());
            // A type is there once more for what it has without a value.
            around.extend(told.filter(|(this, _)| !around.iter().any(|(known, _)| known.type_name == this.type_name)));
        }
        let around = Rc::new(around);
        if looked_for.is_none() {
            *self.around.borrow_mut() = Some(around.clone());
        }
        around
    }

    /// What each `this` around has for the values of `types`, told of in
    /// `places`, the nearest first: those called `name`, or all for `None`.
    /// Each with the file that declares it, or the library's name of the type
    /// it is asked for by.
    fn member_extensions(
        &self,
        types: &[String],
        places: &[TypePlace],
        language: Language,
        name: Option<&str>,
    ) -> Vec<(FreeMember, TypePlace)> {
        let around = self.around();
        let mut found: Vec<(FreeMember, TypePlace)> = Vec::new();
        if around.is_empty() {
            return found;
        }
        let of_libraries: Vec<TypePlace> =
            self.up_from(places.to_vec()).map(|ancestor| ancestor.place).filter(|place| matches!(place, TypePlace::Library { .. })).collect();
        for (_, this) in around.iter() {
            for Ancestor { place, .. } in self.up_from(this.clone()) {
                match &place {
                    TypePlace::Source { type_name, file } => {
                        let declared = self.extending_in(&place, type_name, file);
                        let declared = declared.iter().filter(|free| {
                            name.is_none_or(|name| free.member.name == name)
                                && (free.visibility != Visibility::File || Rc::ptr_eq(file, &self.edited()))
                                && syntax::extended_type(language, free, types, &|name| self.up_from_name(name, language)).is_some()
                        });
                        found.extend(declared.map(|free| (free.clone(), place.clone())));
                    }
                    TypePlace::Library { type_name: declaring, .. } => {
                        let Some(library) = self.known.library else { continue };
                        for extended in &of_libraries {
                            let TypePlace::Library { type_name, .. } = extended else { continue };
                            let declared = library.member_extensions(language.id(), declaring, type_name, name).into_iter();
                            found.extend(declared.map(|free| (free, extended.clone())));
                        }
                    }
                }
            }
        }
        found
    }

    /// What the type `type_name` that `place` tells of, in `file`, has for values
    /// of others.
    pub(super) fn extending_in(&self, place: &TypePlace, type_name: &str, file: &ParsedFile) -> Rc<Vec<FreeMember>> {
        if let Some((_, known)) = self.extending_in.borrow().iter().find(|(known, _)| known.is(place)) {
            return known.clone();
        }
        let declared = Rc::new(syntax::member_extensions(&file.tree, &file.source, file.language, type_name));
        self.extending_in.borrow_mut().push((place.clone(), declared.clone()));
        declared
    }

    /// `free_member_type`, for what a `this` around the edited place has for
    /// the type `found`.
    pub(super) fn member_extension_type(
        &self,
        found: &ReceiverType,
        places: &[TypePlace],
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let language = written_in.language;
        if self.at.is_none() || !Rc::ptr_eq(written_in, &self.edited()) || !syntax::has_free_members(language) {
            return None;
        }
        let types = self.names_up_from(found, places, language);
        let mut candidates = self.member_extensions(&types, places, language, Some(&step.name));
        candidates.retain(|(free, _)| (free.member.kind == MemberKind::Method) == step.arguments.is_some());
        candidates.sort_by_key(|(free, _)| step.arguments.is_some_and(|count| count != free.member.params.len()));
        candidates.into_iter().find_map(|(free, place)| match &place {
            TypePlace::Source { file, .. } => {
                self.find_given(step, written_in, steps_left, |step| {
                    syntax::free_member_depends_on_arguments(&file.tree, &file.source, language, &free, step)
                });
                Some((syntax::free_member_type(&file.tree, &file.source, language, &free, step, &types)?, file.clone()))
            }
            TypePlace::Library { .. } => {
                let mut step = MemberStep { name: free.qualified_name, ..step.clone() };
                self.member_type(&place, &mut step, written_in, steps_left)
            }
        })
    }

    /// The functions and properties of the project and of its libraries that
    /// extend `found`, told of in `places`, or a type it extends, each with what
    /// `reading` has to import to use it. Of two alike the one it needs no
    /// import for is left.
    pub(in crate::widgets::editor::widget) fn extending(&self, found: &ReceiverType, places: &[TypePlace], reading: &ParsedFile) -> Vec<(FreeMember, Option<String>)> {
        if !syntax::has_free_members(reading.language) {
            return Vec::new();
        }
        let types = self.names_up_from(found, places, reading.language);
        let aliases = syntax::import_aliases(&reading.tree, &reading.source, reading.language);
        let mut extending: Vec<(FreeMember, Option<String>)> = self
            .free_members(reading.language)
            .filter(|(_, free)| {
                let up_from = |name: &str| self.up_from_name(name, reading.language);
                !free.extends.is_empty() && syntax::extended_type(reading.language, free, &types, &up_from).is_some()
            })
            .map(|(_, free)| {
                let member = syntax::extending_member(reading.language, free, &types).unwrap_or_else(|| free.member.clone());
                (FreeMember { member, ..free.clone() }, import_of(free, reading))
            })
            .collect();
        // What `this` has for it comes first.
        let of_this = self.member_extensions(&types, places, reading.language, None).into_iter().map(|(free, _)| {
            let member = syntax::extending_member(reading.language, &free, &types).unwrap_or_else(|| free.member.clone());
            (FreeMember { member, ..free }, None)
        });
        extending.splice(..0, of_this);
        if let Some(library) = self.known.library {
            for ancestor in self.up_from(places.to_vec()) {
                let TypePlace::Library { type_name, .. } = &ancestor.place else { continue };
                let of_library = library.extending(reading.language.id(), type_name, None).into_iter();
                extending.extend(of_library.map(|free| (free.clone(), import_of(&free, reading))));
            }
        }
        for (free, import) in &mut extending {
            if let Some((_, called)) = aliases.iter().find(|(path, _)| *path == free.qualified_name) {
                free.member.name = called.clone();
                *import = None;
            }
            self.tell_lambdas(std::slice::from_mut(&mut free.member), reading);
        }
        extending.sort_by_key(|(_, import)| import.is_some());
        let mut kept: Vec<(FreeMember, Option<String>)> = Vec::new();
        for (free, import) in extending {
            let is_hidden = kept.iter().any(|(known, of_known)| {
                is_overridden_by(&free.member, &known.member) && (of_known.is_none() || *of_known == import)
            });
            if !is_hidden {
                kept.push((free, import));
            }
        }
        kept
    }

    /// Asks the types that tell which function each of `members` is given last.
    pub(super) fn tell_lambdas(&self, members: &mut [TypeMember], reading: &ParsedFile) {
        let types = FunctionTypes { free_members: self.known.free_members, reader: self.reader, path: self.known.path };
        let read = |path: &Path, language: Language| self.parse_file(path, language);
        types.tell(members, reading, &read);
    }
}
