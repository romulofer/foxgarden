//! The popup with what the call at the caret takes, the parameter being
//! written set apart. Opened by a typed `(` or `,`, by accepting a completion
//! that leaves the caret between parentheses, or by Ctrl+Shift+Space, it
//! follows the caret (`syntax::call_arguments`) until that leaves the call or
//! Escape is pressed. The signatures come from the language server when it
//! offers `textDocument/signatureHelp` and has any, else from the project's
//! files and libraries (`widget::signatures_of`).

use std::ops::Range;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::text::{LayoutJob, TextWrapping};
use fg_core::{Document, Language};
use fg_extension::TypeMember;
use serde_json::Value;
use syntax::{CallArguments, IncrementalParser};

use super::text_area::TextAreaOutput;
use super::text_offset::byte_to_char;
use crate::lsp_client::ResponseError;
use crate::lsp_state::LspState;

/// How many ways to call a function are shown at once.
const MAX_ROWS: usize = 6;

const MAX_WIDTH: f32 = 640.0;

/// One way to make the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Signature {
    label: String,
    /// Where each parameter is in `label`.
    parameters: Vec<Range<usize>>,
    /// What each is called; empty for a server's, which goes by them itself.
    names: Vec<String>,
    /// Whether the last one takes every argument from there on.
    is_variadic: bool,
}

impl Signature {
    /// `find(Long id)`, as `language` writes it.
    pub(super) fn of_member(language: Language, member: &TypeMember) -> Self {
        let mut label = format!("{}(", member.name);
        let mut parameters = Vec::new();
        for text in syntax::parameter_texts(language, member) {
            if !parameters.is_empty() {
                label.push_str(", ");
            }
            parameters.push(label.len()..label.len() + text.len());
            label.push_str(&text);
        }
        label.push(')');
        let names = member.params.iter().map(|(_, name)| name.clone()).collect();
        Self { label, parameters, names, is_variadic: member.params.last().is_some_and(|(type_, _)| type_.ends_with("...")) }
    }

    /// The parameter that the argument `index`, or the one that names its
    /// parameter `name`, is for.
    fn parameter_of(&self, index: usize, name: Option<&str>) -> Option<usize> {
        if let Some(name) = name.filter(|_| !self.names.is_empty()) {
            return self.names.iter().position(|known| known == name);
        }
        let last = self.parameters.len().checked_sub(1)?;
        if self.is_variadic { Some(index.min(last)) } else { (index <= last).then_some(index) }
    }

    /// Whether a call can have the argument `index`. Before anything is written
    /// it may have none.
    fn takes(&self, index: usize, name: Option<&str>) -> bool {
        (index == 0 && name.is_none()) || self.parameter_of(index, name).is_some()
    }
}

/// A server's answer.
#[derive(Debug, Default, PartialEq, Eq)]
struct Answer {
    signatures: Vec<Signature>,
    /// The signature it says is meant.
    meant: usize,
    /// The parameter it says is being written, for each signature.
    active: Vec<Option<usize>>,
}

/// Where the signatures of a call come from.
enum Source {
    /// Asked for, with the call's argument that was at the caret then.
    Server { pending: Option<Receiver<Result<Value, ResponseError>>>, index: usize, answer: Answer },
    /// To be looked up in the project's files and the libraries.
    Wanted,
    /// Looked up, with the library there was: another one may know more.
    Files { signatures: Vec<Signature>, library: Option<usize> },
}

struct Shown {
    editor: egui::Id,
    /// The buffer's revision and the caret `call` was told from.
    at: (u64, usize),
    call: CallArguments,
    /// The parameter that the argument at the caret names.
    name: Option<String>,
    source: Source,
}

#[derive(Default)]
pub struct ParameterInfoState {
    shown: Option<Shown>,
}

/// The editor of a frame and its caret.
pub(super) struct Caret<'a> {
    pub editor: egui::Id,
    pub language: Language,
    pub parser: Option<&'a IncrementalParser>,
    pub text: &'a str,
    pub byte: usize,
}

