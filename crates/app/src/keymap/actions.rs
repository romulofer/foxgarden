//! The commands that keys can stand for, each with the id it is stored under
//! and the keys it has from the start: VS Code's, except where the editor had
//! others before, which keep theirs.

use fg_i18n::t;

use super::Chord;
use crate::panels::command_palette::Command;

/// How many tabs have keys of their own.
pub const NUMBERED_TABS: u8 = 9;

/// The ids and keys of `Action::GoToTab`, in order.
const TAB_IDS_AND_KEYS: [(&str, &[&str]); NUMBERED_TABS as usize] = [
    ("go.tab_1", &["Alt+1"]),
    ("go.tab_2", &["Alt+2"]),
    ("go.tab_3", &["Alt+3"]),
    ("go.tab_4", &["Alt+4"]),
    ("go.tab_5", &["Alt+5"]),
    ("go.tab_6", &["Alt+6"]),
    ("go.tab_7", &["Alt+7"]),
    ("go.tab_8", &["Alt+8"]),
    ("go.tab_9", &["Alt+9"]),
];

/// A command of the palette, or one that only keys (and sometimes a menu) reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Palette(Command),
    CommandPalette,
    HttpRoutes,
    SplitEditor,
    /// The left pane or the right one, `0` or `1`.
    FocusPane(u8),
    /// The tab at this place in the tab bar, from `0`.
    GoToTab(u8),
    Stop,
    StepOver,
    StepInto,
    StepOut,
    Undo,
    Redo,
    SelectAll,
    ToggleLineComment,
    MoveLinesUp,
    MoveLinesDown,
    DuplicateLineUp,
    DuplicateLineDown,
    JoinLines,
    DeleteLines,
    InsertLineBelow,
    InsertLineAbove,
    IndentLines,
    OutdentLines,
    ToUppercase,
    ToLowercase,
    GenerateAccessors,
    SelectLine,
    SelectNextOccurrence,
    SelectNextOccurrenceMatchingCase,
    ExpandSelection,
    ShrinkSelection,
    Complete,
    ParameterInfo,
    QuickFix,
    GoToDefinition,
    PeekDefinition,
    FindReferences,
    Rename,
    PreviousDiagnostic,
    FindNext,
    FindPrevious,
    ToggleBreakpoint,
}

impl From<Command> for Action {
    fn from(command: Command) -> Self {
        Self::Palette(command)
    }
}

impl Action {
    /// Those the palette does not list.
    const OTHERS: [Self; 42] = [
        Self::CommandPalette,
        Self::HttpRoutes,
        Self::SplitEditor,
        Self::FocusPane(0),
        Self::FocusPane(1),
        Self::Stop,
        Self::StepOver,
        Self::StepInto,
        Self::StepOut,
        Self::Undo,
        Self::Redo,
        Self::SelectAll,
        Self::ToggleLineComment,
        Self::MoveLinesUp,
        Self::MoveLinesDown,
        Self::DuplicateLineUp,
        Self::DuplicateLineDown,
        Self::JoinLines,
        Self::DeleteLines,
        Self::InsertLineBelow,
        Self::InsertLineAbove,
        Self::IndentLines,
        Self::OutdentLines,
        Self::ToUppercase,
        Self::ToLowercase,
        Self::GenerateAccessors,
        Self::SelectLine,
        Self::SelectNextOccurrence,
        Self::SelectNextOccurrenceMatchingCase,
        Self::ExpandSelection,
        Self::ShrinkSelection,
        Self::Complete,
        Self::ParameterInfo,
        Self::QuickFix,
        Self::GoToDefinition,
        Self::PeekDefinition,
        Self::FindReferences,
        Self::Rename,
        Self::PreviousDiagnostic,
        Self::FindNext,
        Self::FindPrevious,
        Self::ToggleBreakpoint,
    ];

    pub fn all() -> impl Iterator<Item = Self> {
        Command::ALL.into_iter().map(Self::Palette).chain(Self::OTHERS).chain((0..NUMBERED_TABS).map(Self::GoToTab))
    }

