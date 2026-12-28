
use super::*;

/// `apply` must assert the hover-grows scroll bar itself, not just trust
/// whatever `Style` a prior session's persisted `egui::Memory` restored
/// — regresses if a future edit ever drops the `all_styles_mut` call and
/// leaves it to chance again.
#[test]
fn apply_forces_a_floating_hover_grow_scrollbar_in_both_themes() {
    let ctx = egui::Context::default();
    // Simulate a stale persisted style that predates hover-grow — a
    // solid, fixed-width scroll bar in both themes.
    ctx.all_styles_mut(|style| style.spacing.scroll = egui::style::ScrollStyle::solid());

    apply(&ctx, true);
    apply(&ctx, false);

    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let scroll = ctx.style_of(theme).spacing.scroll;
        assert!(scroll.floating, "{theme:?} scroll bar should float/hover-grow");
        assert!(
            scroll.bar_width > scroll.floating_width,
            "{theme:?} hovered width ({}) should exceed the resting width ({})",
            scroll.bar_width,
            scroll.floating_width
        );
    }
}

/// A premultiplied color with a channel above its alpha is blended
/// additively, which on the light theme's near-white background clamps to
/// white and makes the cue vanish. Every translucent light-theme color must
/// be a real tint.
#[test]
fn translucent_colors_tint_rather_than_brighten() {
    for color in [
        occurrence_highlight(false),
        bracket_match(false),
        structure(false),
        debug_current_line(false),
        // Dark, but a whole line of text sits on it: added up, it hid the text.
        debug_current_line(true),
    ] {
        let [r, g, b, a] = color.to_array();
        assert!(r <= a && g <= a && b <= a, "{color:?} is not a valid premultiplied color");
    }
}

/// Of two colors, as WCAG counts it.
fn contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |color: Color32| {
        let [r, g, b, _] = egui::Rgba::from(color).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn the_light_themes_text_can_be_read_where_it_is_written() {
    let visuals = light_visuals();
    let widgets = &visuals.widgets;
    for (text, background) in [
        (LIGHT_TEXT, visuals.panel_fill),
        (visuals.selection.stroke.color, visuals.selection.bg_fill),
        (widgets.inactive.fg_stroke.color, widgets.inactive.bg_fill),
        (widgets.hovered.fg_stroke.color, widgets.hovered.bg_fill),
        (widgets.active.fg_stroke.color, widgets.active.bg_fill),
        (widgets.open.fg_stroke.color, widgets.open.bg_fill),
    ] {
        assert!(contrast(text, background) >= 4.0, "{text:?} on {background:?}: {}", contrast(text, background));
    }
}

#[test]
fn weak_text_can_be_read_too() {
    for visuals in [dark_visuals(), light_visuals()] {
        let (weak, background) = (visuals.weak_text_color(), visuals.panel_fill);
        assert!(contrast(weak, background) >= 4.5, "{weak:?} on {background:?}: {}", contrast(weak, background));
        assert!(contrast(visuals.text_color(), background) > contrast(weak, background));
    }
}

#[test]
fn a_text_field_is_seen_on_the_light_background() {
    let visuals = light_visuals();
    assert_ne!(visuals.text_edit_bg_color(), visuals.window_fill);
}