impl ParameterInfoState {
    pub fn clear(&mut self) {
        self.shown = None;
    }

    pub(super) fn is_of(&self, editor: egui::Id) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.editor == editor)
    }

    /// Whether `paint` has anything to show in `editor`.
    pub(super) fn is_visible_in(&self, editor: egui::Id) -> bool {
        self.is_of(editor) && self.shown.as_ref().is_some_and(|shown| !shown.signatures().is_empty())
    }

    /// Whether an answer may land without any input.
    pub fn wants_repaint(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| matches!(shown.source, Source::Server { pending: Some(_), .. }))
    }

    /// Finds the call the caret is in, when it or the text changed, and asks
    /// the server about it. `opens` when the popup is to show whether it did
    /// already or not; `stays` tells it to close rather than go on to another
    /// call.
    pub(super) fn follow(&mut self, caret: &Caret, doc: &mut Document, lsp: &mut LspState, opens: bool, stays: bool) {
        if !opens && !self.is_of(caret.editor) {
            return;
        }
        let at = (doc.buffer.revision(), caret.byte);
        if opens || self.shown.as_ref().is_some_and(|shown| shown.at != at) {
            let tree = caret.parser.and_then(|parser| parser.tree());
            let call = tree.and_then(|tree| syntax::call_arguments(tree, caret.text, caret.language, caret.byte));
            let Some(call) = call else {
                self.shown = None;
                return;
            };
            let known = self.shown.take().filter(|shown| shown.editor == caret.editor && shown.call.start == call.start);
            if known.is_none() && stays && !opens {
                return;
            }
            let source = match known.map(|shown| (shown.source, shown.call.index)) {
                Some((Source::Server { answer, .. }, before)) if before != call.index => Source::ask(answer, call, caret, doc, lsp),
                Some((source, _)) if !opens || !source.is_nothing() => source,
                _ => Source::ask(Answer::default(), call, caret, doc, lsp),
            };
            let name = syntax::argument_name(caret.language, &caret.text[call.argument..]).map(str::to_string);
            self.shown = Some(Shown { editor: caret.editor, at, call, name, source });
        }
        if let Some(shown) = &mut self.shown {
            shown.source.poll();
        }
    }

    /// The start of the arguments of the call whose signatures are to be looked
    /// up in the project's files and `library`, told by its address. Again when
    /// the last one knew nothing of it.
    pub(super) fn wanted(&self, library: Option<usize>) -> Option<usize> {
        let shown = self.shown.as_ref()?;
        let is_wanted = match &shown.source {
            Source::Wanted => true,
            Source::Files { signatures, library: asked } => signatures.is_empty() && *asked != library,
            Source::Server { .. } => false,
        };
        is_wanted.then_some(shown.call.start)
    }

    /// The answer to `wanted`.
    pub(super) fn set_found(&mut self, signatures: Vec<Signature>, library: Option<usize>) {
        if let Some(shown) = &mut self.shown {
            shown.source = Source::Files { signatures, library };
        }
    }

    /// Shows the signatures over the caret's row, or below it, where they are
    /// clear of the completion popup at `completion`.
    pub(super) fn paint(&self, ui: &egui::Ui, out: &TextAreaOutput, doc: &Document, caret: &Caret, pane: egui::Rect, completion: Option<egui::Rect>) {
        let Some(shown) = self.shown.as_ref().filter(|_| self.is_visible_in(caret.editor)) else { return };
        let Some(row) = out.char_rect(&doc.buffer, byte_to_char(caret.text, caret.byte)) else { return };
        let start = out.char_rect(&doc.buffer, byte_to_char(caret.text, shown.call.start.min(caret.text.len())));

        let rows = shown.rows();
        let width = MAX_WIDTH.min(pane.width() - 24.0).max(80.0);
        let mut texts: Vec<_> = rows.iter().take(MAX_ROWS).map(|row| row_text(row, ui, width)).collect();
        if rows.len() > MAX_ROWS {
            let more = fg_i18n::msg::more_signatures(rows.len() - MAX_ROWS);
            texts.push(LayoutJob::simple(more, egui::FontId::default(), ui.visuals().weak_text_color(), width));
        }
        let galleys: Vec<_> = texts.into_iter().map(|text| ui.fonts_mut(|fonts| fonts.layout_job(text))).collect();

        let frame = egui::Frame::popup(ui.style());
        let spacing = 2.0;
        let content = galleys.iter().fold(egui::Vec2::new(0.0, -spacing), |size, galley| {
            egui::vec2(size.x.max(galley.size().x), size.y + galley.size().y + spacing)
        });
        let size = content + frame.total_margin().sum();
        let Some(position) = position(row, start.map_or(row.left(), |start| start.left()), size, pane, completion) else { return };
        egui::Area::new(popup_id(caret.editor))
            .fixed_pos(position)
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                frame.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = spacing;
                    for galley in galleys {
                        ui.add(egui::Label::new(galley).selectable(false));
                    }
                });
            });
    }
}

