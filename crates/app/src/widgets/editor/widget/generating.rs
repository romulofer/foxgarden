//! Generated accessors, methods and overrides, with their dialogs.

use std::rc::Rc;

use egui::Key;
use fg_core::{Document, Project};
use fg_i18n::{msg, t};
use syntax::IncrementalParser;

use crate::shortcut;
use crate::style::indent::IndentSettings;
use crate::widgets::editor::codegen::{
    AccessorKind, GenerateAccessorsDialog, GenerateMethodDialog, GenerateMethodKind, OverrideMethodDialog,
    generate_accessors, insert_at_class_end,
};
use crate::widgets::editor::text_area::Caret;
use crate::widgets::editor::text_offset::char_to_byte;
use crate::widgets::editor::widget::buffer_edits::apply_edit;
use crate::widgets::editor::widget::type_lookup::{KnownTypes, ParsedFile, TypeLookup};
use crate::widgets::editor::{codegen, text_area};

/// Generate Accessors, with its dialog where there are several types.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn add_accessors(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    last_error: &mut Option<String>,
    indent_settings: IndentSettings,
    generate_request: Option<AccessorKind>,
    generate_dialog: &mut Option<GenerateAccessorsDialog>,
) {
    // Ctrl+Shift+G (always `Both`) or a Tools menu click (`generate_request`,
    // already narrowed to `Getters`/`Setters`/`Both`) generate accessors for
    // the file's classes — for whichever languages an extension generates
    // code for (`syntax::generates_code`), in that extension's own idiom.
    // Every non-applicable case sets `last_error` instead of silently doing
    // nothing — a request that visibly changes nothing (wrong file type, no
    // matching fields) is easy to mistake for "the shortcut doesn't work"
    // otherwise. A single eligible class generates immediately for every
    // one of its fields; more than one opens `generate_dialog` so the user
    // picks which class (then which fields) — see
    // `codegen::GenerateAccessorsDialog`.
    let keyboard_requested_accessors =
        ui.input(|i| shortcut::pressed(i, Key::G, |held| held.command && held.shift)).then_some(AccessorKind::Both);
    if let Some(kind) = generate_request.or(keyboard_requested_accessors) {
        let language = doc.language.filter(|&language| syntax::generates_code(language));
        if let Some(language) = language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let text_now = doc.buffer.to_string();
            let classes = codegen::generation_targets(syntax::types_with_fields(tree, &text_now, language));
            match classes.len() {
                0 => crate::errors::report(last_error, t().errors.no_class_fields.to_string()),
                1 => {
                    let generated = generate_accessors(language, &classes[0].fields, &indent_settings.unit(), kind);
                    if generated.is_empty() {
                        // Only reachable for `AccessorKind::Setters` when
                        // every field found is `final`.
                        crate::errors::report(last_error, t().errors.every_field_is_final.to_string());
                    } else {
                        let (inserted, new_cursor) =
                            insert_at_class_end(&text_now, classes[0].insertion_byte, &generated);
                        apply_edit(ui.ctx(), widget_id, doc, parser, &text_now, &inserted);
                        *old_text = inserted;
                        *manual_caret = Some(Caret::at(new_cursor));
                    }
                }
                _ => *generate_dialog = Some(GenerateAccessorsDialog::new(language, classes, kind)),
            }
        } else if language.is_none() {
            crate::errors::report(last_error, t().errors.accessors_unsupported.to_string());
        } else {
            crate::errors::report(last_error, t().errors.accessors_no_tree.to_string());
        }
    }

    // Gated on `generate_dialog` already being open, not just deferred to
    // `codegen::show_generate_accessors_dialog`'s own internal check —
    // every other frame (the overwhelming majority: the dialog is only
    // open right after a multi-class Generate request) would otherwise pay
    // for cloning the whole buffer into `doc_text_for_dialog` just to
    // immediately discover there was nothing to show.
    if generate_dialog.is_some() {
        let doc_text_for_dialog = doc.buffer.to_string();
        if let Some(outcome) =
            codegen::show_generate_accessors_dialog(ui, generate_dialog, &doc_text_for_dialog, &indent_settings.unit())
        {
            match outcome {
                Ok((inserted, new_cursor)) => {
                    apply_edit(ui.ctx(), widget_id, doc, parser, &doc_text_for_dialog, &inserted);
                    *old_text = inserted;
                    *manual_caret = Some(Caret::at(new_cursor));
                }
                Err(message) => crate::errors::report(last_error, message),
            }
        }
    }
}

