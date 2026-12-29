//! The caret, the selection and the undo history of a text area, which other
//! code reads and sets by its id.

use egui::Id;

use crate::widgets::editor::text_area::history::{EditKind, History, Snapshot};
use crate::widgets::editor::text_area::input::{BlockSelection, Caret};

/// Per-widget state persisted across frames (`egui::Context`'s temp storage,
/// the same mechanism `widget.rs` already uses for its own per-widget state
/// — see e.g. `LayoutCacheKey`/`SelectionExpandState` there), keyed by the
/// caller's stable `Id`.
#[derive(Clone)]
pub(super) struct ShellState {
    pub(super) caret: Caret,
    pub(super) preferred_col: Option<usize>,
    pub(super) history: History,
    /// An in-progress or just-finished Alt+drag rectangular selection
    /// (`PLAN.md` Track 7 Phase 1) — `None` outside of that mode. Mutually
    /// exclusive with `caret` having an active selection in practice (an
    /// Alt+drag never touches `caret`), though both fields simply coexist
    /// rather than one being derived from the other, since block selection is
    /// its own mode.
    pub(super) block_selection: Option<BlockSelection>,
    /// The char range currently occupied by an in-progress IME composition
    /// (so the next `Preedit`/`Commit` knows what to replace), or `None`
    /// outside of composition.
    pub(super) ime_range: Option<std::ops::Range<usize>>,
    /// `ui.input(|i| i.time)` as of the caret's last move/edit (or the
    /// widget's last gaining focus) — the same anchor `egui::text_edit::
    /// TextEditState::last_interaction_time` uses to drive `paint_caret`'s
    /// blink cycle, so the caret snaps solid-visible on every keystroke/
    /// click instead of blinking mid-cycle right when the user is looking
    /// at it.
    pub(super) last_interaction: f64,
    /// Set by `set_caret` (an *externally* driven caret jump — Ctrl+D's
    /// occurrence hop, Ctrl+J join, go-to-line, a getter/setter jump, …,
    /// all applied by `widget.rs` *after* this frame's `show` already ran),
    /// consumed once by the next `show` to force its scroll-follows-cursor
    /// branch. Without it those jumps never scroll the viewport: the caret
    /// change is already baked into `caret_at_frame_start` by the time
    /// `show` next loads, so `caret_moved` reads false — unlike an
    /// arrow/Home/End move, which happens *inside* `show` and so moves the
    /// caret between that snapshot and the check.
    pub(super) scroll_to_caret: bool,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            caret: Caret::at(0),
            preferred_col: None,
            history: History::default(),
            block_selection: None,
            ime_range: None,
            last_interaction: 0.0,
            scroll_to_caret: false,
        }
    }
}

pub(super) fn load(ui: &egui::Ui, id: Id) -> ShellState {
    ui.ctx()
        .data_mut(|d| d.get_temp_mut_or_default::<ShellState>(id).clone())
}

pub(super) fn store(ui: &egui::Ui, id: Id, state: ShellState) {
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
}

/// Reads the persisted caret/selection for widget `id`, if `show` has ever
/// run for it — the text_area analogue of `egui::text_edit::TextEditState::
/// load(ctx, id).and_then(|s| s.cursor.char_range())`, for the `widget.rs`
/// interceptions (wrap-selection, Tab/indent, comment toggle, …) that need
/// to know the selection as it stood *before* this frame's `show` call runs,
/// the same timing `TextEditState::load` gives them today.
pub fn peek_caret(ctx: &egui::Context, id: Id) -> Option<Caret> {
    ctx.data(|d| d.get_temp::<ShellState>(id)).map(|s| s.caret)
}

/// Whether a rectangle of text is selected in widget `id`.
pub fn has_block_selection(ctx: &egui::Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<ShellState>(id)).is_some_and(|state| state.block_selection.is_some())
}

/// Overrides the persisted caret/selection for widget `id` ahead of the next
/// `show` call — the analogue of stashing a `manual_cursor_range` for
/// `egui::text_edit::TextEditState::store` to apply. Also breaks the undo
/// run-coalescing (`History::break_run`): an externally-driven caret move —
/// an interception's own edit landing the cursor somewhere, a generated
/// getter/setter jumping to it, … — is exactly the "unrelated change in
/// between" the coalescing rule exists to not silently merge past.
pub fn set_caret(ctx: &egui::Context, id: Id, caret: Caret) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_insert_with(id, ShellState::default);
        state.caret = caret;
        state.preferred_col = None;
        state.history.break_run();
        state.last_interaction = now;
        // An externally-driven jump lands the caret while `show` has already
        // run this frame, so the next `show` must scroll the viewport to it
        // explicitly — its own `caret_moved` check can't see a move that
        // happened between two of its runs. See `ShellState::scroll_to_caret`.
        state.scroll_to_caret = true;
    });
}

/// Moves widget `id`'s caret and selection anchor through `map`, a char
/// offset in the old buffer to one in the new, for an edit made outside the
/// widget that kept the caret's text (a save's normalizing). Unlike
/// `set_caret` it does not scroll: the caret stays where the user left it.
/// Does nothing for a widget `show` has never run for.
pub fn map_caret(ctx: &egui::Context, id: Id, map: impl Fn(usize) -> usize) {
    ctx.data_mut(|d| {
        if d.get_temp::<ShellState>(id).is_none() {
            return;
        }
        let state = d.get_temp_mut_or_default::<ShellState>(id);
        let caret = Caret {
            primary: map(state.caret.primary),
            anchor: map(state.caret.anchor),
        };
        if caret.primary != state.caret.primary {
            state.preferred_col = None;
        }
        state.caret = caret;
    });
}

/// Gives widget `to` the caret and the undo steps of widget `from`, which is
/// shown no more.
pub fn move_state(ctx: &egui::Context, from: Id, to: Id) {
    ctx.data_mut(|data| {
        if let Some(state) = data.remove_temp::<ShellState>(from) {
            data.insert_temp(to, ShellState { scroll_to_caret: true, ..state });
        }
    });
}

/// Records `before` (the whole buffer as it stood just ahead of an edit) as an
/// undo step for widget `id`, with the caret where it stands now. For edits
/// made outside this module's own input handling (`widget.rs`'s comment
/// toggle, line moves, joins, case conversion, generated code, the context
/// menu, a language server's rename, …): `show` checkpoints only what it
/// edits itself, so without this Ctrl+Z would never undo them. Never
/// coalesces with the run before it, and clears redo like any new edit.
/// Does nothing for a widget `show` has never run for: it has no history to
/// add to, and the second editor pane of an unsplit window should not start
/// holding copies of a buffer it never showed.
pub fn record_edit(ctx: &egui::Context, id: Id, before: &str) {
    ctx.data_mut(|d| {
        // `get_temp` clones, which is cheap: the history is behind `Arc`s.
        if d.get_temp::<ShellState>(id).is_none() {
            return;
        }
        let state = d.get_temp_mut_or_default::<ShellState>(id);
        let caret = state.caret;
        state.history.checkpoint(
            Snapshot {
                text: before.to_owned(),
                caret,
            },
            EditKind::Other,
        );
    });
}