pub(crate) fn popup_id(editor: egui::Id) -> egui::Id {
    egui::Id::new(("parameter_info", editor))
}

impl Source {
    /// Asks the server, showing `until_then`.
    fn ask(until_then: Answer, call: CallArguments, caret: &Caret, doc: &mut Document, lsp: &mut LspState) -> Self {
        match lsp.request_signature_help(doc, caret.byte) {
            Some(pending) => Self::Server { pending: Some(pending), index: call.index, answer: until_then },
            None => Self::Wanted,
        }
    }

    fn is_nothing(&self) -> bool {
        match self {
            Self::Server { pending, answer, .. } => pending.is_none() && answer.signatures.is_empty(),
            Self::Wanted => false,
            Self::Files { signatures, .. } => signatures.is_empty(),
        }
    }

    fn poll(&mut self) {
        let Self::Server { pending, answer, .. } = self else { return };
        let Some(reply) = pending.as_ref().map(Receiver::try_recv) else { return };
        let found = match reply {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(reply)) => answer_from(&reply),
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => None,
        };
        *pending = None;
        match found {
            Some(found) => *answer = found,
            // Told of the call before, it only did not follow.
            None if !answer.signatures.is_empty() => {}
            None => *self = Self::Wanted,
        }
    }
}

/// A signature and which of its parameters is being written.
type Row<'a> = (&'a Signature, Option<usize>);

impl Shown {
    fn signatures(&self) -> &[Signature] {
        match &self.source {
            Source::Server { answer, .. } => &answer.signatures,
            Source::Files { signatures, .. } => signatures,
            Source::Wanted => &[],
        }
    }

    /// Those that can have the argument at the caret first.
    fn rows(&self) -> Vec<Row<'_>> {
        let (index, name) = (self.call.index, self.name.as_deref());
        let (meant, active): (Option<usize>, &[Option<usize>]) = match &self.source {
            Source::Server { index: asked, answer, .. } if *asked == index => (Some(answer.meant), &answer.active),
            _ => (None, &[]),
        };
        let mut rows: Vec<(usize, Row)> = self
            .signatures()
            .iter()
            .enumerate()
            .map(|(at, signature)| (at, (signature, active.get(at).copied().flatten().or_else(|| signature.parameter_of(index, name)))))
            .collect();
        rows.sort_by_key(|(at, (signature, _))| (Some(*at) != meant, !signature.takes(index, name)));
        rows.into_iter().map(|(_, row)| row).collect()
    }
}