    /// What it is stored under. Never changed, or the user's keys are lost.
    pub fn id(self) -> &'static str {
        self.id_and_keys().0
    }

    pub fn default_chords(self) -> Vec<Chord> {
        self.id_and_keys().1.iter().filter_map(|chord| chord.parse().ok()).collect()
    }

    pub(super) fn id_and_keys(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Palette(command) => palette_id_and_keys(command),
            Self::CommandPalette => ("palette", &["Ctrl+Shift+P", "F1"]),
            Self::HttpRoutes => ("go.http_routes", &["Ctrl+Shift+E"]),
            Self::SplitEditor => ("view.split_editor", &["Ctrl+\\"]),
            Self::FocusPane(0) => ("view.focus_left_pane", &["Ctrl+1"]),
            Self::FocusPane(_) => ("view.focus_right_pane", &["Ctrl+2"]),
            Self::GoToTab(place) => TAB_IDS_AND_KEYS[usize::from(place)],
            Self::Stop => ("run.stop", &["Shift+F5"]),
            Self::StepOver => ("debug.step_over", &["F10"]),
            Self::StepInto => ("debug.step_into", &["F11"]),
            Self::StepOut => ("debug.step_out", &["Shift+F11"]),
            Self::Undo => ("edit.undo", &["Ctrl+Z"]),
            Self::Redo => ("edit.redo", &["Ctrl+Shift+Z", "Ctrl+Y"]),
            Self::SelectAll => ("edit.select_all", &["Ctrl+A"]),
            Self::ToggleLineComment => ("edit.toggle_line_comment", &["Ctrl+/"]),
            Self::MoveLinesUp => ("edit.move_lines_up", &["Alt+Up"]),
            Self::MoveLinesDown => ("edit.move_lines_down", &["Alt+Down"]),
            Self::DuplicateLineUp => ("edit.duplicate_line_up", &["Alt+Shift+Up"]),
            Self::DuplicateLineDown => ("edit.duplicate_line_down", &["Alt+Shift+Down"]),
            Self::JoinLines => ("edit.join_lines", &["Ctrl+J"]),
            Self::DeleteLines => ("edit.delete_lines", &["Ctrl+Shift+K"]),
            Self::InsertLineBelow => ("edit.insert_line_below", &["Ctrl+Enter"]),
            Self::InsertLineAbove => ("edit.insert_line_above", &["Ctrl+Shift+Enter"]),
            Self::IndentLines => ("edit.indent_lines", &["Ctrl+]"]),
            Self::OutdentLines => ("edit.outdent_lines", &["Ctrl+["]),
            Self::ToUppercase => ("edit.to_uppercase", &["Ctrl+Shift+U"]),
            Self::ToLowercase => ("edit.to_lowercase", &["Ctrl+Shift+L"]),
            Self::GenerateAccessors => ("edit.generate_accessors", &["Ctrl+Shift+G"]),
            Self::SelectLine => ("edit.select_line", &["Ctrl+L"]),
            Self::SelectNextOccurrence => ("edit.select_next_occurrence", &["Ctrl+D"]),
            Self::SelectNextOccurrenceMatchingCase => {
                ("edit.select_next_occurrence_matching_case", &["Ctrl+Shift+D"])
            }
            // On macOS those with Alt select by word.
            Self::ExpandSelection if cfg!(target_os = "macos") => ("edit.expand_selection", &["Ctrl+W"]),
            Self::ExpandSelection => ("edit.expand_selection", &["Ctrl+W", "Alt+Shift+Right"]),
            Self::ShrinkSelection if cfg!(target_os = "macos") => ("edit.shrink_selection", &["Ctrl+Shift+W"]),
            Self::ShrinkSelection => ("edit.shrink_selection", &["Ctrl+Shift+W", "Alt+Shift+Left"]),
            Self::Complete => ("edit.complete", &["Ctrl+Space"]),
            Self::ParameterInfo => ("edit.parameter_info", &["Ctrl+Shift+Space"]),
            Self::QuickFix => ("edit.quick_fix", &["Alt+Enter", "Ctrl+."]),
            Self::GoToDefinition => ("go.definition", &["F12"]),
            Self::PeekDefinition => ("go.peek_definition", &["Alt+F12"]),
            Self::FindReferences => ("go.references", &["Shift+F12"]),
            Self::Rename => ("edit.rename", &["F2"]),
            Self::PreviousDiagnostic => ("go.previous_diagnostic", &["Shift+F8"]),
            Self::FindNext => ("find.next", &["F3"]),
            Self::FindPrevious => ("find.previous", &["Shift+F3"]),
            Self::ToggleBreakpoint => ("debug.toggle_breakpoint", &["F9"]),
        }
    }

    pub fn label(self) -> &'static str {
        let strings = t();
        match self {
            Self::Palette(command) => command.label(),
            Self::CommandPalette => strings.keyboard.command_palette,
            Self::HttpRoutes => strings.palettes.http_routes,
            Self::SplitEditor => strings.tabs.split_editor,
            Self::FocusPane(0) => strings.keyboard.focus_left_pane,
            Self::FocusPane(_) => strings.keyboard.focus_right_pane,
            Self::GoToTab(place) => strings.keyboard.go_to_tab[usize::from(place)],
            Self::Stop => strings.common.stop,
            Self::StepOver => strings.common.debug_step_over,
            Self::StepInto => strings.common.debug_step_into,
            Self::StepOut => strings.common.debug_step_out,
            Self::Undo => strings.editor.undo,
            Self::Redo => strings.editor.redo,
            Self::SelectAll => strings.editor.select_all,
            Self::ToggleLineComment => strings.editor.toggle_line_comment,
            Self::MoveLinesUp => strings.keyboard.move_lines_up,
            Self::MoveLinesDown => strings.keyboard.move_lines_down,
            Self::DuplicateLineUp => strings.keyboard.duplicate_line_up,
            Self::DuplicateLineDown => strings.keyboard.duplicate_line_down,
            Self::JoinLines => strings.keyboard.join_lines,
            Self::DeleteLines => strings.keyboard.delete_lines,
            Self::InsertLineBelow => strings.keyboard.insert_line_below,
            Self::InsertLineAbove => strings.keyboard.insert_line_above,
            Self::IndentLines => strings.keyboard.indent_lines,
            Self::OutdentLines => strings.keyboard.outdent_lines,
            Self::ToUppercase => strings.menu.convert_to_uppercase,
            Self::ToLowercase => strings.menu.convert_to_lowercase,
            Self::GenerateAccessors => strings.keyboard.generate_accessors,
            Self::SelectLine => strings.keyboard.select_line,
            Self::SelectNextOccurrence => strings.keyboard.select_next_occurrence,
            Self::SelectNextOccurrenceMatchingCase => strings.keyboard.select_next_occurrence_matching_case,
            Self::ExpandSelection => strings.keyboard.expand_selection,
            Self::ShrinkSelection => strings.keyboard.shrink_selection,
            Self::Complete => strings.keyboard.complete,
            Self::ParameterInfo => strings.keyboard.parameter_info,
            Self::QuickFix => strings.keyboard.quick_fix,
            Self::GoToDefinition => strings.keyboard.go_to_definition,
            Self::PeekDefinition => strings.keyboard.peek_definition,
            Self::FindReferences => strings.keyboard.find_references,
            Self::Rename => strings.keyboard.rename_symbol,
            Self::PreviousDiagnostic => strings.keyboard.previous_diagnostic,
            Self::FindNext => strings.editor.find_next,
            Self::FindPrevious => strings.editor.find_previous,
            Self::ToggleBreakpoint => strings.keyboard.toggle_breakpoint,
        }
    }

    /// Whether it changes the file it is used in, which a read-only one keeps
    /// out.
    pub fn edits(self) -> bool {
        matches!(
            self,
            Self::Undo
                | Self::Redo
                | Self::ToggleLineComment
                | Self::MoveLinesUp
                | Self::MoveLinesDown
                | Self::DuplicateLineUp
                | Self::DuplicateLineDown
                | Self::JoinLines
                | Self::DeleteLines
                | Self::InsertLineBelow
                | Self::InsertLineAbove
                | Self::IndentLines
                | Self::OutdentLines
                | Self::ToUppercase
                | Self::ToLowercase
                | Self::GenerateAccessors
                | Self::QuickFix
        )
    }

    /// Whether the text area answers it itself.
    pub fn is_the_text_areas(self) -> bool {
        matches!(self, Self::Undo | Self::Redo | Self::SelectAll)
    }

    /// Whether an editor answers it, for the file it shows. The app answers the
    /// others, wherever they are pressed.
    pub fn is_the_editors(self) -> bool {
        match self {
            Self::Palette(command) => {
                matches!(command, Command::NextDiagnostic | Command::Find | Command::Replace)
            }
            Self::CommandPalette | Self::HttpRoutes | Self::SplitEditor | Self::Stop => false,
            Self::FocusPane(_) | Self::GoToTab(_) => false,
            Self::StepOver | Self::StepInto | Self::StepOut => false,
            _ => true,
        }
    }

    /// Whether it only counts while a program is debugged, before any other
    /// command of the same keys.
    pub fn is_of_debugging(self) -> bool {
        matches!(self, Self::StepOver | Self::StepInto | Self::StepOut)
    }
}

