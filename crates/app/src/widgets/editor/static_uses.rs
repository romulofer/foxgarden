//! Marks the members of a value that a file names where there is none: what a
//! `static` method calls of its own type. Which names are written so is the
//! extension's to say (`syntax::uses_in_static_code`); here they are looked up in
//! the types around.

use fg_core::{Diagnostic, Severity};
use fg_i18n::msg;
use syntax::split_name;

use super::widget::{StaticMember, TypesByName};

pub(super) fn marks(types: &TypesByName) -> Vec<Diagnostic> {
    let edited = types.edited();
    let mut marks = Vec::new();
    for used in syntax::uses_in_static_code(&edited.tree, &edited.source, edited.language) {
        let name = &edited.source[used.range.clone()];
        let meant = used.around.iter().find_map(|(type_name, has_value)| match types.own_member(type_name, name, used.is_called) {
            StaticMember::Missing => None,
            StaticMember::OfValues if !has_value => Some(Some(type_name)),
            _ => Some(None),
        });
        if let Some(type_name) = meant.flatten() {
            let message = msg::not_static_here(name, split_name(type_name).1);
            marks.push(Diagnostic { range: used.range, severity: Severity::Error, message, server: None });
        }
    }
    marks
}

#[cfg(test)]
#[path = "static_uses_test.rs"]
mod static_uses_test;
