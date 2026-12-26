use egui::Color32;
use syntax::Scope;

/// raylib's `RAYWHITE` (245, 245, 245, 255) — used as the light theme's
/// background, per user request.
pub const RAYWHITE: Color32 = Color32::from_rgb(245, 245, 245);

/// Applies this app's light or dark visuals to `ctx`. Shared by startup
/// restoration (`app::FoxGardenApp::new`, once persisted settings are
/// loaded) and the Settings > Theme menu buttons, so both stay in sync
/// with exactly one place that knows what "light" means for this app — not
/// just `egui::Visuals::light()`, but that plus repainting the background
/// to `RAYWHITE`.
pub fn apply(ctx: &egui::Context, dark_mode: bool) {
    if dark_mode {
        ctx.set_visuals(egui::Visuals::dark());
    } else {
        let mut visuals = egui::Visuals::light();
        visuals.panel_fill = RAYWHITE;
        visuals.window_fill = RAYWHITE;
        visuals.extreme_bg_color = RAYWHITE;
        ctx.set_visuals(visuals);
    }

    // `set_visuals` only ever touches `Style::visuals`, never `Style::
    // spacing` — asserted explicitly, every time this runs, so a scroll bar
    // that should thicken on hover (`ScrollStyle::floating`'s own
    // `floating_width` → `bar_width` growth, already egui's own default)
    // can't stay stuck thin/fixed-size because of a stale `Style` restored
    // from a prior session's persisted `egui::Memory` (`eframe`'s own
    // `persist_egui_memory`, on by default) predating this behavior.
    ctx.all_styles_mut(|style| {
        style.spacing.scroll = egui::style::ScrollStyle::floating();
    });
}

const DARK_TEXT: Color32 = Color32::from_rgb(171, 178, 191);
const LIGHT_TEXT: Color32 = Color32::from_rgb(56, 58, 66);

const DARK_ERROR_SQUIGGLE: Color32 = Color32::from_rgb(224, 82, 82);
const LIGHT_ERROR_SQUIGGLE: Color32 = Color32::from_rgb(202, 42, 42);

const DARK_LINE_NUMBER: Color32 = Color32::from_rgb(92, 99, 112);
const LIGHT_LINE_NUMBER: Color32 = Color32::from_rgb(160, 160, 160);

/// Deliberately subtle — a passive, read-only "here's where else this word
/// appears" cue, not a selection, so it must never compete visually with
/// `egui::Visuals::selection`'s own background fill.
///
/// The dark values are premultiplied with channels above alpha, which egui
/// blends additively: on a dark background that reads as a faint glow, and
/// it is what they were tuned against. On the light background the same
/// trick adds past 255 and clamps to white, so the light values are proper
/// unmultiplied (tinting) colors — see `light_translucent_colors_tint_
/// rather_than_brighten` in `apply_test`.
const DARK_OCCURRENCE_HIGHLIGHT: Color32 = Color32::from_rgba_premultiplied(140, 140, 140, 55);
const LIGHT_OCCURRENCE_HIGHLIGHT: Color32 = Color32::from_rgba_unmultiplied_const(90, 90, 90, 35);

/// Diff gutter marks (`PLAN.md` Track 9 Phase 1) — the same green/red/blue
/// vocabulary every real diff gutter (VS Code, IntelliJ) already uses, so
/// nothing new has to be learned to read it. Full-opacity (unlike the
/// alpha-blended structural cues above): this is a thin 4px bar, not a
/// background fill competing with the code's own text, so there's no
/// legibility reason to mute it.
const DARK_DIFF_ADDED: Color32 = Color32::from_rgb(87, 171, 90);
const LIGHT_DIFF_ADDED: Color32 = Color32::from_rgb(59, 138, 62);
const DARK_DIFF_REMOVED: Color32 = Color32::from_rgb(224, 82, 82);
const LIGHT_DIFF_REMOVED: Color32 = Color32::from_rgb(202, 42, 42);
const DARK_DIFF_MODIFIED: Color32 = Color32::from_rgb(97, 175, 239);
const LIGHT_DIFF_MODIFIED: Color32 = Color32::from_rgb(37, 106, 194);

