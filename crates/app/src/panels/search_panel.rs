//! The bottom dock's Search tab: find in files (Ctrl+Shift+F). The query
//! field with the find bar's toggles, then every match grouped by file; a
//! click opens the file at the match. The search itself runs on a thread
//! (`project_search`); this panel only starts it and lists what arrives.
//!
//! The chevron shows a replace row. Replace All asks first, then hands the
//! app a `ReplaceRequest` for the files listed; each is rewritten with the
//! same query, read afresh (`Matcher::replace_in`), and the search runs again.
//! With the row showing, each result also has a button of its own: a file's
//! replaces in that file, a match's that match alone; neither asks first.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::LayoutJob;
use egui::{Key, TextFormat};
use fg_core::EditorState;
use fg_i18n::{msg, t};

use crate::lsp_client::Waker;
use crate::glob::PathFilter;
use crate::panels::bottom_dock;
use crate::project_search::{self, FileMatches, Matcher, Scope, SearchEvent, SearchHandle, SearchQuery};
use crate::style::icons;
use crate::widgets::modal::show_modal;

/// Typing waits this long after the last key before searching, so each
/// keystroke of a word does not start (and cancel) a walk of the project.
const DEBOUNCE: Duration = Duration::from_millis(250);

/// A match the user clicked: the file, the 0-based line and character
/// column of the match, and its length in characters (selected on arrival).
pub type SearchClick = (PathBuf, usize, usize, usize);

/// What the panel asks of the app this frame.
pub enum SearchAction {
    Open(SearchClick),
    Replace(ReplaceRequest),
}

/// Replace All, confirmed, or a result's own button: every match of
/// `matcher` in `files` becomes `replacement` (its `\n`/`\t` already read
/// for a regex query).
pub struct ReplaceRequest {
    pub files: Vec<PathBuf>,
    pub matcher: Matcher,
    pub replacement: String,
    /// Only the match at this 0-based line and character column, in the one
    /// file listed (`Matcher::replace_one_in`).
    pub only: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    File(usize),
    Match(usize, usize),
}

#[derive(Default)]
pub struct SearchPanelState {
    query: SearchQuery,
    /// When the query was last typed into, until its search starts.
    edited_at: Option<Instant>,
    handle: Option<SearchHandle>,
    files: Vec<FileMatches>,
    /// `files` flattened for the list, built as results arrive.
    rows: Vec<Row>,
    total: usize,
    capped: bool,
    /// Why nothing could be searched: the regex option is on and the query
    /// does not compile, or a file pattern does not.
    invalid: Option<String>,
    focus_query: bool,
    /// The include/exclude row is showing, and what it holds.
    filters_open: bool,
    include: String,
    exclude: String,
    replace_open: bool,
    replacement: String,
    focus_replacement: bool,
    focus_include: bool,
    /// Replace All was clicked and its confirmation is showing.
    confirming: bool,
    /// What the last replace did, shown until the query changes.
    notice: Option<String>,
}

impl SearchPanelState {
    /// Ctrl+Shift+F: the field takes the keyboard. `selection`, the editor's
    /// one-line selection if any, becomes the query and is searched at once.
    pub fn open(&mut self, selection: Option<String>) {
        if let Some(text) = selection.filter(|text| !text.is_empty() && *text != self.query.text) {
            self.query.text = text;
            self.edited_at = Some(Instant::now() - DEBOUNCE);
        }
        self.focus_query = true;
    }

    /// Starts searching the project for the current query, dropping (and so
    /// stopping) any search still running.
    fn start(&mut self, state: &EditorState, wake: Waker) {
        self.edited_at = None;
        self.handle = None;
        self.files.clear();
        self.rows.clear();
        self.total = 0;
        self.capped = false;
        self.invalid = None;
        let Some(project) = state.project.as_ref() else {
            return;
        };
        let Some(matcher) = Matcher::new(&self.query) else {
            if self.query.regex && !self.query.text.is_empty() {
                self.invalid = Some(t().editor.find_invalid_regex.to_string());
            }
            return;
        };
        let scope = match (PathFilter::parse(&self.include), PathFilter::parse(&self.exclude)) {
            (Ok(include), Ok(exclude)) => Scope {
                root: project.root.clone(),
                include,
                exclude,
            },
            (Err(glob), _) | (_, Err(glob)) => {
                self.invalid = Some(msg::search_invalid_glob(&glob));
                return;
            }
        };
        let mut files = Vec::new();
        crate::panels::go_to_file::all_files(&project.tree, &mut files);
        // An unsaved tab is searched as the editor shows it.
        let open_buffers = state
            .open_tabs
            .iter()
            .filter(|doc| doc.is_dirty())
            .map(|doc| (doc.path.clone(), doc.buffer.to_string()))
            .collect();
        self.handle = Some(project_search::start(files, scope, open_buffers, matcher, wake));
    }

