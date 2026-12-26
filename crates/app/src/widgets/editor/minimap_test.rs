use super::*;

/// A strip of 400 points: 200 lines fit.
fn layout(lines: usize, shown: Range<usize>) -> Layout {
    Layout::new(400.0, lines, &shown)
}

#[test]
fn a_file_that_fits_stays_where_it_is() {
    let layout = layout(150, 30..70);

    assert_eq!(layout.top, 0.0);
    assert_eq!(layout.pieces(), 0..1);
    let strip = Rect::from_min_size(Pos2::new(0.0, 10.0), Vec2::new(WIDTH, 400.0));
    assert_eq!(layout.marked(strip), Rect::from_min_size(Pos2::new(0.0, 70.0), Vec2::new(WIDTH, 80.0)));
}

#[test]
fn a_longer_one_slides_past_until_its_end_is_at_the_bottom() {
    assert_eq!(layout(10_000, 0..40).top, 0.0);
    assert_eq!(layout(10_000, 9_960..10_000).top, 9_800.0);

    let middle = layout(10_000, 4_980..5_020);
    assert_eq!(middle.top, 4_900.0);
    assert_eq!(middle.pieces(), 19..20);
}

#[test]
fn a_press_centers_what_is_under_it_and_stays_in_the_file() {
    assert_eq!(layout(10_000, 0..40).first_with_centered(200.0), 80.0);
    assert_eq!(layout(10_000, 0..40).first_with_centered(3.0), 0.0);
    assert_eq!(layout(10_000, 9_960..10_000).first_with_centered(399.0), 9_960.0);
}

#[test]
fn a_drag_down_the_whole_strip_goes_through_the_whole_file() {
    // The mark is 80 points long, which leaves it 320 to go.
    assert_eq!(layout(10_000, 0..40).first_after_drag(0.0, 320.0), 9_960.0);
    assert_eq!(layout(10_000, 0..40).first_after_drag(0.0, 160.0), 4_980.0);
    // Where all of it fits, the mark is always under the pointer.
    assert_eq!(layout(150, 0..40).first_after_drag(0.0, 20.0), 10.0);
}

#[test]
fn a_file_all_on_screen_has_nowhere_to_go() {
    let layout = layout(20, 0..20);
    assert_eq!(layout.first_with_centered(400.0), 0.0);
    assert_eq!(layout.first_after_drag(0.0, 50.0), 0.0);
}

#[test]
fn a_character_is_a_pixel_in_its_color() {
    let red = Color32::from_rgb(200, 0, 0);
    let image = image_of("ab c\n\tdé", 10, [(13..14, red)].into_iter(), Color32::WHITE);

    let pixel = |line: usize, column: usize| image.pixels[line * PIXELS_PER_LINE * COLUMNS + column];
    assert_eq!(pixel(0, 0), Color32::WHITE.gamma_multiply(0.8));
    assert_eq!(pixel(0, 2), Color32::TRANSPARENT, "a space");
    assert_eq!(pixel(0, 3), red.gamma_multiply(0.8), "its span is in bytes of the file");
    assert_eq!(pixel(1, 3), Color32::TRANSPARENT, "a tab");
    assert_ne!(pixel(1, 4), Color32::TRANSPARENT);
    assert_ne!(pixel(1, 5), Color32::TRANSPARENT, "a letter of two bytes is one pixel");
    assert_eq!(pixel(1, 6), Color32::TRANSPARENT);
}

#[test]
fn a_line_longer_than_the_strip_is_cut() {
    let image = image_of(&"x".repeat(5_000), 0, std::iter::empty(), Color32::WHITE);

    let painted = image.pixels.iter().filter(|pixel| **pixel != Color32::TRANSPARENT).count();
    assert_eq!(painted, COLUMNS * PIXELS_PER_LINE);
}