fn palette_id_and_keys(command: Command) -> (&'static str, &'static [&'static str]) {
    match command {
        Command::Save => ("file.save", &["Ctrl+S"]),
        Command::SaveAll => ("file.save_all", &["Ctrl+Shift+S"]),
        Command::CloseTab => ("file.close_tab", &["Ctrl+F4"]),
        Command::ReopenClosedTab => ("file.reopen_closed_tab", &["Ctrl+Shift+T"]),
        Command::OpenFolder => ("file.open_folder", &["Ctrl+O"]),
        Command::NewFile => ("file.new", &["Ctrl+N"]),
        Command::NewProject => ("file.new_project", &[]),
        Command::NextTab => ("go.next_tab", &["Ctrl+Tab", "Ctrl+PageDown"]),
        Command::PreviousTab => ("go.previous_tab", &["Ctrl+Shift+Tab", "Ctrl+PageUp"]),
        Command::GoToLine => ("go.line", &["Ctrl+G"]),
        Command::OpenSettings => ("file.settings", &["Ctrl+,"]),
        Command::GoToFile => ("go.file", &["Ctrl+P"]),
        Command::RecentFiles => ("go.recent_file", &["Ctrl+E"]),
        Command::NextDiagnostic => ("go.next_diagnostic", &["F8"]),
        Command::GoToCounterpart => ("go.counterpart", &["Ctrl+Alt+B"]),
        Command::ShowComponents => ("go.components", &[]),
        Command::ToggleSidePanel => ("view.side_panel", &["Ctrl+B"]),
        Command::ToggleBottomPanel => ("view.bottom_panel", &["Ctrl+Shift+J"]),
        Command::ToggleTerminal => ("view.terminal", &["Ctrl+`"]),
        Command::ToggleSourceControl => ("view.source_control", &[]),
        Command::ToggleBuildPanel => ("view.build", &[]),
        Command::ToggleProblems => ("view.problems", &["Ctrl+Shift+M"]),
        Command::ToggleTheme => ("view.theme", &[]),
        Command::MoveToWindow => ("view.move_to_window", &[]),
        Command::ZenMode => ("view.zen_mode", &["F11"]),
        Command::Build => ("run.build", &["Ctrl+Shift+B"]),
        Command::RunProject => ("run.project", &["Ctrl+F5"]),
        Command::DebugProject => ("run.debug_project", &["F5"]),
        Command::RunFile => ("run.file", &[]),
        Command::DebugFile => ("run.debug_file", &[]),
        Command::RunAgain => ("run.again", &["Ctrl+Shift+F5"]),
        Command::RunTests => ("run.tests", &[]),
        Command::RunSourceSetTests => ("run.source_set_tests", &[]),
        Command::FoldAll => ("view.fold_all", &[]),
        Command::ExpandAll => ("view.expand_all", &[]),
        Command::Find => ("find.in_file", &["Ctrl+F"]),
        Command::Replace => ("find.replace", &["Ctrl+H"]),
        Command::FindInFiles => ("find.in_files", &["Ctrl+Shift+F"]),
        Command::FormatDocument => ("edit.format_document", &["Ctrl+Shift+I"]),
        Command::FormatSelection => ("edit.format_selection", &["Ctrl+Alt+I"]),
        Command::SortLines => ("edit.sort_lines", &[]),
        Command::UniqueLines => ("edit.unique_lines", &[]),
    }
}