    fn receive(&mut self, events: Vec<SearchEvent>) {
        for event in events {
            match event {
                SearchEvent::File(file) => {
                    let index = self.files.len();
                    self.rows.push(Row::File(index));
                    self.rows.extend((0..file.matches.len()).map(|m| Row::Match(index, m)));
                    self.total += file.matches.len();
                    self.files.push(file);
                }
                SearchEvent::Done { capped } => {
                    self.capped = capped;
                    self.handle = None;
                }
            }
        }
    }

    /// The app replaced `matches` matches in `files` files: say so, and
    /// search again so the list shows what is left.
    pub fn replaced(&mut self, matches: usize, files: usize) {
        self.notice = Some(msg::replaced_in_files(&counts(matches, files)));
        self.edited_at = Some(Instant::now() - DEBOUNCE);
    }

    /// A finished search that found nothing.
    fn found_nothing(&self) -> bool {
        self.handle.is_none() && self.edited_at.is_none() && self.invalid.is_none() && self.total == 0
    }

    /// Replace All is offered only for a finished search whose every match
    /// is listed: past the cap, files beyond it would be left unseen.
    fn can_replace(&self) -> bool {
        self.handle.is_none() && self.edited_at.is_none() && self.invalid.is_none() && self.total > 0 && !self.capped
    }

    /// Replace All's request: every listed file.
    fn replace_all_request(&self) -> Option<ReplaceRequest> {
        self.replace_request(self.files.iter().map(|file| file.path.clone()).collect(), None)
    }

    fn replace_request(&self, files: Vec<PathBuf>, only: Option<(usize, usize)>) -> Option<ReplaceRequest> {
        let matcher = Matcher::new(&self.query)?;
        let replacement = if self.query.regex {
            crate::widgets::editor::unescape_replacement(&self.replacement)
        } else {
            self.replacement.clone()
        };
        Some(ReplaceRequest {
            files,
            matcher,
            replacement,
            only,
        })
    }

    fn summary(&self) -> Option<String> {
        if let Some(invalid) = &self.invalid {
            return Some(invalid.clone());
        }
        if self.query.text.is_empty() {
            return None;
        }
        Some(if self.handle.is_some() || self.edited_at.is_some() {
            t().dock.searching.to_string()
        } else if self.capped {
            msg::search_capped(self.total, self.files.len())
        } else if self.total == 0 {
            t().dock.search_no_results.to_string()
        } else {
            counts(self.total, self.files.len())
        })
    }
}

/// "3 matches in 2 files", "1 match", ...
fn counts(matches: usize, files: usize) -> String {
    if matches == 1 {
        t().dock.search_one_result.to_string()
    } else if files == 1 {
        msg::search_summary_one_file(matches)
    } else {
        msg::search_summary(matches, files)
    }
}

fn query_id() -> egui::Id {
    egui::Id::new("find_in_files_query")
}

