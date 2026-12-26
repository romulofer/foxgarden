//! The minimap at the right of an editor (View > Minimap, off by default): the
//! file in small, a pixel for a character and two for a line, with what is on
//! screen marked. A press goes there, a drag scrolls.
//!
//! A long file does not fit, so it slides past with the text. It is made in
//! pieces of `PIECE_LINES`, only those in sight, each a texture. What an edit
//! made old is made anew on a thread, from the same spans the editor
//! highlights by; until it is there, the piece before it stays. A frame only
//! paints rectangles, whatever the file's length.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use fg_core::Document;
use syntax::IncrementalParser;

use super::widget::editor_id;
use crate::style::theme;

/// How many characters of a line are shown, a point for each.
const COLUMNS: usize = 100;
pub const WIDTH: f32 = COLUMNS as f32;
/// An editor narrower than this many minimaps has none.
const FEWEST_WIDTHS: f32 = 4.0;
const LINE_HEIGHT: f32 = 2.0;
const PIXELS_PER_LINE: usize = 2;
/// Few enough that an edit makes little anew, enough that a window needs only
/// a few of them.
const PIECE_LINES: usize = 256;
const TAB_WIDTH: usize = 4;

/// What of a pane's minimap is kept from frame to frame.
#[derive(Default)]
struct Minimap {
    path: PathBuf,
    pieces: HashMap<usize, Piece>,
    being_made: Option<Receiver<Made>>,
    /// The line at the top when the drag began, and where the pointer was.
    drag: Option<(f32, f32)>,
}

struct Piece {
    made_from: MadeFrom,
    image: Arc<ColorImage>,
    texture: TextureHandle,
}

/// What a piece looks like follows from these and its number.
#[derive(Clone, PartialEq)]
struct MadeFrom {
    path: PathBuf,
    revision: u64,
    dark_mode: bool,
}

struct Made {
    from: MadeFrom,
    /// The pieces by their number; the images of those that look as before are
    /// the same ones.
    images: Vec<(usize, Arc<ColorImage>)>,
}

/// The lines on screen, which the editor tells the minimap.
#[derive(Clone)]
struct Shown(Range<usize>);

/// The line that the minimap asks the editor to scroll to the top.
#[derive(Clone, Copy, Default)]
struct Target(usize);