/// Coverage gutter colors (`PLAN.md` Track 13 Phase 1) — deliberately
/// different hues from the diff gutter's own green/red/blue above (teal/
/// orange/amber vs. green/red/blue) so a file that's both modified *and*
/// covered, with both gutter columns visible at once, still reads as two
/// distinct signals rather than one color coincidentally meaning two
/// different things.
const DARK_COVERAGE_COVERED: Color32 = Color32::from_rgb(38, 198, 148);
const LIGHT_COVERAGE_COVERED: Color32 = Color32::from_rgb(0, 150, 110);
const DARK_COVERAGE_MISSED: Color32 = Color32::from_rgb(255, 138, 101);
const LIGHT_COVERAGE_MISSED: Color32 = Color32::from_rgb(191, 54, 12);
const DARK_COVERAGE_PARTIAL: Color32 = Color32::from_rgb(255, 202, 58);
const LIGHT_COVERAGE_PARTIAL: Color32 = Color32::from_rgb(179, 127, 0);

const DARK_BREAKPOINT: Color32 = Color32::from_rgb(224, 82, 82);
const LIGHT_BREAKPOINT: Color32 = Color32::from_rgb(202, 42, 42);

/// The run gutter's ▶ (`widgets::editor::run_gutter`) — green, the
/// universal "this starts something" color, and distinct from both the
/// breakpoint column's red immediately to its left and
/// `COVERAGE_COVERED`'s own teal-leaning green, which can share the same
/// row. Dimmer at rest than on hover, so a file full of entry points
/// doesn't read as a column of buttons demanding attention.
const DARK_COUNTERPART_MARKER: Color32 = Color32::from_rgb(110, 160, 220);
const LIGHT_COUNTERPART_MARKER: Color32 = Color32::from_rgb(40, 100, 170);
const DARK_COUNTERPART_MARKER_HOVERED: Color32 = Color32::from_rgb(150, 195, 245);
const LIGHT_COUNTERPART_MARKER_HOVERED: Color32 = Color32::from_rgb(20, 70, 140);
const DARK_RUN_MARKER: Color32 = Color32::from_rgb(88, 166, 92);
const LIGHT_RUN_MARKER: Color32 = Color32::from_rgb(56, 132, 60);
const DARK_RUN_MARKER_HOVERED: Color32 = Color32::from_rgb(124, 214, 128);
const LIGHT_RUN_MARKER_HOVERED: Color32 = Color32::from_rgb(30, 104, 34);
const DARK_DEBUG_CURRENT_LINE: Color32 = Color32::from_rgba_unmultiplied_const(229, 192, 84, 50);
const LIGHT_DEBUG_CURRENT_LINE: Color32 = Color32::from_rgba_unmultiplied_const(181, 137, 0, 30);

/// A quick-fix lightbulb (`PLAN.md` Track 15 Phase 1) — amber, the same
/// "actionable suggestion" hue real IDEs already use for this exact
/// affordance, distinct from `error_squiggle`'s red/`DIFF_MODIFIED`'s blue
/// so it never reads as a diagnostic severity of its own.
const DARK_LIGHTBULB: Color32 = Color32::from_rgb(229, 192, 84);
const LIGHT_LIGHTBULB: Color32 = Color32::from_rgb(181, 137, 0);

const DARK_FIND_MATCH: Color32 = Color32::from_rgba_unmultiplied_const(230, 170, 40, 60);
const LIGHT_FIND_MATCH: Color32 = Color32::from_rgba_unmultiplied_const(240, 180, 0, 80);
const DARK_FIND_CURRENT: Color32 = Color32::from_rgba_unmultiplied_const(240, 180, 50, 220);
const LIGHT_FIND_CURRENT: Color32 = Color32::from_rgba_unmultiplied_const(220, 130, 0, 220);

/// A matched bracket pair's outline — distinct from `occurrence_highlight`'s
/// fill (a box outline reads as "these two characters pair up," not "this
/// span is selected/repeated," so it shouldn't share that fill's visual
/// vocabulary). The same grey in both themes, but blended additively in
/// the dark one and as a tint in the light one, for the reason given on
/// `DARK_OCCURRENCE_HIGHLIGHT`.
const DARK_BRACKET_MATCH: Color32 = Color32::from_rgba_premultiplied(120, 120, 120, 110);
const LIGHT_BRACKET_MATCH: Color32 = Color32::from_rgba_unmultiplied_const(120, 120, 120, 110);

