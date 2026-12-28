//! Quick-fix intention actions (`PLAN.md` Track 15 Phase 1): a gutter
//! lightbulb on the caret's own line, shown once a `textDocument/
//! codeAction` request against that line's active LSP diagnostic (if any)
//! resolves with at least one offer this client can apply on its own —
//! only those are ever offered, matching this phase's own stated scope
//! ("picking one applies its `WorkspaceEdit` via the existing edit-
//! application path"). See `offer_from_item`'s own doc comment for the two
//! real reply shapes that counts as (a `CodeAction` literal's own `edit`
//! field, and jdtls' real `java.apply.workspaceEdit` `Command` convention
//! — found live, not assumed, while closing this very checkpoint: every
//! quick fix a real jdtls 1.60.0 offered for an unused-import warning came
//! back the second way, not the first). Any other bare `Command` is
//! filtered out rather than attempted: actually invoking one for real
//! would need `workspace/executeCommand` plus handling a server-initiated
//! `workspace/applyEdit` request in response, neither of which exists in
//! this codebase yet — out of scope here, not silently broken.
//!
//! Structurally mirrors `hover::HoverState`'s own request-in-flight/
//! poll-once-a-frame shape, just keyed off the caret's line and its
//! diagnostic rather than pointer dwell (and with no artificial delay — a
//! lightbulb appearing is its own soft signal, not an intrusive popup).
//! Like `rename::RenameBox`, this only owns the gutter/popup UI and the
//! request itself; actually applying a picked edit happens at `app.rs`
//! level (`take_confirmed`) via the shared `crate::workspace_edit::apply`
//! — a code action's edit can touch files this one document's own widget
//! has no access to, same as a rename's can. Unlike rename, picking an
//! offer needs no further network round-trip (the edit was already
//! resolved by the initial reply), so there's no app.rs-level polling
//! state of its own the way `rename::RenameState` needs.
//!
//! An extension's own fixes (`syntax::project_fixes`: a missing dependency
//! added to the build file) are listed first, before the server has answered.
//! One for a name used without an import waits for that answer: a server that
//! can import the name has it on the classpath, so nothing is missing. When it
//! can only import another one of the same simple name (Spring's `@Value`, not
//! Lombok's), its offers come first.
//!
//! Last comes an extension's search for the library of a name nobody knows
//! (`syntax::library_search`). It uses the network, so it runs only once it is
//! picked: the picker stays, and lists what was found when that is there.
//!
//! While no server knows the project nothing reports a name without its import.
//! Alt+Enter on one asks for it all the same (`look_for_imports`), and the
//! picker lists what the project and its libraries have of that name
//! (`name_completion`). They may still have to be read, so it opens when they
//! are.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::{Document, OfferedFix};
use fg_i18n::{msg, t};
use fg_extension::LocalizedText;
use ropey::Rope;

use super::completion::show_list;
use super::text_area::TextAreaOutput;
use crate::lsp_client::ResponseError;
use crate::lsp_state::LspState;
use crate::pinned_download::fetch_text;
use crate::style::theme;

/// Gutter width reserved for the lightbulb column — held for as long as a
/// language server serves the document (`widget.rs`), so the lightbulb
/// appearing and disappearing never moves the text.
pub(super) const GUTTER_WIDTH: f32 = 14.0;

/// One resolved offer: a title to show in the picker, and what it applies if
/// picked. A server's is only ever built from a `CodeAction` whose own `edit`
/// field was `Some` — see this module's own doc comment for why a bare
/// `Command` is filtered out rather than attempted.
struct Offer {
    title: String,
    fix: QuickFix,
}

impl Offer {
    /// The name a project fix would import besides changing the project.
    fn imported_name(&self) -> Option<&str> {
        match &self.fix {
            QuickFix::Project { fix, .. } => fix.import.as_deref(),
            QuickFix::Edit(_) | QuickFix::Text { .. } | QuickFix::AllOfLinter { .. } | QuickFix::Search(_) => None,
        }
    }