pub fn show(ui: &mut egui::Ui, panel: &mut SearchPanelState, state: &EditorState) -> Option<SearchAction> {
    let Some(project) = state.project.as_ref() else {
        ui.label(t().dock.search_no_project);
        return None;
    };
    let ctx = ui.ctx().clone();
    let wake: Waker = Arc::new(move || ctx.request_repaint());
    if let Some(handle) = &panel.handle {
        let events = handle.poll();
        panel.receive(events);
    }

    let mut search_now = false;
    let mut toggle_width = 0.0;
    ui.horizontal(|ui| {
        let chevron = if panel.replace_open {
            icons::CHEVRON_DOWN
        } else {
            icons::CHEVRON_RIGHT
        };
        let toggle = ui
            .button(chevron.to_string())
            .on_hover_text(t().dock.search_toggle_replace);
        toggle_width = toggle.rect.width() + ui.spacing().item_spacing.x;
        if toggle.clicked() {
            panel.replace_open = !panel.replace_open;
            // Taken on the next frame: a request made on the click's own
            // frame did not hold live (it did in the test harness).
            panel.focus_replacement = panel.replace_open;
            ui.ctx().request_repaint();
        }
        let response = ui.add(
            egui::TextEdit::singleline(&mut panel.query.text)
                .id(query_id())
                .hint_text(t().dock.search_hint)
                .desired_width(320.0),
        );
        if std::mem::take(&mut panel.focus_query) {
            response.request_focus();
        }
        if response.changed() {
            panel.edited_at = Some(Instant::now());
            panel.notice = None;
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            search_now = true;
            response.request_focus();
        }
        let toggles = [
            (&mut panel.query.case_sensitive, icons::CASE_SENSITIVE, t().editor.find_match_case),
            (&mut panel.query.whole_word, icons::WHOLE_WORD, t().editor.find_whole_word),
            (&mut panel.query.regex, icons::REGEX, t().editor.find_regex),
        ];
        for (flag, icon, hint) in toggles {
            if ui
                .add(egui::Button::selectable(*flag, icon.to_string()))
                .on_hover_text(hint)
                .clicked()
            {
                *flag = !*flag;
                search_now = true;
                panel.notice = None;
            }
        }
        // After a replace that left nothing, its notice says enough.
        let nothing_left = panel.notice.is_some() && panel.found_nothing();
        let filters = ui
            .add(egui::Button::selectable(panel.filters_open, "\u{2026}"))
            .on_hover_text(t().dock.search_toggle_filters);
        if filters.clicked() {
            panel.filters_open = !panel.filters_open;
            panel.focus_include = panel.filters_open;
            ui.ctx().request_repaint();
        }
        if let Some(summary) = panel.summary().filter(|_| !nothing_left) {
            ui.label(summary);
        }
        // Beside Replace All when that row shows: past the summary, a
        // narrow dock cut it off.
        if !panel.replace_open
            && let Some(notice) = &panel.notice
        {
            ui.weak(notice);
        }
    });
    if panel.replace_open {
        ui.horizontal(|ui| {
            ui.add_space(toggle_width);
            let field = ui.add(
                egui::TextEdit::singleline(&mut panel.replacement)
                    .id(query_id().with("replacement"))
                    .hint_text(t().dock.search_replace_hint)
                    .desired_width(320.0),
            );
            if std::mem::take(&mut panel.focus_replacement) {
                field.request_focus();
            }
            let button = egui::Button::new(format!("{} {}", icons::REPLACE_ALL, t().editor.find_replace_all));
            let response = ui.add_enabled(panel.can_replace(), button);
            let response = if panel.capped {
                response.on_disabled_hover_text(t().dock.search_replace_capped)
            } else {
                response
            };
            if response.clicked() {
                panel.confirming = true;
            }
            if let Some(notice) = &panel.notice {
                ui.weak(notice);
            }
        });
    }
    if panel.filters_open {
        ui.horizontal(|ui| {
            ui.add_space(toggle_width);
            let fields = [
                (&mut panel.include, "include", t().dock.search_include_hint),
                (&mut panel.exclude, "exclude", t().dock.search_exclude_hint),
            ];
            for (text, salt, hint) in fields {
                let response = ui.add(
                    egui::TextEdit::singleline(text)
                        .id(query_id().with(salt))
                        .hint_text(hint)
                        .desired_width(240.0),
                );
                if salt == "include" && std::mem::take(&mut panel.focus_include) {
                    response.request_focus();
                }
                if response.changed() {
                    panel.edited_at = Some(Instant::now());
                    panel.notice = None;
                }
            }
        });
    }
    let mut action = confirm_replace(ui, panel).map(SearchAction::Replace);
    if let Some(at) = panel.edited_at {
        let left = DEBOUNCE.saturating_sub(at.elapsed());
        if left.is_zero() {
            search_now = true;
        } else {
            ui.ctx().request_repaint_after(left);
        }
    }
    if search_now {
        panel.start(state, wake);
    }
    ui.separator();

    let mut clicked = None;
    // A result's own replace button: the file's index, and the match's line
    // and column for one match.
    let mut replace_one: Option<(usize, Option<(usize, usize)>)> = None;
    let row_buttons = panel.replace_open && panel.can_replace();
    let row_height = bottom_dock::row_height(ui);
    egui::ScrollArea::vertical().id_salt("search_results")
        .auto_shrink([false, false])
        .show_rows(ui, row_height, panel.rows.len(), |ui, range| {
            ui.spacing_mut().interact_size.y = row_height;
            for row in &panel.rows[range] {
                match *row {
                    Row::File(index) => {
                        let file = &panel.files[index];
                        let label = format!(
                            "{} {}  ({})",
                            icons::for_file(&file.path),
                            relative(&project.root, &file.path),
                            file.matches.len()
                        );
                        let response = ui
                            .horizontal(|ui| {
                                if row_buttons
                                    && row_button(
                                        ui,
                                        icons::REPLACE_ALL,
                                        t().dock.search_replace_file,
                                        &relative(&project.root, &file.path),
                                    )
                                {
                                    replace_one = Some((index, None));
                                }
                                ui.add(egui::Label::new(egui::RichText::new(label).monospace().strong()).sense(egui::Sense::click()))
                            })
                            .inner;
                        if response.clicked()
                            && let Some(first) = file.matches.first()
                        {
                            clicked = Some((file.path.clone(), first.line, first.column, first.length));
                        }
                    }
                    Row::Match(file_index, index) => {
                        let file = &panel.files[file_index];
                        let found = &file.matches[index];
                        let job = match_row(ui, found);
                        let response = ui
                            .horizontal(|ui| {
                                if row_buttons
                                    && row_button(
                                        ui,
                                        icons::REPLACE,
                                        t().dock.search_replace_match,
                                        &format!("{}:{}", found.line + 1, found.column + 1),
                                    )
                                {
                                    replace_one = Some((file_index, Some((found.line, found.column))));
                                }
                                ui.add(egui::Label::new(job).sense(egui::Sense::click()).truncate())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                            })
                            .inner;
                        if response.clicked() {
                            clicked = Some((file.path.clone(), found.line, found.column, found.length));
                        }
                    }
                }
            }
        });
    if let Some(click) = clicked {
        action = Some(SearchAction::Open(click));
    }
    if let Some((file, only)) = replace_one
        && let Some(request) = panel.replace_request(vec![panel.files[file].path.clone()], only)
    {
        action = Some(SearchAction::Replace(request));
    }
    action
}