/// Whitespace markers and indentation guides are both "structural, not
/// content" cues — deliberately fainter than `line_number` (already the
/// dimmest text-like color in the palette) so a line dense with spaces
/// doesn't out-compete the code itself for attention.
const DARK_STRUCTURE: Color32 = Color32::from_rgba_premultiplied(120, 120, 120, 60);
const LIGHT_STRUCTURE: Color32 = Color32::from_rgba_unmultiplied_const(120, 120, 120, 70);

/// Background band behind sticky-scroll's pinned header lines. Deliberately
/// **opaque** (unlike the alpha-blended structural cues above): its whole job
/// is to occlude the scrolled body text passing underneath the pinned
/// signatures, which a translucent fill couldn't do. A hair off the editor
/// background in each theme so the band still reads as pinned chrome rather
/// than blending invisibly into the content.
const DARK_STICKY_BACKGROUND: Color32 = Color32::from_rgb(45, 48, 56);
const LIGHT_STICKY_BACKGROUND: Color32 = Color32::from_rgb(235, 235, 238);

pub fn sticky_background(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_STICKY_BACKGROUND
    } else {
        LIGHT_STICKY_BACKGROUND
    }
}

/// The editor's default (non-highlighted) text color, adapted for legibility
/// against the current theme's background — `color_for_scope`'s dark-theme
/// palette reads poorly against `RAYWHITE`, so both need the `dark_mode`
/// flag, not just the chrome that `egui::Visuals` already covers.
pub fn default_text(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_TEXT } else { LIGHT_TEXT }
}

pub fn error_squiggle(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_ERROR_SQUIGGLE
    } else {
        LIGHT_ERROR_SQUIGGLE
    }
}

/// Deliberately muted relative to `default_text` — line numbers are a
/// glance-able reference, not something that should compete with the code
/// itself for attention.
pub fn line_number(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_LINE_NUMBER } else { LIGHT_LINE_NUMBER }
}

pub fn occurrence_highlight(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_OCCURRENCE_HIGHLIGHT
    } else {
        LIGHT_OCCURRENCE_HIGHLIGHT
    }
}

/// Every match of the find bar's query (`widgets::editor::find`): amber, so
/// it never reads as the grey occurrence highlight or a selection.
pub fn find_match(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_FIND_MATCH } else { LIGHT_FIND_MATCH }
}

/// The find match the selection covers: outlined in this, filled at half.
pub fn find_current_match(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_FIND_CURRENT } else { LIGHT_FIND_CURRENT }
}

pub fn bracket_match(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_BRACKET_MATCH } else { LIGHT_BRACKET_MATCH }
}

pub fn structure(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_STRUCTURE } else { LIGHT_STRUCTURE }
}

pub fn diff_added(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_DIFF_ADDED } else { LIGHT_DIFF_ADDED }
}

pub fn diff_removed(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_DIFF_REMOVED
    } else {
        LIGHT_DIFF_REMOVED
    }
}

pub fn diff_modified(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_DIFF_MODIFIED
    } else {
        LIGHT_DIFF_MODIFIED
    }
}

pub fn coverage_covered(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_COVERAGE_COVERED
    } else {
        LIGHT_COVERAGE_COVERED
    }
}

pub fn coverage_missed(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_COVERAGE_MISSED
    } else {
        LIGHT_COVERAGE_MISSED
    }
}

pub fn breakpoint(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_BREAKPOINT } else { LIGHT_BREAKPOINT }
}

pub fn run_marker(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_RUN_MARKER } else { LIGHT_RUN_MARKER }
}

pub fn run_marker_hovered(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_RUN_MARKER_HOVERED
    } else {
        LIGHT_RUN_MARKER_HOVERED
    }
}

pub fn counterpart_marker(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_COUNTERPART_MARKER } else { LIGHT_COUNTERPART_MARKER }
}

pub fn counterpart_marker_hovered(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_COUNTERPART_MARKER_HOVERED
    } else {
        LIGHT_COUNTERPART_MARKER_HOVERED
    }
}

pub fn debug_current_line(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_DEBUG_CURRENT_LINE
    } else {
        LIGHT_DEBUG_CURRENT_LINE
    }
}

