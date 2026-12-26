//! A component among those around it: to its left the ones it goes to, to its
//! right the ones it is given, two steps each way.

use egui::{Color32, Pos2, Rect, Stroke, Vec2};
use fg_extension::ComponentMap;
use fg_i18n::{msg, t};

const NODE: Vec2 = Vec2::new(170.0, 24.0);
const GAP: Vec2 = Vec2::new(60.0, 10.0);
const STEPS: i32 = 2;
/// More of them say nothing in a column; the list has them all.
const MOST_IN_COLUMN: usize = 40;

enum What {
    Component(usize),
    /// A type that no component of the project is.
    Elsewhere(String),
    /// How many a column leaves out.
    More(usize),
}

struct Node {
    what: What,
    column: i32,
    row: usize,
}

/// What is shown around one component, and where. Made once for each picked.
pub(super) struct Neighborhood {
    center: usize,
    nodes: Vec<Node>,
    /// From one that needs to one that is given, and whether the sources leave
    /// open that it is that one.
    edges: Vec<(usize, usize, bool)>,
}

impl Neighborhood {
    pub fn new(map: &ComponentMap, center: usize) -> Self {
        let mut nodes = vec![Node { what: What::Component(center), column: 0, row: 0 }];
        let mut placed = std::collections::HashMap::from([(center, 0)]);
        for direction in [1, -1] {
            let mut last = vec![center];
            for step in 1..=STEPS {
                let mut next: Vec<usize> = Vec::new();
                for index in &last {
                    let around = if direction > 0 { map.given[*index].concat() } else { map.users_of(*index) };
                    for around in around {
                        if !placed.contains_key(&around) && !next.contains(&around) {
                            next.push(around);
                        }
                    }
                }
                let mut whats: Vec<What> = next.iter().take(MOST_IN_COLUMN).map(|index| What::Component(*index)).collect();
                whats.extend((next.len() > MOST_IN_COLUMN).then(|| What::More(next.len() - MOST_IN_COLUMN)));
                next.truncate(MOST_IN_COLUMN);
                if direction > 0 && step == 1 {
                    let mut elsewhere: Vec<String> = needs_from_elsewhere(map, center).collect();
                    elsewhere.dedup();
                    whats.extend(elsewhere.into_iter().map(What::Elsewhere));
                }
                for (row, what) in whats.into_iter().enumerate() {
                    if let What::Component(index) = what {
                        placed.insert(index, nodes.len());
                    }
                    nodes.push(Node { what, column: direction * step, row });
                }
                last = next;
            }
        }

        let mut edges = Vec::new();
        for (from, node) in &placed {
            for (need, given) in map.components[*from].1.needs.iter().zip(&map.given[*from]) {
                let is_open = given.len() > 1 && !need.takes_all;
                edges.extend(given.iter().filter_map(|to| Some((*node, *placed.get(to)?, is_open))));
            }
        }
        let elsewhere = nodes.iter().enumerate().filter(|(_, node)| matches!(node.what, What::Elsewhere(_)));
        edges.extend(elsewhere.map(|(index, _)| (0, index, false)));
        edges.sort_unstable();
        edges.dedup();
        Self { center, nodes, edges }
    }

    pub fn center(&self) -> usize {
        self.center
    }

    /// Where each goes in an area whose middle is `middle`.
    fn rects(&self, middle: Pos2) -> Vec<Rect> {
        let step = NODE + GAP;
        let rect = |node: &Node| {
            let rows = self.nodes.iter().filter(|other| other.column == node.column).count();
            let y = (node.row as f32 - (rows as f32 - 1.0) / 2.0) * step.y;
            Rect::from_center_size(middle + Vec2::new(node.column as f32 * step.x, y), NODE)
        };
        self.nodes.iter().map(rect).collect()
    }
}

/// The types the component at `index` needs that the project has none of.
fn needs_from_elsewhere(map: &ComponentMap, index: usize) -> impl Iterator<Item = String> {
    let needs = map.components[index].1.needs.iter().zip(&map.given[index]);
    needs.filter(|(_, given)| given.is_empty()).map(|(need, _)| need.type_.shown())
}

/// Shows it, returning the component that was clicked.
pub(super) fn show(ui: &mut egui::Ui, map: &ComponentMap, shown: &Neighborhood) -> Option<usize> {
    let mut clicked = None;
    // Beginning in the middle, where the one picked is.
    egui::ScrollArea::both().id_salt(("component_graph", shown.center)).auto_shrink(false).show(ui, |ui| {
        let bounds = shown.rects(Pos2::ZERO).into_iter().fold(Rect::NOTHING, Rect::union).expand(8.0);
        let size = bounds.size().max(ui.available_size());
        let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let is_wider = |space: f32, needed: f32| space >= needed;
        // In the middle, unless one side has more than fits beside it.
        let middle = Pos2::new(
            if is_wider(size.x, 2.0 * bounds.max.x.max(-bounds.min.x)) { area.center().x } else { area.min.x - bounds.min.x },
            area.center().y,
        );
        let rects = shown.rects(middle);
        let weak = ui.visuals().weak_text_color();
        for (from, to, is_open) in &shown.edges {
            let color = if *is_open { ui.visuals().warn_fg_color } else { weak };
            let is_near = *from == 0 || *to == 0;
            wire(ui.painter(), rects[*from], rects[*to], if is_near { color } else { color.gamma_multiply(0.5) });
        }
        for (node, rect) in shown.nodes.iter().zip(rects) {
            match &node.what {
                What::Component(index) => {
                    let component = &map.components[*index].1;
                    let button = egui::Button::new(component.name.as_str()).truncate().selected(*index == shown.center);
                    let hover = format!("{} {}", component.kind, component.type_.shown());
                    if ui.put(rect, button).on_hover_text(hover).clicked() {
                        clicked = Some(*index);
                    }
                }
                What::Elsewhere(name) => {
                    let label = egui::Label::new(egui::RichText::new(name).weak()).truncate();
                    ui.painter().rect_filled(rect, 2.0, ui.visuals().panel_fill);
                    ui.put(rect, label).on_hover_text(t().palettes.component_from_elsewhere);
                }
                What::More(count) => {
                    ui.put(rect, egui::Label::new(egui::RichText::new(msg::more_components(*count)).weak()));
                }
            }
        }
    });
    clicked
}

/// From the right of the one that needs to the left of the one it is given,
/// where the arrow is.
fn wire(painter: &egui::Painter, from: Rect, to: Rect, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let (start, end) = (from.right_center(), to.left_center());
    let bend = Vec2::new(GAP.x * 0.6, 0.0);
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [start, start + bend, end - bend, end],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    painter.line_segment([end, end + Vec2::new(-6.0, -4.0)], stroke);
    painter.line_segment([end, end + Vec2::new(-6.0, 4.0)], stroke);
}

#[cfg(test)]
#[path = "graph_test.rs"]
mod graph_test;
