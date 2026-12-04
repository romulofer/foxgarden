use super::{FONT_SIZE_RANGE, WheelFontZoom};

/// One wheel notch's zoom, split over `frames` frames the way egui's wheel
/// smoothing delivers it.
fn notch_over(frames: u32) -> impl Iterator<Item = f32> {
    let per_frame = (WheelFontZoom::STEP / frames as f32).exp();
    std::iter::repeat_n(per_frame, frames as usize)
}

#[test]
fn one_wheel_notch_is_one_point_however_many_frames_it_takes() {
    let mut zoom = WheelFontZoom::default();
    let mut size = 14.0;
    for delta in notch_over(7) {
        size = zoom.apply(delta, size);
    }
    assert_eq!(size, 15.0);
}

#[test]
fn wheeling_down_shrinks_the_font() {
    let mut zoom = WheelFontZoom::default();
    let size = zoom.apply((-2.0 * WheelFontZoom::STEP).exp(), 14.0);
    assert_eq!(size, 12.0);
}

#[test]
fn a_frame_without_zoom_leaves_the_size_alone() {
    let mut zoom = WheelFontZoom::default();
    assert_eq!(zoom.apply(1.0, 13.75), 13.75);
}

#[test]
fn the_size_stays_within_its_range() {
    let mut zoom = WheelFontZoom::default();
    let big = (40.0 * WheelFontZoom::STEP).exp();
    assert_eq!(zoom.apply(big, 30.0), *FONT_SIZE_RANGE.end());
    assert_eq!(zoom.apply(1.0 / big, 9.0), *FONT_SIZE_RANGE.start());
}