    /// Whether a server's edit writes the qualified `name`: it imports it, or
    /// qualifies the use.
    fn writes(&self, name: &str) -> bool {
        self.inserts(|text| {
            text.match_indices(name)
                .any(|(at, _)| !text[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
    }

    /// Whether a server's edit imports something with `name`'s simple name.
    fn imports_a_namesake_of(&self, name: &str) -> bool {
        let simple_name = name.rsplit('.').next();
        self.inserts(|text| {
            text.lines()
                .filter_map(|line| line.trim().strip_prefix("import "))
                .any(|path| path.trim_end_matches(';').trim_end().rsplit('.').next() == simple_name)
        })
    }

    /// Whether any text a server's edit inserts passes `test`.
    fn inserts(&self, test: impl Fn(&str) -> bool) -> bool {
        match &self.fix {
            QuickFix::Edit(edit) => crate::workspace_edit::inserted_texts(edit).iter().any(|text| test(text)),
            QuickFix::Project { .. } | QuickFix::Text { .. } | QuickFix::AllOfLinter { .. } | QuickFix::Search(_) => false,
        }
    }
}

/// What a picked offer changes, for `app.rs` to apply.
#[derive(Clone)]
pub enum QuickFix {
    Edit(lsp_types::WorkspaceEdit),
    /// A linter's, to the text the file at `path` has now.
    Text {
        path: PathBuf,
        edits: Vec<fg_extension::SaveEdit>,
    },
    /// A linter's own way to mend all of the file at `path`.
    AllOfLinter {
        path: PathBuf,
        command: fg_extension::CommandSpec,
    },
    Project {
        fix: syntax::ProjectFix,
        /// The file with the problem, which `ProjectFix::import` is for.
        source_file: PathBuf,
    },
    /// Runs in the picker, which then offers what it finds: never handed over.
    Search(syntax::LibrarySearch),
}

/// How a search gets a page's text.
type Fetch = fn(&str) -> Result<String, String>;

/// A search under way.
struct Searching {
    name: String,
    found: Receiver<Result<Vec<syntax::ProjectFix>, String>>,
}

struct Tracked {
    doc_path: PathBuf,
    line: usize,
    version: i32,
    pending: Option<Receiver<Result<serde_json::Value, ResponseError>>>,
    /// The fixes of the linter and of imports the offers were made with.
    lint_fixes: Vec<OfferedFix>,
    offers: Vec<Offer>,
    /// Project fixes that also import a name, not shown until the server's
    /// reply says whether it could import that name itself.
    held_back: Vec<Offer>,
    /// Set once the lightbulb itself is clicked — the picker popup stays
    /// open until a title is picked or focus moves elsewhere, same
    /// "click outside/Escape closes it" shape `RenameBox`'s own popup
    /// uses.
    open: bool,
    /// The row Enter picks.
    selected: usize,
    /// The name, in chars, whose imports the offers are, when the user asked
    /// for them. The caret's line has no lightbulb then.
    name: Option<Range<usize>>,
    /// Whether more of those imports may be found.
    is_looking: bool,
    searching: Option<Searching>,
    /// All the picker says, once a search was picked: that it runs, or that it
    /// found nothing.
    notice: Option<String>,
}

impl Tracked {
    fn is_picking(&self) -> bool {
        self.open && !self.offers.is_empty()
    }

    /// The offer in `row`, picked: handed over, or a search started with `fetch`.
    fn pick(&mut self, row: usize, fetch: Fetch) -> Option<QuickFix> {
        if self.notice.is_some() {
            return None;
        }
        let offer = self.offers.get(row)?;
        let QuickFix::Search(search) = &offer.fix else {
            self.open = false;
            return Some(offer.fix.clone());
        };
        let (tx, found) = std::sync::mpsc::channel();
        self.searching = Some(Searching { name: search.name.clone(), found });
        let search = search.clone();
        // The receiver is gone when the caret went elsewhere meanwhile.
        std::thread::spawn(move || drop(tx.send(syntax::found_libraries(&search, &fetch))));
        self.notice = Some(t().menu.searching_library.to_string());
        self.selected = 0;
        None
    }

    /// Lists what the search found, if it is over.
    fn take_found(&mut self) {
        let Some(searching) = &self.searching else { return };
        let found = match searching.found.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Ok(Vec::new()),
        };
        self.notice = match found {
            Ok(fixes) if fixes.is_empty() => Some(msg::no_library_found(&searching.name)),
            Ok(fixes) => {
                self.offers = fixes.into_iter().filter_map(|fix| project_offer(fix, &self.doc_path)).collect();
                None
            }
            Err(error) => Some(msg::library_search_failed(&error)),
        };
        self.searching = None;
        self.selected = 0;
    }

    /// Takes in the server's offers and the project fixes that waited for
    /// them. A project fix comes first, except one for a name the server
    /// knows another of, and is dropped when the server knows that very one.
    fn settle(&mut self, from_server: Vec<Offer>) {
        let any = |test: &dyn Fn(&Offer) -> bool| from_server.iter().any(test);
        let mut before = Vec::new();
        let mut after = Vec::new();
        for offer in self.held_back.drain(..) {
            let Some(name) = offer.imported_name() else { continue };
            if any(&|server| server.writes(name)) {
                continue;
            }
            let shared = any(&|server| server.imports_a_namesake_of(name));
            if shared { after.push(offer) } else { before.push(offer) }
        }
        self.offers.splice(0..0, before);
        self.offers.extend(from_server);
        self.offers.extend(after);
        // A search is what is left where nobody knows the name.
        self.offers.sort_by_key(|offer| matches!(offer.fix, QuickFix::Search(_)));
        self.pending = None;
    }
}

/// One slot for whichever tab is currently focused — same "one field, not
/// one per open tab" shape `hover`/`rename`/`peek`/`find_references` all
/// already use, for the same reason: only the focused tab's own caret can
/// ever have this tracked.
#[derive(Default)]
pub struct CodeActionGutter {
    tracked: Option<Tracked>,
    /// Set once a popup title is picked; taken by `take_confirmed` —
    /// `app.rs`'s own poll-once-a-frame handoff to `workspace_edit::apply`.
    confirmed: Option<QuickFix>,
}

impl CodeActionGutter {
    /// Same unprompted-background-message concern `HoverState::
    /// wants_repaint` already documents.
    pub fn wants_repaint(&self) -> bool {
        self.tracked.as_ref().is_some_and(|t| t.pending.is_some() || t.is_looking || t.searching.is_some())
    }

    /// Takes whatever offer was just picked (if any) — `app.rs` polls this
    /// once a frame, right after this widget's own `paint`.
    pub fn take_confirmed(&mut self) -> Option<QuickFix> {
        self.confirmed.take()
    }

    /// What the picker would list, once the server has answered.
    #[cfg(test)]
    pub(crate) fn settled_offers(&self) -> Option<Vec<(&str, &QuickFix)>> {
        let tracked = self.tracked.as_ref().filter(|tracked| tracked.pending.is_none())?;
        Some(tracked.offers.iter().map(|offer| (offer.title.as_str(), &offer.fix)).collect())
    }

    /// Drops whatever's tracked — used on a tab switch, same "a different
    /// tab's buffer is now on screen" reasoning `HoverState::clear`'s own
    /// call site already has.
    pub fn clear(&mut self) {
        self.tracked = None;
    }

    /// Opens the picker popup for the caret line's own offers from the
    /// keyboard (Alt+Enter), the same popup clicking the lightbulb toggles
    /// open ("clicking it, or a keyboard shortcut with the cursor on that
    /// line"). A no-op when the caret's line has no resolved
    /// offer yet: nothing to show, exactly as the lightbulb simply isn't
    /// painted in that case. Only inspects offers already resolved as of an
    /// earlier frame, the same one-frame-behind lifecycle the
    /// lightbulb already has. Tells whether it opened.
    pub(super) fn open_picker(&mut self) -> bool {
        let Some(tracked) = self.tracked.as_mut().filter(|tracked| !tracked.offers.is_empty()) else { return false };
        tracked.open = true;
        tracked.selected = 0;
        true
    }

    /// Whether the picker is on screen, and `press` wants its keys.
    pub(super) fn is_picking(&self) -> bool {
        self.tracked.as_ref().is_some_and(Tracked::is_picking)
    }

    /// Takes a key meant for the open picker: the arrows move in it, Enter and
    /// Tab pick, any other closes it.
    pub(super) fn press(&mut self, key: egui::Key) {
        let Some(tracked) = self.tracked.as_mut().filter(|tracked| tracked.is_picking()) else { return };
        match key {
            egui::Key::ArrowUp => tracked.selected = tracked.selected.saturating_sub(1),
            egui::Key::ArrowDown if tracked.notice.is_none() => {
                tracked.selected = (tracked.selected + 1).min(tracked.offers.len() - 1);
            }
            egui::Key::Enter | egui::Key::Tab => self.confirmed = tracked.pick(tracked.selected, fetch_text),
            _ => tracked.open = false,
        }
    }

    /// Opens the picker for the imports of the `name` (in chars) on
    /// `caret_line`, as `set_imports` finds them.
    pub(super) fn look_for_imports(&mut self, doc: &Document, caret_line: usize, name: Range<usize>) {
        self.tracked = Some(Tracked {
            doc_path: doc.path.clone(),
            line: caret_line,
            version: doc.lsp_version,
            pending: None,
            lint_fixes: Vec::new(),
            offers: Vec::new(),
            held_back: Vec::new(),
            open: true,
            selected: 0,
            name: Some(name),
            is_looking: true,
            searching: None,
            notice: None,
        });
    }

    /// The name whose imports are still looked for.
    pub(super) fn looked_for(&self) -> Option<Range<usize>> {
        self.tracked.as_ref().filter(|tracked| tracked.is_looking)?.name.clone()
    }

    /// Has the picker offer `imports`, each a name in full, to the file `doc`.
    /// `is_all` once no more can be found.
    pub(super) fn set_imports(&mut self, doc: &Document, imports: Vec<String>, is_all: bool) {
        let Some(tracked) = &mut self.tracked else { return };
        let selected = tracked.offers.get(tracked.selected).map(|offer| offer.title.clone());
        let offers = imports.into_iter().map(|name| Offer {
            title: msg::import_name(&name),
            fix: QuickFix::Project {
                fix: syntax::ProjectFix { id: String::new(), title: Vec::new(), file: None, also: Vec::new(), import: Some(name) },
                source_file: doc.path.clone(),
            },
        });
        tracked.offers = offers.collect();
        tracked.selected = tracked.offers.iter().position(|offer| Some(&offer.title) == selected.as_ref()).unwrap_or(0);
        tracked.is_looking = !is_all;
        tracked.open = !(is_all && tracked.offers.is_empty());
    }

    /// Called once a frame with `doc` and whichever line the caret is
    /// currently on. Fires a `textDocument/codeAction` request the instant
    /// that line's own active diagnostic (`doc.lsp_diagnostics` only — the
    /// Checkstyle/PMD/SpotBugs sources have no language server behind them
    /// to ask) changes, and polls whatever's already in flight. The linter's
    /// fixes for that line are there without asking, and come first.
    pub(crate) fn update(&mut self, doc: &mut Document, caret_line: usize, lsp: &mut LspState) {
        let is_here = |t: &Tracked| t.doc_path == doc.path && t.line == caret_line && t.version == doc.lsp_version;
        if self.tracked.as_ref().is_some_and(|t| t.name.is_some() && t.open && is_here(t)) {
            return;
        }
        let diagnostic = diagnostic_on_line(doc, caret_line);
        let lint_fixes = || crate::linting::fixes_on_line(doc, caret_line);
        if diagnostic.is_none() && lint_fixes().next().is_none() {
            self.tracked = None;
            return;
        }
        let stays = self.tracked.as_ref().is_some_and(|t| t.name.is_none() && is_here(t) && t.lint_fixes.iter().eq(lint_fixes()));
        if !stays {
            let lint_fixes: Vec<OfferedFix> = lint_fixes().cloned().collect();
            let mut offers = lint_offers(doc, &lint_fixes);
            let pending = diagnostic.as_ref().and_then(|diagnostic| lsp.request_code_action(doc, diagnostic));
            let of_project = diagnostic.map(|diagnostic| project_offers(doc, &diagnostic)).unwrap_or_default();
            let (held_back, at_once): (Vec<Offer>, Vec<Offer>) =
                of_project.into_iter().partition(|offer| pending.is_some() && offer.imported_name().is_some());
            offers.extend(at_once);
            self.tracked = Some(Tracked {
                doc_path: doc.path.clone(),
                line: caret_line,
                version: doc.lsp_version,
                pending,
                lint_fixes,
                offers,
                held_back,
                open: false,
                selected: 0,
                name: None,
                is_looking: false,
                searching: None,
                notice: None,
            });
        }
        let Some(tracked) = self.tracked.as_mut() else { return };
        tracked.take_found();
        if let Some(rx) = &tracked.pending {
            match rx.try_recv() {
                Ok(Ok(value)) => tracked.settle(offers_from_response(value)),
                // A rejected request or a server that exited mid-request
                // both degrade the same way every other best-effort LSP
                // path in this app does: no lightbulb of the server's,
                // nothing surfaced.
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => tracked.settle(Vec::new()),
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// Paints the lightbulb — only once `tracked.offers` is non-empty (no
    /// placeholder while a request is still in flight, matching `hover`'s
    /// own "nothing shown until there's real content" rule) — at the
    /// caret line's own row, in the gutter sliver `gutter_left` names.
    /// Clicking it opens the picker popup; clicking a title in it records
    /// that offer's edit into `confirmed`, and is told by `true`; a click
    /// outside closes the popup without picking. The imports the user asked for
    /// are listed at their name in `buffer` instead.
    #[expect(clippy::too_many_arguments, reason = "each is the frame's own state, as for `CompletionState::paint`")]
    pub(super) fn paint(
        &mut self,
        ui: &egui::Ui,
        id: egui::Id,
        out: &TextAreaOutput,
        buffer: &Rope,
        gutter_left: f32,
        pane_rect: egui::Rect,
        dark_mode: bool,
    ) -> bool {
        let Some(tracked) = self.tracked.as_mut().filter(|tracked| !tracked.offers.is_empty()) else { return false };
        let rect = if let Some(name) = &tracked.name {
            let Some(rect) = out.char_rect(buffer, name.start) else { return false };
            rect
        } else {
            let Some(row_index) = out.row_galleys.iter().position(|(logical, _)| *logical == tracked.line) else {
                return false;
            };
            let y = out.content_origin.y + out.row_offsets[row_index] as f32 * out.row_height;
            let rect = egui::Rect::from_min_size(egui::pos2(gutter_left, y), egui::vec2(GUTTER_WIDTH, out.row_height));

            let bulb_id = id.with(("code_action_lightbulb", tracked.line));
            let response = ui.interact(rect, bulb_id, egui::Sense::click());
            paint_lightbulb(ui.painter(), rect.center(), 4.5, theme::lightbulb(dark_mode));
            if response.clicked() {
                tracked.open = !tracked.open;
                tracked.selected = 0;
            }
            rect
        };
        if !tracked.open {
            return false;
        }

        let text = |title: &str| {
            let format = egui::TextFormat::simple(egui::FontId::default(), ui.visuals().text_color());
            egui::text::LayoutJob::single_section(title.to_string(), format)
        };
        let title = |row: usize| tracked.notice.as_deref().unwrap_or(&tracked.offers[row].title);
        let rows = if tracked.notice.is_some() { 1 } else { tracked.offers.len() };
        let picked = show_list(ui, id, rect, pane_rect, rows, |row| text(title(row)), tracked.selected);
        if let Some(index) = picked {
            self.confirmed = tracked.pick(index, fetch_text);
            return true;
        }
        let list = ui.ctx().memory(|mem| mem.area_rect(id));
        let is_outside = |pos| !rect.contains(pos) && !list.is_some_and(|list| list.contains(pos));
        if ui.ctx().input(|i| i.pointer.any_click()) && ui.ctx().pointer_interact_pos().is_some_and(is_outside) {
            tracked.open = false;
        }
        false
    }
}

/// The first `doc.lsp_diagnostics` entry whose own range starts on `line`
/// — "active" is deliberately just "on the caret's line," not "the caret
/// sits inside its exact byte range," matching how a real IDE's lightbulb
/// reads as available for the whole line a squiggle touches, not just the
/// exact span under the cursor.
fn diagnostic_on_line(doc: &Document, line: usize) -> Option<fg_core::Diagnostic> {
    let len = doc.buffer.len_bytes();
    doc.lsp_diagnostics
        .iter()
        .find(|d| doc.buffer.byte_to_line(d.range.start.min(len)) == line)
        .cloned()
}

/// What would mend the problems of a line, `fixes`, and what the project's linter
/// would do about those of the whole file where some of them are its.
fn lint_offers(doc: &Document, fixes: &[OfferedFix]) -> Vec<Offer> {
    let offer = |title: String, edits| Offer { title, fix: QuickFix::Text { path: doc.path.clone(), edits } };
    let mut offers: Vec<Offer> = fixes.iter().map(|fix| offer(fix.title.clone(), fix.edits.clone())).collect();
    let is_linters = fixes.iter().any(|fix| doc.lint_fixes.contains(fix));
    if is_linters
        && let Some(edits) = crate::linting::all_fixes(doc)
    {
        offers.push(offer(t().menu.fix_all_linter_problems.to_string(), edits));
    }
    let fixers = doc.lint_fixers.iter().filter(|_| is_linters);
    offers.extend(fixers.map(|(name, command)| Offer {
        title: format!("{} ({name})", t().menu.fix_all_linter_problems),
        fix: QuickFix::AllOfLinter { path: doc.path.clone(), command: command.clone() },
    }));
    offers
}

/// What the installed extensions would change in the project's own files for
/// `diagnostic` to go away. Errors only: a warning's import resolves.
fn project_offers(doc: &Document, diagnostic: &fg_core::Diagnostic) -> Vec<Offer> {
    let (Some(language), Some(root)) = (doc.language, doc.project_root.as_deref()) else {
        return Vec::new();
    };
    if diagnostic.severity != fg_core::Severity::Error {
        return Vec::new();
    }
    let source = doc.buffer.to_string();
    let fixes = syntax::project_fixes(language, root, &doc.path, &source, diagnostic.range.start);
    if !fixes.is_empty() {
        return fixes.into_iter().filter_map(|fix| project_offer(fix, &doc.path)).collect();
    }
    let search = syntax::library_search(language, root, &doc.path, &source, diagnostic.range.start);
    let offer = search.and_then(|search| {
        let title = LocalizedText::pick(&search.title, fg_i18n::lang().tag())?.to_string();
        Some(Offer { title, fix: QuickFix::Search(search) })
    });
    offer.into_iter().collect()
}

/// `fix` for a problem in the file at `source_file`.
fn project_offer(fix: syntax::ProjectFix, source_file: &std::path::Path) -> Option<Offer> {
    let title = LocalizedText::pick(&fix.title, fg_i18n::lang().tag())?.to_string();
    Some(Offer { title, fix: QuickFix::Project { fix, source_file: source_file.to_path_buf() } })
}

/// Decodes a raw `textDocument/codeAction` reply into the `Offer`s worth
/// showing — a `null`/malformed reply degrades to an empty list, the same
/// "can't make sense of what the server sent" / "nothing to show"
/// convention every other best-effort LSP decode in this app already
/// follows.
fn offers_from_response(value: serde_json::Value) -> Vec<Offer> {
    let Ok(items) = serde_json::from_value::<Vec<lsp_types::CodeActionOrCommand>>(value) else {
        return Vec::new();
    };
    items.into_iter().filter_map(offer_from_item).collect()
}

/// One `CodeActionOrCommand` item, resolved to an `Offer` if (and only if)
/// it already carries a real `WorkspaceEdit` — no further round-trip
/// needed to apply it. Two real shapes cover every quick fix observed live
/// against a real jdtls 1.60.0 (`PLAN.md` Track 15 Phase 1's own
/// checkpoint — an unused-import fix, among others): a `CodeAction`
/// literal with its own `edit` field set (the shape the LSP spec's
/// `CodeActionLiteralSupport` capability was written for), and — what
/// jdtls actually sends for "Organize imports"/"Remove unused import"/etc,
/// found by *reading the real reply* rather than assuming spec-shaped
/// data — a bare `Command` an extension declares as a client-applied
/// workspace edit (jdtls: `java.apply.workspaceEdit`) whose sole
/// argument *is* the `WorkspaceEdit` to apply, client-side, with nothing
/// further sent back to the server. Every other `Command` name is a real
/// server-side action (`workspace/executeCommand`) this app doesn't
/// implement yet (see this module's own doc comment) and is correctly
/// left out.
fn offer_from_item(item: lsp_types::CodeActionOrCommand) -> Option<Offer> {
    match item {
        lsp_types::CodeActionOrCommand::CodeAction(action) => action.edit.map(|edit| Offer {
            title: action.title,
            fix: QuickFix::Edit(edit),
        }),
        lsp_types::CodeActionOrCommand::Command(command) if syntax::is_workspace_edit_command(&command.command) => {
            let edit = command
                .arguments?
                .into_iter()
                .next()
                .and_then(|arg| serde_json::from_value(arg).ok())?;
            Some(Offer {
                title: command.title,
                fix: QuickFix::Edit(edit),
            })
        }
        lsp_types::CodeActionOrCommand::Command(_) => None,
    }
}

/// A small filled lightbulb, drawn as shapes rather than a text glyph —
/// same reasoning `folding::paint_triangle`'s own doc comment gives: no
/// dependency on the active font actually having a `💡`-shaped glyph (it
/// almost certainly wouldn't, in a monospace code font).
fn paint_lightbulb(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: egui::Color32) {
    painter.circle_filled(center, radius, color);
    let base = egui::Rect::from_center_size(center + egui::vec2(0.0, radius + 1.5), egui::vec2(radius * 1.1, 2.0));
    painter.rect_filled(base, 0.5, color);
}

#[cfg(test)]
#[path = "code_action_test.rs"]
mod code_action_test;
