//! Dot-completion tests: candidate resolution (`dot_completion_candidates`,
//! answered by the extension that models each language) called directly, plus (below) real multi-frame trigger tests via
//! `typing_session` that catch bugs in *when* `show` decides to call that
//! resolution, which direct calls can't.

mod accepting_test;
mod candidates_test;
mod free_members_test;
mod generics_test;
mod library_test;
mod members_test;
mod names_test;
mod opening_test;

use super::common_test::*;
use fg_core::Language;

use std::path::Path;

use syntax::{IncrementalParser, MemberStep, MemberView, Tree, TypeMember};

use crate::free_members::FreeMembers;
use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::completion::{CompletionItem, CompletionState};
use crate::widgets::editor::references::FindReferencesState;
use crate::widgets::editor::rename::RenameBox;
use crate::widgets::editor::widget::completion_sources;
use crate::widgets::editor::widget::completion_sources::with_a_member_named;
use crate::widgets::editor::widget::type_lookup::KnownTypes;

fn tree_of(source: &str) -> Tree {
    // A parser needs the shipped grammars installed (Track 24
    // Phase 3); this test builds one by hand rather than through a
    // fixture that would have installed them already.
    test_support::install_grammars();
    let mut parser = IncrementalParser::new(Language::Java).expect("an installed grammar must load");
    parser.parse(source).clone()
}

fn labels(items: &[CompletionItem]) -> Vec<String> {
    let mut out: Vec<String> = items.iter().map(|i| i.label.clone()).collect();
    out.sort_unstable();
    out
}

/// Without a library: what the project's own files tell.
fn dot_completion_candidates(
    language: Language,
    tree: &Tree,
    source: &str,
    cursor_byte: usize,
    receiver: &str,
    project: Option<&fg_core::Project>,
) -> Option<Vec<CompletionItem>> {
    completion_sources::dot_completion_candidates(language, tree, source, cursor_byte, receiver, known(project, None))
}

/// Without what the project's files declare outside of any type.
fn known<'a>(project: Option<&'a fg_core::Project>, library: Option<&'a dyn fg_extension::TypeLibrary>) -> KnownTypes<'a> {
    static NONE: std::sync::LazyLock<FreeMembers> = std::sync::LazyLock::new(FreeMembers::default);
    KnownTypes { project, library, free_members: &NONE, path: Path::new("") }
}

// `visible_labels` assumes ASCII fixture text, so a char offset doubles
// as a byte offset without needing `char_to_byte`.

pub(super) fn visible_labels(state: &CompletionState, text: &str, cursor_byte: usize) -> Vec<String> {
    let mut labels: Vec<String> = state
        .visible(text, cursor_byte)
        .iter()
        .map(|i| i.label.clone())
        .collect();
    labels.sort_unstable();
    labels
}

/// Types `typed` (see `typed_frames`) into `Foo.java`, where `|` is in
/// `source`, and returns the file's text and what is left of `completion`.
pub(super) fn type_in_foo_java(
    source: &str,
    typed: &str,
    beside: &[&str],
    completion: Option<CompletionState>,
) -> (String, Option<CompletionState>) {
    type_in("Foo.java", Language::Java, source, typed, beside, completion)
}

pub(super) fn type_in(
    filename: &str,
    language: Language,
    source: &str,
    typed: &str,
    beside: &[&str],
    mut completion: Option<CompletionState>,
) -> (String, Option<CompletionState>) {
    let caret = source.find('|').expect("the source marks the caret");
    let source = source.replace('|', "");
    let (dir, mut doc) = open_fixture(&source, filename);
    for name in beside {
        test_support::write_file(dir.path(), name, "");
    }
    let mut parser = parsed(language, &source);
    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        caret,
        typed_frames(typed),
    );
    (doc.buffer.to_string(), completion)
}

/// What the `.` after the `@` in `body`, put in place of `BODY` in `shop`,
/// offers when it was just typed: nothing follows it yet.
fn offered_after(language: Language, shop: &str, body: &str, project: &fg_core::Project) -> Option<Vec<String>> {
    offered_with(language, shop, body, known(Some(project), None))
}

fn offered_with(language: Language, shop: &str, body: &str, known: KnownTypes) -> Option<Vec<String>> {
    test_support::install_grammars();
    let source = shop.replace("BODY", body);
    let dot = source.find("@.").unwrap() + 1;
    let source = source.replacen("@.", ".", 1);
    let receiver = source[..dot - 1].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
    let mut parser = IncrementalParser::new(language).unwrap();
    parser.parse(&source);
    let (tree, completed) = with_a_member_named(&mut parser, &source, dot);
    let items = completion_sources::dot_completion_candidates(language, &tree, &completed, dot - 1, &receiver, known)?;
    Some(labels(&items))
}

/// A library that has `List` and what it extends.
struct Lists;

impl fg_extension::TypeLibrary for Lists {
    fn has_type(&self, type_name: &str) -> bool {
        type_name.starts_with("java.util.List<")
    }

    fn members(&self, _language_id: &str, _type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        None
    }

    fn member_type(&self, _language_id: &str, _type_name: &str, _step: &MemberStep) -> Option<(String, MemberView)> {
        None
    }

    fn type_and_supertypes(&self, _language_id: &str, type_name: &str) -> Vec<String> {
        vec![type_name.to_string(), type_name.replace("List", "Collection")]
    }
}