fn row_text((signature, active): &Row, ui: &egui::Ui, width: f32) -> LayoutJob {
    let visuals = ui.visuals();
    let plain = egui::TextFormat::simple(egui::FontId::default(), visuals.text_color());
    let strong = egui::TextFormat {
        color: visuals.strong_text_color(),
        underline: egui::Stroke::new(1.0, visuals.strong_text_color()),
        ..plain.clone()
    };
    let active = active.and_then(|active| signature.parameters.get(active)).cloned().unwrap_or(0..0);
    let mut text = LayoutJob { wrap: TextWrapping::wrap_at_width(width), ..Default::default() };
    for (range, format) in [(0..active.start, plain.clone()), (active.clone(), strong), (active.end..signature.label.len(), plain)] {
        if !range.is_empty() {
            text.append(&signature.label[range], 0.0, format);
        }
    }
    text
}

/// Where a popup of `size` goes: over `row`, else under it, inside `pane` and
/// clear of `avoided`. Nowhere when only over that.
fn position(row: egui::Rect, x: f32, size: egui::Vec2, pane: egui::Rect, avoided: Option<egui::Rect>) -> Option<egui::Pos2> {
    let x = x.min(pane.right() - size.x).max(pane.left());
    let is_clear = |y: f32| avoided.is_none_or(|avoided| !avoided.intersects(egui::Rect::from_min_size(egui::pos2(x, y), size)));
    let gap = 2.0;
    let (over, under) = (row.top() - gap - size.y, row.bottom() + gap);
    let fits_over = over >= pane.top();
    let fits_under = under + size.y <= pane.bottom();
    [(over, fits_over), (under, fits_under), (over.max(pane.top()), !fits_over && !fits_under)]
        .into_iter()
        .find(|(y, fits)| *fits && is_clear(*y))
        .map(|(y, _)| egui::pos2(x, y))
}

/// Read by hand: servers send numbers that `lsp_types` refuses, such as an
/// `activeParameter` of -1.
fn answer_from(reply: &Value) -> Option<Answer> {
    let number = |value: Option<&Value>| value.and_then(Value::as_u64).and_then(|number| usize::try_from(number).ok());
    let of_all = number(reply.get("activeParameter"));
    let mut answer = Answer { meant: number(reply.get("activeSignature")).unwrap_or(0), ..Answer::default() };
    for told in reply.get("signatures")?.as_array()? {
        let Some(label) = told.get("label").and_then(Value::as_str) else { continue };
        let mut signature = Signature { label: label.to_string(), parameters: Vec::new(), names: Vec::new(), is_variadic: false };
        // Of a parameter given by its text, the one after the last.
        let mut end = label.find('(').map_or(0, |open| open + 1);
        for parameter in told.get("parameters").and_then(Value::as_array).into_iter().flatten() {
            let range = match parameter.get("label") {
                Some(Value::String(text)) => label[end..].find(text.as_str()).map(|at| end + at..end + at + text.len()),
                Some(Value::Array(offsets)) => {
                    let byte = |at: usize| number(offsets.get(at)).and_then(|offset| utf16_to_byte(label, offset));
                    byte(0).zip(byte(1)).filter(|(start, end)| start <= end).map(|(start, end)| start..end)
                }
                _ => None,
            };
            let range = range.unwrap_or(end..end);
            end = range.end;
            signature.parameters.push(range);
        }
        signature.is_variadic = signature.parameters.last().is_some_and(|last| label[last.clone()].contains("..."));
        answer.active.push(number(told.get("activeParameter")).or(of_all).filter(|active| *active < signature.parameters.len()));
        answer.signatures.push(signature);
    }
    Some(answer).filter(|answer| !answer.signatures.is_empty())
}

fn utf16_to_byte(text: &str, offset: usize) -> Option<usize> {
    let mut units = 0;
    let ends = text.char_indices().map(|(byte, c)| (byte, c.len_utf16())).chain([(text.len(), 0)]);
    for (byte, length) in ends {
        if units >= offset {
            return Some(byte);
        }
        units += length;
    }
    None
}

#[cfg(test)]
#[path = "parameter_info_test.rs"]
mod parameter_info_test;
