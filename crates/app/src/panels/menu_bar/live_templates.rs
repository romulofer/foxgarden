//! The dialog with the live templates.

use fg_i18n::t;
use syntax::Scope;

use super::MenuBarState;
use crate::style::theme;
use crate::widgets::editor::{UserTemplate, UserTemplates};
use crate::widgets::modal::show_modal;

/// Settings > Live Templates… — a lookup reference for the built-in snippet
/// triggers `templates::expand` recognizes (type the trigger word, press Tab
/// with no selection, get the expansion in its place), plus an editor for a
/// user's own custom triggers (`custom_templates`, threaded all the way
/// down to `widgets::editor::widget::show`'s Tab-expansion lookup, which
/// checks these before the built-ins — see `templates::find_expansion`).
/// A Global section (`global_templates`/`UserTemplates::global`, which
/// expand the same way in any file regardless of language), then one for each
/// registered language that has snippets. Lists every section unconditionally rather than only the active
/// tab's language: this is a reference dialog a user opens to remember
/// what's available, not a context-sensitive one, so showing just one
/// language when e.g. no file is open, or a non-Java/Kotlin file is active,
/// would leave it with nothing to show at all.
pub(super) fn show_live_templates(
    ui: &egui::Ui,
    menu: &mut MenuBarState,
    dark_mode: bool,
    custom_templates: &mut UserTemplates,
    languages: &fg_extension::Registry,
) {
    let outcome = show_modal(
        ui,
        "live_templates_dialog",
        menu.live_templates_open.then_some(()),
        |ui, ()| {
            ui.set_min_width(380.0);
            ui.heading(t().dialogs.live_templates_heading);
            ui.label(t().dialogs.live_templates_intro);
            ui.label(t().dialogs.live_templates_custom_intro);
            ui.separator();
            egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                ui.strong(t().dialogs.live_templates_global);
                ui.label(egui::RichText::new(t().dialogs.live_templates_global_hint).weak());
                ui.add_space(4.0);
                show_template_group(ui, &crate::widgets::editor::global_templates(), dark_mode);
                show_user_templates_editor(
                    ui,
                    "global_user_templates",
                    &mut custom_templates.global,
                    &mut menu.new_global_trigger,
                    &mut menu.new_global_body,
                    dark_mode,
                );

                for registered in languages.languages() {
                    let language = fg_core::Language::new(registered.static_id);
                    let snippets = syntax::language_snippets(language);
                    if snippets.is_empty() {
                        continue;
                    }
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    ui.strong(&registered.language.display_name);
                    ui.add_space(4.0);
                    show_template_group(ui, &snippets, dark_mode);
                    let (new_trigger, new_body) = menu.new_templates.entry(registered.static_id.to_string()).or_default();
                    show_user_templates_editor(
                        ui,
                        &format!("{}_user_templates", registered.static_id),
                        custom_templates.for_language_mut(registered.static_id),
                        new_trigger,
                        new_body,
                        dark_mode,
                    );
                }
            });
            ui.separator();
            ui.button(t().common.close).clicked()
        },
    );
    if let Some((close_clicked, escape_pressed)) = outcome
        && (close_clicked || escape_pressed)
    {
        menu.live_templates_open = false;
    }
}

/// One language's built-in trigger/expansion cards for `show_live_templates`
/// — each template gets its own bordered `ui.group` card (rather than a
/// striped grid row) so a multi-line expansion like `psvm`'s stays visually
/// separated from its neighbors instead of blending into the next row's
/// stripe. The trigger is colored with the same "Function" highlight
/// `color_for_scope` uses in the editor itself, so it reads as a callable
/// name at a glance rather than plain body text. The `${cursor}` marker
/// `templates::expand` strips out at expansion time is shown here as `|`,
/// standing in for where the cursor lands, since a user reading this table
/// never sees the literal marker text.
fn show_template_group(ui: &mut egui::Ui, templates: &[crate::widgets::editor::Template], dark_mode: bool) {
    let trigger_color = theme::color_for_scope(Scope::Function, dark_mode);
    for template in templates {
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(&template.trigger)
                    .monospace()
                    .strong()
                    .color(trigger_color),
            );
            ui.label(egui::RichText::new(template.body.replace("${cursor}", "|")).monospace());
        });
        ui.add_space(6.0);
    }
}

/// The editable "Your Templates" section beneath one language's built-in
/// cards: an editable trigger/body pair per existing custom template (with
/// a close button to remove it) plus a blank trigger/body row at the bottom that
/// appends a new one to `templates` on "+ Add" — same "type into scratch
/// fields, `mem::take` them into a new entry" shape as `run_configs`' own
/// environment-variable adder. `id_prefix` keeps the two languages'
/// multiline text edits (which need a stable `egui::Id` to track cursor/
/// selection state across frames) from colliding, since both would
/// otherwise share the same auto-generated id derived from position alone.
fn show_user_templates_editor(
    ui: &mut egui::Ui,
    id_prefix: &str,
    templates: &mut Vec<UserTemplate>,
    new_trigger: &mut String,
    new_body: &mut String,
    dark_mode: bool,
) {
    let trigger_color = theme::color_for_scope(Scope::Function, dark_mode);
    ui.add_space(4.0);
    ui.weak(t().dialogs.live_templates_yours);
    ui.add_space(4.0);

    let mut remove_index = None;
    for (index, template) in templates.iter_mut().enumerate() {
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut template.trigger)
                        .id_salt((id_prefix, index))
                        .font(egui::TextStyle::Monospace)
                        .text_color(trigger_color)
                        .desired_width(100.0),
                );
                if ui.small_button(crate::style::icons::CLOSE.to_string()).on_hover_text(t().common.remove).clicked() {
                    remove_index = Some(index);
                }
            });
            ui.add(
                egui::TextEdit::multiline(&mut template.body)
                    .id_salt((id_prefix, "body", index))
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(1)
                    .desired_width(ui.available_width()),
            );
        });
        ui.add_space(6.0);
    }
    if let Some(index) = remove_index {
        templates.remove(index);
    }

    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(new_trigger)
                .id_salt((id_prefix, "new_trigger"))
                .hint_text(t().dialogs.live_templates_trigger_hint)
                .font(egui::TextStyle::Monospace)
                .desired_width(100.0),
        );
        ui.add(
            egui::TextEdit::singleline(new_body)
                .id_salt((id_prefix, "new_body"))
                .hint_text(t().dialogs.live_templates_expansion_hint)
                .font(egui::TextStyle::Monospace),
        );
        if ui.button(t().common.add).clicked() && !new_trigger.is_empty() {
            templates.push(UserTemplate {
                trigger: std::mem::take(new_trigger),
                body: std::mem::take(new_body),
            });
        }
    });
}