pub fn coverage_partial(dark_mode: bool) -> Color32 {
    if dark_mode {
        DARK_COVERAGE_PARTIAL
    } else {
        LIGHT_COVERAGE_PARTIAL
    }
}

pub fn lightbulb(dark_mode: bool) -> Color32 {
    if dark_mode { DARK_LIGHTBULB } else { LIGHT_LIGHTBULB }
}

/// `vt100`'s 16 indexed ANSI colors (0-7 normal, 8-15 bright), tinted per
/// theme rather than the raw xterm RGB values ("map onto the
/// current theme's own color table ... not the raw ANSI 16-color palette
/// verbatim") — a colored shell prompt using stock ANSI red/green/etc. would
/// otherwise clash with `color_for_scope`'s own muted palette right above it.
/// Extended (256-color/truecolor) values are deliberately *not* remapped here
/// (see `terminal_fg`/`terminal_bg`) — those are a program's own explicit hue
/// choice, unlike the base 16, which every real terminal emulator already
/// treats as theme-customizable.
const DARK_ANSI: [Color32; 16] = [
    Color32::from_rgb(40, 44, 52),
    Color32::from_rgb(224, 82, 82),
    Color32::from_rgb(152, 195, 121),
    Color32::from_rgb(229, 192, 123),
    Color32::from_rgb(97, 175, 239),
    Color32::from_rgb(198, 120, 221),
    Color32::from_rgb(86, 182, 194),
    Color32::from_rgb(171, 178, 191),
    Color32::from_rgb(92, 99, 112),
    Color32::from_rgb(255, 110, 110),
    Color32::from_rgb(180, 220, 140),
    Color32::from_rgb(245, 216, 150),
    Color32::from_rgb(130, 200, 255),
    Color32::from_rgb(220, 150, 240),
    Color32::from_rgb(120, 210, 220),
    Color32::from_rgb(255, 255, 255),
];

const LIGHT_ANSI: [Color32; 16] = [
    Color32::from_rgb(56, 58, 66),
    Color32::from_rgb(202, 42, 42),
    Color32::from_rgb(80, 138, 51),
    Color32::from_rgb(152, 104, 1),
    Color32::from_rgb(37, 106, 194),
    Color32::from_rgb(166, 38, 164),
    Color32::from_rgb(24, 141, 148),
    Color32::from_rgb(160, 160, 160),
    Color32::from_rgb(110, 110, 110),
    Color32::from_rgb(230, 80, 80),
    Color32::from_rgb(110, 170, 70),
    Color32::from_rgb(190, 140, 20),
    Color32::from_rgb(60, 130, 220),
    Color32::from_rgb(190, 60, 190),
    Color32::from_rgb(40, 165, 175),
    Color32::from_rgb(30, 30, 30),
];

/// The 6x6x6 color cube xterm-256 defines for indices 16-231 — the
/// standard, fixed RGB levels every terminal emulator agrees on (not a value
/// this app gets to reinterpret per theme, unlike the base 16 above).
const ANSI256_CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// Resolves an indexed `vt100::Color::Idx` (0-255) to a concrete `Color32`:
/// 0-15 through this theme's own `DARK_ANSI`/`LIGHT_ANSI` (bold promotes a
/// normal color, 0-7, to its bright counterpart, 8-15 — the standard
/// "bold-as-bright" fallback terminals use with no separate bold font
/// loaded, and the only weight this app's bundled `JetBrainsMono-Regular.ttf`
/// has), 16-231 through the fixed xterm color cube, 232-255 through its
/// grayscale ramp.
fn indexed_color(idx: u8, bold: bool, dark_mode: bool) -> Color32 {
    if idx < 16 {
        let palette = if dark_mode { &DARK_ANSI } else { &LIGHT_ANSI };
        let idx = if bold && idx < 8 { idx + 8 } else { idx };
        palette[usize::from(idx)]
    } else if idx < 232 {
        let cube = idx - 16;
        let r = ANSI256_CUBE_LEVELS[usize::from(cube / 36)];
        let g = ANSI256_CUBE_LEVELS[usize::from((cube / 6) % 6)];
        let b = ANSI256_CUBE_LEVELS[usize::from(cube % 6)];
        Color32::from_rgb(r, g, b)
    } else {
        let level = 8 + (idx - 232) * 10;
        Color32::from_rgb(level, level, level)
    }
}