/// A result row's small replace button, true when clicked. `what` (the
/// file, or the match's `line:column`) tells the buttons apart to a screen
/// reader.
fn row_button(ui: &mut egui::Ui, icon: char, hint: &str, what: &str) -> bool {
    let response = ui.add(egui::Button::new(icon.to_string()).small()).on_hover_text(hint);
    let label = format!("{hint} {what}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    response.clicked()
}

/// Replace All's confirmation, while it is showing: the request once
/// confirmed. Closed files are written at once, so it says that too.
fn confirm_replace(ui: &egui::Ui, panel: &mut SearchPanelState) -> Option<ReplaceRequest> {
    if !panel.confirming {
        return None;
    }
    // The list changed under the dialog (a search started): nothing to confirm.
    if !panel.can_replace() {
        panel.confirming = false;
        return None;
    }
    let what = counts(panel.total, panel.files.len());
    let mut confirmed = false;
    let mut cancelled = false;
    let outcome = show_modal(ui, "replace_in_files_confirm", Some(()), |ui, ()| {
        ui.label(msg::replace_in_files_confirm(&what));
        ui.label(t().dock.search_replace_note);
        ui.horizontal(|ui| {
            confirmed = ui.button(t().editor.find_replace_all).clicked();
            cancelled = ui.button(t().common.cancel).clicked();
        });
    });
    // Escape cancels, as the Cancel button does.
    if cancelled || matches!(outcome, Some((_, true))) {
        panel.confirming = false;
    }
    if !confirmed {
        return None;
    }
    panel.confirming = false;
    panel.replace_all_request()
}

/// `path` relative to the project root, `/`-separated.
pub(crate) fn relative(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// `  12  the line, with the match highlighted`.
fn match_row(ui: &egui::Ui, found: &project_search::LineMatch) -> LayoutJob {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let visuals = ui.visuals();
    let plain = TextFormat::simple(font.clone(), visuals.text_color());
    let mut job = LayoutJob::default();
    job.append(&format!("    {:>5}  ", found.line + 1), 0.0, TextFormat::simple(font.clone(), visuals.weak_text_color()));
    let text = &found.text;
    let range = found.highlight.clone();
    job.append(&text[..range.start], 0.0, plain.clone());
    job.append(
        &text[range.clone()],
        0.0,
        TextFormat {
            background: visuals.selection.bg_fill,
            ..plain.clone()
        },
    );
    job.append(&text[range.end..], 0.0, plain);
    job
}

#[cfg(test)]
#[path = "search_panel_test.rs"]
mod search_panel_test;