/// Scrolls to the line the minimap asked for, before the text is laid out in
/// `ui`: `row` tells how many rows there are above a line.
pub(super) fn follow(ui: &mut egui::Ui, editor: egui::Id, row_height: f32, row: impl FnOnce(usize) -> usize) {
    if let Some(line) = take_target(ui.ctx(), editor) {
        let top = ui.cursor().top() + row(line) as f32 * row_height;
        let rect = Rect::from_min_size(Pos2::new(ui.clip_rect().left(), top), Vec2::new(1.0, row_height));
        ui.scroll_to_rect_animation(rect, Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
}

/// Where the minimap goes in what is left of `ui`, which gets that much
/// narrower. `None` where there is not enough room for one.
pub fn take_strip(ui: &mut egui::Ui) -> Option<Rect> {
    let available = ui.available_rect_before_wrap();
    if available.width() < WIDTH * FEWEST_WIDTHS {
        return None;
    }
    ui.set_max_width(available.width() - WIDTH);
    Some(Rect::from_min_max(Pos2::new(available.right() - WIDTH, available.top()), available.max))
}

pub(super) fn report_shown(ctx: &egui::Context, editor: egui::Id, lines: Range<usize>) {
    ctx.data_mut(|data| data.insert_temp(editor, Shown(lines)));
}

fn take_target(ctx: &egui::Context, editor: egui::Id) -> Option<usize> {
    ctx.data_mut(|data| data.remove_temp::<Target>(editor)).map(|Target(line)| line)
}

/// The lines on screen in the first pane's editor of `path`, once it had a
/// minimap.
#[cfg(test)]
pub fn shown_lines(ctx: &egui::Context, path: &std::path::Path) -> Option<Range<usize>> {
    ctx.data(|data| data.get_temp::<Shown>(editor_id(path, 0))).map(|Shown(lines)| lines)
}

/// The file the one at `place` is of.
#[cfg(test)]
pub fn file_at(ctx: &egui::Context, place: usize) -> Option<PathBuf> {
    let id = egui::Id::new(("minimap", place));
    let state = ctx.data(|data| data.get_temp::<Arc<Mutex<Minimap>>>(id))?;
    let path = state.lock().ok()?.path.clone();
    Some(path)
}

/// Shows it in `strip`, once the editor of `doc` in `pane` was. `place` is a
/// number of its own for each one on screen: what is painted is kept by it, so
/// two of the same pane number would paint over each other's.
pub fn show(
    ui: &mut egui::Ui,
    strip: Rect,
    doc: &Document,
    parser: Option<&IncrementalParser>,
    pane: usize,
    place: usize,
) {
    let editor = editor_id(&doc.path, pane);
    let Some(Shown(shown)) = ui.ctx().data(|data| data.get_temp::<Shown>(editor)) else { return };
    let id = egui::Id::new(("minimap", place));
    let minimap: Arc<Mutex<Minimap>> = ui.ctx().data_mut(|data| data.get_temp_mut_or_default::<Arc<Mutex<Minimap>>>(id).clone());
    let Ok(mut minimap) = minimap.lock() else { return };
    if minimap.path != doc.path {
        *minimap = Minimap { path: doc.path.clone(), ..Minimap::default() };
    }

    let layout = Layout::new(strip.height(), doc.buffer.len_lines(), &shown);
    minimap.take_made(ui.ctx());
    let from = MadeFrom { path: doc.path.clone(), revision: doc.buffer.revision(), dark_mode: ui.visuals().dark_mode };
    let pieces = layout.pieces();
    minimap.make(ui.ctx(), &pieces, from, doc, parser);

    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 0.0, ui.visuals().extreme_bg_color);
    for number in pieces {
        let Some(piece) = minimap.pieces.get(&number) else { continue };
        let top = strip.top() + (((number * PIECE_LINES) as f32 - layout.top) * LINE_HEIGHT).round();
        let size = Vec2::new(WIDTH, PIECE_LINES as f32 * LINE_HEIGHT);
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(piece.texture.id(), Rect::from_min_size(Pos2::new(strip.left(), top), size), whole, Color32::WHITE);
    }

    let response = ui.interact(strip, id, egui::Sense::click_and_drag());
    let marked = layout.marked(strip);
    let is_held = minimap.drag.is_some();
    let strength = if is_held || response.hovered() { 0.25 } else { 0.15 };
    painter.rect_filled(marked, 0.0, ui.visuals().text_color().gamma_multiply(strength));

    let pointer = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on());
    let target = match (pointer, minimap.drag) {
        (Some(pointer), Some((first, from))) => Some(layout.first_after_drag(first, pointer.y - from)),
        (Some(pointer), None) => {
            let first = if marked.contains(pointer) { layout.first } else { layout.first_with_centered(pointer.y - strip.top()) };
            minimap.drag = Some((first, pointer.y));
            Some(first)
        }
        (None, _) => {
            minimap.drag = None;
            let wheel = if response.hovered() { ui.input(|input| input.smooth_scroll_delta().y) } else { 0.0 };
            (wheel != 0.0).then(|| layout.kept_inside(layout.first - wheel / WHEEL_PER_LINE))
        }
    };
    if let Some(line) = target.map(|line| line.round() as usize).filter(|line| *line != shown.start) {
        ui.ctx().data_mut(|data| data.insert_temp(editor, Target(line)));
        ui.ctx().request_repaint();
    }
}

/// How far the wheel turns for a line, about a line of the editor's.
const WHEEL_PER_LINE: f32 = 16.0;

/// Which lines the minimap has, in lines and parts of them.
struct Layout {
    /// How many lines the file has, how many fit in the minimap and how many
    /// are on screen.
    lines: f32,
    fitting: f32,
    on_screen: f32,
    /// The first one on screen and the first one of the minimap.
    first: f32,
    top: f32,
}

impl Layout {
    fn new(height: f32, lines: usize, shown: &Range<usize>) -> Self {
        let lines = lines.max(1) as f32;
        let fitting = height / LINE_HEIGHT;
        let on_screen = (shown.len().max(1) as f32).min(lines);
        let first = shown.start as f32;
        let scrolled = if lines > on_screen { (first / (lines - on_screen)).min(1.0) } else { 0.0 };
        Self { lines, fitting, on_screen, first, top: (lines - fitting).max(0.0) * scrolled }
    }

    fn pieces(&self) -> Range<usize> {
        let end = (self.top + self.fitting).min(self.lines);
        self.top as usize / PIECE_LINES..(end.ceil() as usize).div_ceil(PIECE_LINES)
    }

    fn marked(&self, strip: Rect) -> Rect {
        let top = strip.top() + (self.first - self.top) * LINE_HEIGHT;
        Rect::from_min_size(Pos2::new(strip.left(), top), Vec2::new(strip.width(), self.on_screen * LINE_HEIGHT))
    }

    fn first_with_centered(&self, y: f32) -> f32 {
        self.kept_inside(self.top + y / LINE_HEIGHT - self.on_screen / 2.0)
    }

    /// The first line on screen after a drag of `distance`: the mark stays
    /// under the pointer, while the file slides the other way.
    fn first_after_drag(&self, first: f32, distance: f32) -> f32 {
        let way_of_mark = (self.fitting.min(self.lines) - self.on_screen).max(1.0) * LINE_HEIGHT;
        self.kept_inside(first + distance * (self.lines - self.on_screen) / way_of_mark)
    }