/// A terminal cell's foreground color — `vt100::Color::
/// Default` falls back to `default_text` (the same color the editor itself
/// uses for unhighlighted text), `Idx`/`Rgb` resolve via `indexed_color`/
/// passthrough respectively.
pub fn terminal_fg(color: vt100::Color, bold: bool, dark_mode: bool) -> Color32 {
    match color {
        vt100::Color::Default => default_text(dark_mode),
        vt100::Color::Idx(idx) => indexed_color(idx, bold, dark_mode),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

/// The background counterpart of `terminal_fg`. `Color::Default` resolves to
/// `Color32::TRANSPARENT` rather than an opaque fill matching the panel's own
/// background — painting nothing for the common case (most cells never set
/// an explicit background) is equivalent to painting the panel's own fill,
/// without needing this theme-only module to know what that fill is.
pub fn terminal_bg(color: vt100::Color, dark_mode: bool) -> Color32 {
    match color {
        vt100::Color::Default => Color32::TRANSPARENT,
        vt100::Color::Idx(idx) => indexed_color(idx, false, dark_mode),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

pub fn color_for_scope(scope: Scope, dark_mode: bool) -> Color32 {
    if dark_mode {
        match scope {
            Scope::Keyword => Color32::from_rgb(198, 120, 221),
            Scope::String => Color32::from_rgb(152, 195, 121),
            Scope::Comment => Color32::from_rgb(124, 132, 148),
            Scope::Type => Color32::from_rgb(229, 192, 123),
            Scope::Function => Color32::from_rgb(97, 175, 239),
            Scope::Property => Color32::from_rgb(224, 108, 117),
            Scope::Tag => Color32::from_rgb(86, 182, 194),
            Scope::Constant => Color32::from_rgb(209, 154, 102),
            // A dusty rose close to (but distinct from) `Property`'s coral
            // red — a parameter and a field are closely related lexical
            // roles (both "a name you read/write, not code structure"), so
            // a related-but-different hue reads as "kin to Property," not
            // an arbitrary new color competing with it.
            Scope::Parameter => Color32::from_rgb(198, 145, 145),
            // Deliberately muted — operators appear on nearly every line,
            // so a saturated color here would compete with the code itself
            // far more than any other scope's own frequency ever would.
            Scope::Operator => Color32::from_rgb(130, 145, 158),
            // A rare token (one `labeled_statement` per file at most, in
            // practice) can afford a more distinctive color; warm gold
            // keeps it out of every other scope's own hue family.
            Scope::Label => Color32::from_rgb(216, 176, 92),
            // A desaturated green — between `Comment`'s gray and
            // `String`'s fuller green — so a doc comment reads as "still a
            // comment" while standing out as more structured/significant
            // than a plain one.
            Scope::DocComment => Color32::from_rgb(109, 145, 120),
            // Paler than the text, so what is between them stands out.
            Scope::Punctuation => Color32::from_rgb(140, 148, 162),
        }
    } else {
        match scope {
            Scope::Keyword => Color32::from_rgb(166, 38, 164),
            Scope::String => Color32::from_rgb(80, 138, 51),
            Scope::Comment => Color32::from_rgb(140, 140, 140),
            Scope::Type => Color32::from_rgb(152, 104, 1),
            Scope::Function => Color32::from_rgb(37, 106, 194),
            Scope::Property => Color32::from_rgb(228, 86, 73),
            Scope::Tag => Color32::from_rgb(24, 141, 148),
            Scope::Constant => Color32::from_rgb(193, 132, 1),
            Scope::Parameter => Color32::from_rgb(166, 92, 92),
            Scope::Operator => Color32::from_rgb(95, 110, 125),
            Scope::Label => Color32::from_rgb(150, 110, 20),
            Scope::DocComment => Color32::from_rgb(70, 115, 75),
            Scope::Punctuation => Color32::from_rgb(115, 120, 130),
        }
    }
}

#[cfg(test)]
#[path = "apply_test.rs"]
mod apply_test;

#[cfg(test)]
#[path = "terminal_color_test.rs"]
mod terminal_color_test;
