const JETBRAINS_MONO_KEY: &str = "JetBrainsMono";
const NERD_FONT_SYMBOLS_KEY: &str = "NerdFontSymbols";

/// Registers the bundled JetBrains Mono under its own font family, alongside
/// egui's built-in families (left untouched, reachable as `EditorFont::Default`).
/// Also registers the bundled Nerd Font "Symbols Only" font (the official
/// `ryanoasis/nerd-fonts` release meant exactly for this — a fallback
/// alongside any regular text font, not a full patched font family) as a
/// fallback on both `EditorFont` chains (see `add_icon_font` for where): the embedded terminal
/// (`terminal_widget::show`) renders with whatever `EditorFont` the editor
/// itself uses, and a real shell prompt (Powerlevel10k, Starship, Oh My
/// Zsh's git plugin, ...) routinely emits Powerline/Nerd Font glyphs
/// (U+E0A0–E0D4, U+E700–E7C5, U+F000–F2E0) that neither JetBrains Mono nor
/// egui's own bundled Hack/Ubuntu-Light/NotoEmoji contain — without a font
/// somewhere in the chain covering them, egui/epaint substitutes a literal
/// `?` per missing glyph (confirmed: this is exactly what a user reported
/// seeing in their own git-aware zsh prompt inside the terminal panel).
/// `SymbolsNerdFontMono-Regular.ttf` specifically (not the proportional
/// `SymbolsNerdFont-Regular.ttf` variant) — its glyphs are fixed-width,
/// matching a monospace grid the way the terminal's own cell layout needs,
/// where a variable-width icon glyph would misalign the grid.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

/// egui's bundled `emoji-icon-font`, which draws its own icons over the whole
/// Private Use Area (U+E600-F8FF).
const EGUI_ICON_FONT_KEY: &str = "emoji-icon-font";

/// The font definitions `install` sets: egui's defaults plus JetBrains Mono
/// and the Nerd Font symbols.
fn definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        JETBRAINS_MONO_KEY.to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        NERD_FONT_SYMBOLS_KEY.to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/SymbolsNerdFontMono-Regular.ttf"
        ))),
    );
    fonts.families.insert(
        egui::FontFamily::Name(JETBRAINS_MONO_KEY.into()),
        vec![
            JETBRAINS_MONO_KEY.to_owned(),
            "Hack".to_owned(),
            NERD_FONT_SYMBOLS_KEY.to_owned(),
        ],
    );
    add_icon_font(fonts.families.entry(egui::FontFamily::Monospace).or_default());
    // Proportional too, because the *UI* draws icons from this same font
    // (`style::icons`) — the project tree, tab bar, side-panel toolbar and
    // status bar all render in the proportional family, and without this
    // every one of those icons would be a missing glyph.
    add_icon_font(fonts.families.entry(egui::FontFamily::Proportional).or_default());
    fonts
}

/// Adds the Nerd Font symbols to a fallback chain, ahead of egui's
/// `emoji-icon-font`: that font also maps the Private Use Area, so behind it
/// the file icons at U+E600-E6FF (TypeScript, Kotlin, XML, Lua) were drawn as
/// egui's unrelated icons (a Reddit logo for `.ts`). egui's own widgets use
/// no Private Use Area glyph, so nothing of theirs moves.
fn add_icon_font(chain: &mut Vec<String>) {
    let at = chain.iter().position(|key| key == EGUI_ICON_FONT_KEY).unwrap_or(chain.len());
    chain.insert(at, NERD_FONT_SYMBOLS_KEY.to_owned());
}

/// The editor's code-font choice, selectable via Settings > Font.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EditorFont {
    #[default]
    JetBrainsMono,
    Default,
}

impl EditorFont {
    pub const ALL: [EditorFont; 2] = [EditorFont::JetBrainsMono, EditorFont::Default];

    pub fn family(self) -> egui::FontFamily {
        match self {
            EditorFont::JetBrainsMono => egui::FontFamily::Name(JETBRAINS_MONO_KEY.into()),
            EditorFont::Default => egui::FontFamily::Monospace,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EditorFont::JetBrainsMono => "JetBrains Mono",
            EditorFont::Default => "Default",
        }
    }

    /// A stable identifier for persisted storage — deliberately distinct
    /// from `label()`, which is the user-facing display text and free to
    /// change (e.g. a typo fix) without silently breaking every saved
    /// session that picked that font.
    pub fn storage_key(self) -> &'static str {
        match self {
            EditorFont::JetBrainsMono => "JetBrainsMono",
            EditorFont::Default => "Default",
        }
    }

    pub fn from_storage_key(key: &str) -> Option<EditorFont> {
        match key {
            "JetBrainsMono" => Some(EditorFont::JetBrainsMono),
            "Default" => Some(EditorFont::Default),
            _ => None,
        }
    }
}

/// The code font's point size, and the bottom dock's, before any Settings >
/// Font… adjustment.
pub const DEFAULT_FONT_SIZE: f32 = 14.0;

/// Clamp range for the code font size, from Settings > Font… or Ctrl+mouse
/// wheel: small enough to stay legible, large enough to stay useful on a
/// hi-DPI display.
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 8.0..=32.0;

/// Ctrl+mouse wheel (or a touchpad pinch) changes the code font size a point
/// at a time. egui turns Ctrl+wheel into `InputState::zoom_delta`, a factor
/// per frame that its wheel smoothing spreads over several frames, and
/// scrolls nothing while Ctrl is held. This adds up the factors' logarithms
/// so one wheel notch is one point, however many frames it arrives over.
#[derive(Debug, Default)]
pub struct WheelFontZoom {
    /// Logarithm of the zoom not yet turned into whole points.
    pending: f32,
}

impl WheelFontZoom {
    /// The logarithm of one wheel notch's zoom: 40 points of scroll per line
    /// at egui's zoom speed of 1/200 per point.
    const STEP: f32 = 0.2;
    /// Slack for the float error of summing a notch over several frames.
    const SLACK: f32 = 1e-3;

    /// The font size after this frame's `zoom_delta` (1.0 when there was no
    /// zoom), within [`FONT_SIZE_RANGE`]. A size changed by whole points is
    /// rounded first, so a 13.75 from the dialog steps to 15, not 14.75.
    pub fn apply(&mut self, zoom_delta: f32, font_size: f32) -> f32 {
        if zoom_delta == 1.0 || zoom_delta <= 0.0 {
            return font_size;
        }
        self.pending += zoom_delta.ln();
        let notches = self.pending / Self::STEP;
        let steps = (notches.abs() + Self::SLACK).trunc().copysign(notches);
        if steps == 0.0 {
            return font_size;
        }
        self.pending -= steps * Self::STEP;
        let range = FONT_SIZE_RANGE;
        (font_size.round() + steps).clamp(*range.start(), *range.end())
    }
}

#[cfg(test)]
#[path = "fonts_test.rs"]
mod fonts_test;