    fn kept_inside(&self, first: f32) -> f32 {
        first.clamp(0.0, (self.lines - self.on_screen).max(0.0))
    }
}

impl Minimap {
    /// The pieces that were made meanwhile become textures.
    fn take_made(&mut self, ctx: &egui::Context) {
        let made = match self.being_made.as_ref().map(Receiver::try_recv) {
            Some(Ok(made)) => made,
            // Its thread ended without an answer; the next frame starts another.
            Some(Err(TryRecvError::Disconnected)) => {
                self.being_made = None;
                return;
            }
            Some(Err(TryRecvError::Empty)) | None => return,
        };
        self.being_made = None;
        for (number, image) in made.images {
            match self.pieces.get_mut(&number) {
                Some(piece) => {
                    piece.made_from = made.from.clone();
                    if !Arc::ptr_eq(&piece.image, &image) {
                        piece.texture.set(image.clone(), TextureOptions::NEAREST);
                        piece.image = image;
                    }
                }
                None => {
                    let texture = ctx.load_texture("minimap", image.clone(), TextureOptions::NEAREST);
                    self.pieces.insert(number, Piece { made_from: made.from.clone(), image, texture });
                }
            }
        }
    }

    /// Has those of `pieces` made that are not there as `from` has them, one
    /// batch at a time, and lets go of those out of sight.
    fn make(&mut self, ctx: &egui::Context, pieces: &Range<usize>, from: MadeFrom, doc: &Document, parser: Option<&IncrementalParser>) {
        if self.being_made.is_some() {
            return;
        }
        self.pieces.retain(|number, _| (pieces.start.saturating_sub(1)..=pieces.end).contains(number));
        let is_old = |number: &usize| self.pieces.get(number).is_none_or(|piece| piece.made_from != from);
        let wanted: Vec<(usize, Option<Arc<ColorImage>>)> =
            pieces.clone().filter(is_old).map(|number| (number, self.pieces.get(&number).map(|piece| piece.image.clone()))).collect();
        if wanted.is_empty() {
            return;
        }
        let rope = doc.buffer.rope().clone();
        let parsed = parser.and_then(|parser| parser.tree().map(|tree| (tree.clone(), parser.language())));
        let (sender, receiver) = channel();
        self.being_made = Some(receiver);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let text = rope.to_string();
            let images = wanted
                .into_iter()
                .map(|(number, before)| {
                    let lines = number * PIECE_LINES..((number + 1) * PIECE_LINES).min(rope.len_lines());
                    let bytes = rope.line_to_byte(lines.start.min(rope.len_lines()))..rope.line_to_byte(lines.end);
                    let spans = parsed
                        .as_ref()
                        .map(|(tree, language)| syntax::painted_spans(syntax::highlight_spans_in(tree, &text, *language, bytes.clone(), false)))
                        .unwrap_or_default();
                    let spans = spans.into_iter().map(|(range, scope)| (range, theme::color_for_scope(scope, from.dark_mode)));
                    let image = image_of(&text[bytes.clone()], bytes.start, spans, theme::default_text(from.dark_mode));
                    (number, before.filter(|before| **before == image).unwrap_or_else(|| Arc::new(image)))
                })
                .collect();
            if sender.send(Made { from, images }).is_ok() {
                ctx.request_repaint();
            }
        });
    }
}

/// `text`, which begins at byte `start` of its file, a pixel for a character
/// and two rows for a line, the second one paler.
fn image_of(text: &str, start: usize, spans: impl Iterator<Item = (Range<usize>, Color32)>, plain: Color32) -> ColorImage {
    let mut colors = vec![plain; text.len()];
    for (range, color) in spans {
        let inside = range.start.saturating_sub(start).min(text.len())..range.end.saturating_sub(start).min(text.len());
        if !inside.is_empty() {
            colors[inside].fill(color);
        }
    }
    let mut image = ColorImage::filled([COLUMNS, PIECE_LINES * PIXELS_PER_LINE], Color32::TRANSPARENT);
    let (mut line, mut column) = (0, 0);
    for (byte, letter) in text.char_indices() {
        match letter {
            '\n' => (line, column) = (line + 1, 0),
            '\t' => column += TAB_WIDTH,
            _ => {
                if !letter.is_whitespace() && column < COLUMNS && line < PIECE_LINES {
                    let at = line * PIXELS_PER_LINE * COLUMNS + column;
                    image.pixels[at] = colors[byte].gamma_multiply(0.8);
                    image.pixels[at + COLUMNS] = colors[byte].gamma_multiply(0.4);
                }
                column += 1;
            }
        }
    }
    image
}

#[cfg(test)]
#[path = "minimap_test.rs"]
mod minimap_test;