/// Generate Constructor, `toString` and the like, with their dialog.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn add_method(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    last_error: &mut Option<String>,
    indent_settings: IndentSettings,
    generate_method_request: Option<GenerateMethodKind>,
    generate_method_dialog: &mut Option<GenerateMethodDialog>,
) {
    // A Tools menu click (`generate_method_request` — Constructor/
    // toString/equals+hashCode; no keyboard shortcut, same as Generate
    // Getters/Setters alone) generates a whole-method-body template for
    // the file's classes — same language gating and single-vs-multi-class
    // picker shape as accessor generation above, just never hitting the
    // "nothing to generate" case (every template is valid with zero fields
    // selected).
    if let Some(kind) = generate_method_request {
        let language = doc.language.filter(|&language| syntax::generates_code(language));
        if let Some(language) = language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let text_now = doc.buffer.to_string();
            let classes = codegen::generation_targets(syntax::types_with_fields(tree, &text_now, language));
            match classes.len() {
                0 => crate::errors::report(last_error, t().errors.no_class_fields.to_string()),
                1 => {
                    let generated = codegen::generate_method(
                        language,
                        &classes[0].name,
                        &classes[0].fields,
                        &indent_settings.unit(),
                        kind,
                    );
                    let (inserted, new_cursor) = insert_at_class_end(&text_now, classes[0].insertion_byte, &generated);
                    apply_edit(ui.ctx(), widget_id, doc, parser, &text_now, &inserted);
                    *old_text = inserted;
                    *manual_caret = Some(Caret::at(new_cursor));
                }
                _ => *generate_method_dialog = Some(GenerateMethodDialog::new(language, classes, kind)),
            }
        } else if language.is_none() {
            crate::errors::report(last_error, t().errors.generate_unsupported.to_string());
        } else {
            crate::errors::report(last_error, t().errors.generate_no_tree.to_string());
        }
    }

    if generate_method_dialog.is_some() {
        let doc_text_for_dialog = doc.buffer.to_string();
        if let Some((inserted, new_cursor)) = codegen::show_generate_method_dialog(
            ui,
            generate_method_dialog,
            &doc_text_for_dialog,
            &indent_settings.unit(),
        ) {
            apply_edit(ui.ctx(), widget_id, doc, parser, &doc_text_for_dialog, &inserted);
            *old_text = inserted;
            *manual_caret = Some(Caret::at(new_cursor));
        }
    }
}

/// Override Method, with its dialog.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn add_overrides(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    last_error: &mut Option<String>,
    indent_settings: IndentSettings,
    project: Option<&Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    override_method_request: bool,
    override_method_dialog: &mut Option<OverrideMethodDialog>,
) {
    // A Tools menu click (`override_method_request` — no keyboard shortcut,
    // same as the other Tools-only generation requests) looks up the
    // supertype of whichever type the cursor sits in (`syntax::
    // enclosing_type` + `syntax::supertype`), and offers
    // what it and its other supertypes, the project's or a library's, have that
    // is not overridden yet in a picker (`TypeLookup::overridable`). Every non-applicable step
    // reports specifically why through `last_error`, same reasoning as
    // accessor/method generation above: a silent no-op is easy to mistake
    // for "the shortcut doesn't work."
    if override_method_request {
        let language = doc.language.filter(|&language| syntax::generates_code(language));
        if let Some(language) = language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let text_now = doc.buffer.to_string();
            // Not `shell_out.caret`: the click on the menu took the focus.
            let cursor_byte = text_area::peek_caret(ui.ctx(), widget_id).map(|c| char_to_byte(&text_now, c.primary));
            let enclosing = cursor_byte
                .and_then(|c| syntax::enclosing_type(tree, &text_now, language, c))
                .and_then(|ty| Some((ty.name, ty.insertion_byte?)));

            match enclosing {
                None => crate::errors::report(last_error, t().errors.override_needs_class.to_string()),
                Some((class_name, insertion_byte)) => match syntax::supertype(tree, &text_now, language, &class_name) {
                    None => {
                        crate::errors::report(last_error, msg::no_superclass(&class_name));
                    }
                    Some(super_name) => {
                        let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
                        config_properties.type_library.ensure_opened(language, has_no_server);
                        let library = config_properties.type_library.library();
                        let free_members = config_properties.free_members.found();
                        let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
                        let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: text_now });
                        match TypeLookup::new(language, known, edited).overridable(&class_name) {
                            None => crate::errors::report(last_error, msg::superclass_not_in_project(&super_name)),
                            Some(methods) if methods.is_empty() => {
                                crate::errors::report(last_error, msg::no_overridable_methods(&super_name));
                            }
                            Some(methods) => {
                                *override_method_dialog = Some(OverrideMethodDialog::new(language, methods, insertion_byte));
                            }
                        }
                    }
                },
            }
        } else if language.is_none() {
            crate::errors::report(last_error, t().errors.override_unsupported.to_string());
        } else {
            crate::errors::report(last_error, t().errors.override_no_tree.to_string());
        }
    }

    if override_method_dialog.is_some() {
        let doc_text_for_dialog = doc.buffer.to_string();
        if let Some(outcome) = codegen::show_override_method_dialog(
            ui,
            override_method_dialog,
            &doc_text_for_dialog,
            &indent_settings.unit(),
        ) {
            match outcome {
                Ok((inserted, new_cursor)) => {
                    apply_edit(ui.ctx(), widget_id, doc, parser, &doc_text_for_dialog, &inserted);
                    *old_text = inserted;
                    *manual_caret = Some(Caret::at(new_cursor));
                }
                Err(message) => crate::errors::report(last_error, message),
            }
        }
    }
}
