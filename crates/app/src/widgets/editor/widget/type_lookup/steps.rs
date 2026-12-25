//! Follows the steps of a chain to the type each leads to.

use std::collections::VecDeque;
use std::rc::Rc;

use syntax::{GivenValue, MemberStep, MemberView, ReceiverType, StepKind};

use super::{Found, ParsedFile, TypeLookup, TypePlace};

impl<'a> TypeLookup<'a> {
    /// `follow`, for the first type that `found` may be.
    pub(super) fn follow_one(
        &self,
        mut found: ReceiverType,
        asked: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<Found> {
        // Each with the file it is written in.
        let written_in = |file: &Rc<ParsedFile>, steps: &mut Vec<MemberStep>| {
            std::mem::take(steps).into_iter().map(|step| (step, file.clone())).collect::<VecDeque<_>>()
        };
        let mut steps = written_in(asked, &mut found.steps);
        let mut places = self.places_of(&found, asked);
        while let Some((mut step, file)) = steps.pop_front() {
            *steps_left = steps_left.checked_sub(1)?;
            if let StepKind::This { at } = step.kind {
                (found, places) = self.this_in_function(&file, at)?;
                continue;
            }
            if let StepKind::Common { others } = step.kind {
                if let Some(common) = self.in_common(&places, others, &file, steps_left) {
                    (found, places) = common;
                }
                continue;
            }
            let returns = step.returns.take().and_then(|returns| self.follow_to_name(*returns, &file, steps_left));
            step.returns = returns.map(Box::new);
            if let StepKind::LambdaParameter(parameter) = &mut step.kind {
                let otherwise = parameter.otherwise.take();
                let told = self.step_type(&found, &places, &mut step, &file, steps_left);
                let told = told.and_then(|(taken, declared_in)| self.follow(taken, &declared_in, steps_left));
                match (told, otherwise) {
                    (Some((_, taken_places)), Some(mut otherwise)) if taken_places.is_empty() => {
                        steps = written_in(&file, &mut otherwise).into_iter().chain(steps).collect();
                    }
                    (Some(told), _) => (found, places) = told,
                    (None, otherwise) => steps = written_in(&file, &mut otherwise?).into_iter().chain(steps).collect(),
                }
                continue;
            }
            let of_type = if step.kind == StepKind::Creation {
                let created = places.iter().find_map(|place| self.member_type(place, &mut step, &file, steps_left));
                // Of a type that takes no arguments, or whose are not told.
                let Some(created) = created else { continue };
                Some(created)
            } else {
                self.step_type(&found, &places, &mut step, &file, steps_left)
            };
            let (mut member_type, declared_in) = of_type?;
            if member_type.otherwise.is_none() {
                let mut first = written_in(&declared_in, &mut member_type.steps);
                first.append(&mut steps);
                steps = first;
            }
            if member_type.otherwise.is_some() {
                // Which one it is does not depend on what comes after it.
                (found, places) = self.follow(member_type, &declared_in, steps_left)?;
            } else if !member_type.is_the_receivers {
                places = self.places_of(&member_type, &declared_in);
                found = member_type;
            }
        }
        Some((found, places))
    }

    /// The nearest type up from the one told of in `places` that each of `others`,
    /// an answer about `asked`, is too. `None` when it is that type itself, or
    /// there is none.
    fn in_common(&self, places: &[TypePlace], others: Vec<ReceiverType>, asked: &Rc<ParsedFile>, steps_left: &mut usize) -> Option<Found> {
        let all_up_from = |places: &[TypePlace]| -> Vec<TypePlace> {
            let sources = self.up_from(places.to_vec()).filter(|ancestor| ancestor.delegate.is_none()).map(|ancestor| ancestor.place);
            let with_the_librarys = |place: TypePlace| match (&place, self.known.library) {
                (TypePlace::Library { type_name, file }, Some(library)) => {
                    let names = library.type_and_supertypes(self.reader.id(), type_name).into_iter();
                    names.map(|type_name| TypePlace::Library { type_name, file: file.clone() }).collect()
                }
                _ => vec![place],
            };
            sources.flat_map(with_the_librarys).collect()
        };
        let others: Vec<Vec<TypePlace>> =
            others.into_iter().filter_map(|other| Some(all_up_from(&self.follow(other, asked, steps_left)?.1))).filter(|places| !places.is_empty()).collect();
        let common = all_up_from(places).into_iter().find(|place| others.iter().all(|other| other.iter().any(|known| known.is_of_type(place))))?;
        if places.iter().any(|place| place.is(&common)) {
            return None;
        }
        let (type_name, is_librarys) = match &common {
            TypePlace::Source { type_name, .. } => (type_name.clone(), false),
            TypePlace::Library { type_name, .. } => (type_name.clone(), true),
        };
        let found = ReceiverType {
            source_name: String::new(),
            view: MemberView::Outside,
            in_this_file: !is_librarys,
            library_names: if is_librarys { vec![type_name.clone()] } else { Vec::new() },
            type_name,
            steps: Vec::new(),
            is_the_receivers: false,
            otherwise: None,
            excluded: Vec::new(),
        };
        Some((found, vec![common]))
    }

    /// The type of `step`, written in `written_in`, for a value of the type
    /// `found`, told of in `places`: as that type declares it, else the nearest
    /// supertype, else a file outside of any type.
    fn step_type(
        &self,
        found: &ReceiverType,
        places: &[TypePlace],
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        self.up_from(places.to_vec())
            .find_map(|ancestor| {
                if !ancestor.hands_on(step) {
                    return None;
                }
                self.member_type(&ancestor.place, step, written_in, steps_left)
            })
            .or_else(|| self.member_extension_type(found, places, step, written_in, steps_left))
            .or_else(|| self.free_member_type(found, places, step, written_in, steps_left))
            .or_else(|| self.library_extension_type(places, step, written_in, steps_left))
    }

    /// `follow`, for a type that is told to a library: of the names it may have
    /// there, only the one it was found by is left.
    fn follow_to_name(&self, found: ReceiverType, asked: &Rc<ParsedFile>, steps_left: &mut usize) -> Option<ReceiverType> {
        self.follow_to_places(found, asked, steps_left).map(|(found, _)| found)
    }

    /// `follow_to_name`, with where the type's members are told.
    pub(super) fn follow_to_places(
        &self,
        found: ReceiverType,
        asked: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<Found> {
        let (mut found, places) = self.follow(found, asked, steps_left)?;
        found.library_names.retain(|name| {
            places.iter().any(|place| matches!(place, TypePlace::Library { type_name, .. } if type_name == name))
        });
        Some((found, places))
    }

    /// The type of the member `step`, written in `written_in`, that `place`
    /// tells of, and the file that answer is about.
    pub(in crate::widgets::editor::widget) fn member_type(
        &self,
        place: &TypePlace,
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let reader = written_in.language;
        self.find_given(step, written_in, steps_left, |step| self.depends_on_arguments(place, step, reader));
        let found = match place {
            TypePlace::Source { type_name, file } => {
                (syntax::member_type(&file.tree, &file.source, file.language, type_name, step, reader)?, file)
            }
            TypePlace::Library { type_name, file } => {
                let library = self.known.library?;
                let (written, view) = library.member_type(reader.id(), type_name, step)?;
                (syntax::written_type(&file.tree, &file.source, file.language, &written, view)?, file)
            }
        };
        Some((found.0, found.1.clone()))
    }

    /// Finds the types of the values that `step`, written in `written_in`, is
    /// given, where the answer about it `depends` on them.
    pub(super) fn find_given(
        &self,
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
        depends: impl FnOnce(&MemberStep) -> bool,
    ) {
        let is_known = |given: &GivenValue| given.type_.is_some();
        // What a function returns may come from the parameter that is asked for.
        let is_of_lambda = step.kind.is_of_function_given();
        let is_wanted = |given: &GivenValue| !(is_of_lambda && given.is_function);
        if !step.given.iter().any(is_wanted) || step.given.iter().any(is_known) || !depends(step) {
            return;
        }
        for given in step.given.iter_mut().filter(|given| is_wanted(given)) {
            let type_ = syntax::argument_type(&written_in.tree, &written_in.source, written_in.language, given.range.clone());
            let Some((type_, places)) = type_.and_then(|type_| self.follow_to_places(type_, written_in, steps_left)) else { continue };
            given.supertypes = self.names_up_from(&type_, &places, written_in.language);
            given.supertypes.retain(|name| *name != type_.type_name && !type_.library_names.contains(name));
            given.type_ = Some(type_);
        }
        if !is_of_lambda && !step.given.iter().any(is_known) {
            // Not to be looked for again in a supertype.
            step.given.clear();
        }
    }
}
