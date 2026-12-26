//! What the project's framework puts together, and what goes where: every
//! component in a list, and the one picked there among those it is given and
//! those it goes to. Extensions tell what the files declare
//! (`Extension::components`); all is read anew, on a thread, when it is opened.

mod graph;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::Key;
use fg_core::EditorState;
use fg_extension::{ComponentMap, FileComponents, LocalizedText};
use fg_i18n::{lang, msg, t};

use crate::file_scan::{ScanCache, files_in, scan};
use crate::panels::go_to_file::fuzzy_score;
use crate::widgets::modal::show_wide_modal;
use graph::Neighborhood;

const LIST_WIDTH: f32 = 300.0;

type Cache = ScanCache<FileComponents>;

#[derive(Default)]
pub struct ComponentMapState {
    is_open: bool,
    /// What the extension calls the components.
    heading: String,
    filter: String,
    map: ComponentMap,
    /// The one picked, and what is around it.
    shown: Option<Neighborhood>,
    /// The file whose component is picked first.
    from: Option<PathBuf>,
    scanning: Option<Receiver<(Cache, ComponentMap)>>,
    cache: Cache,
}

impl ComponentMapState {
    /// Opens it and has the project read.
    pub fn open(&mut self, ctx: &egui::Context, state: &EditorState) {
        let cache = std::mem::take(&mut self.cache);
        *self = Self { is_open: true, cache, ..Self::default() };
        let Some(project) = &state.project else { return };
        let languages = &state.languages;
        let files = files_in(&project.tree, languages, |language| languages.has_components(language));
        let is_of = |language: &str| files.iter().any(|(_, of)| of.id() == language);
        let maps = languages.component_maps();
        let used = maps.iter().find(|map| map.language_ids.iter().any(|language| is_of(language)));
        let name = used.or(maps.first()).and_then(|map| LocalizedText::pick(&map.name, lang().tag()));
        self.heading = name.unwrap_or(t().palettes.component_map).to_string();
        self.from = state.active_tab.map(|tab| state.open_tabs[tab].path.clone());
        let unsaved: HashMap<PathBuf, String> = state
            .open_tabs
            .iter()
            .filter(|doc| doc.is_dirty())
            .map(|doc| (doc.path.clone(), doc.buffer.to_string()))
            .collect();

        let mut cache = std::mem::take(&mut self.cache);
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let found = scan(&files, &unsaved, &mut cache, |path, tree, source, language| {
                syntax::components(tree, source, language, path)
            });
            let _ = sender.send((cache, ComponentMap::new(found)));
            ctx.request_repaint();
        });
        self.scanning = Some(receiver);
    }

    fn poll(&mut self) {
        let Some(scanning) = &self.scanning else { return };
        match scanning.try_recv() {
            Ok((cache, map)) => {
                self.cache = cache;
                self.map = map;
                let of_the_file = self.map.components.iter().position(|(path, _)| Some(path) == self.from.as_ref());
                let first = of_the_file.or_else(|| self.listed().first().copied());
                self.shown = first.map(|index| Neighborhood::new(&self.map, index));
                self.scanning = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.scanning = None,
        }
    }

    /// Those that match what was typed, the best first, else by their names.
    fn listed(&self) -> Vec<usize> {
        let components = self.map.components.iter().enumerate();
        let mut listed: Vec<(i32, &str, usize)> = components
            .filter_map(|(index, (_, component))| {
                let text = format!("{} {} {}", component.name, component.type_.shown(), component.kind);
                Some((-fuzzy_score(&text, &self.filter)?, component.name.as_str(), index))
            })
            .collect();
        if self.filter.is_empty() {
            listed.iter_mut().for_each(|(score, ..)| *score = 0);
        }
        listed.sort_unstable();
        listed.into_iter().map(|(.., index)| index).collect()
    }
}

/// Shows it. Returns the place in a file that the user asked to go to.
pub fn show(ui: &egui::Ui, state: &mut ComponentMapState) -> Option<(PathBuf, usize)> {
    if !state.is_open {
        return None;
    }
    state.poll();
    let mut goes_to = None;
    let outcome = show_wide_modal(ui, "component_map", Some(()), |ui, ()| {
        let screen = ui.ctx().content_rect().size();
        let size = egui::vec2(screen.x * 0.85, screen.y * 0.8);
        ui.set_min_size(size);
        let is_closed = ui
            .horizontal(|ui| {
                ui.heading(&state.heading);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.button(t().common.close).clicked()
                })
                .inner
            })
            .inner;
        ui.separator();
        let height = ui.min_rect().top() + size.y - ui.cursor().top();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(LIST_WIDTH, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(LIST_WIDTH);
                goes_to = list(ui, state, height);
            });
            ui.separator();
            ui.allocate_ui_with_layout(ui.available_size(), egui::Layout::top_down(egui::Align::Min), |ui| {
                goes_to = goes_to.or(picked(ui, state));
            });
        });
        is_closed
    });
    if goes_to.is_some() || outcome.is_some_and(|(is_closed, escape)| is_closed || escape) {
        state.is_open = false;
    }
    let (index, need) = goes_to?;
    let (path, component) = &state.map.components[index];
    Some((path.clone(), need.map_or(component.at, |need: usize| component.needs[need].at)))
}

/// A component, or one of its needs, to go to.
type Target = (usize, Option<usize>);

fn list(ui: &mut egui::Ui, state: &mut ComponentMapState, height: f32) -> Option<Target> {
    let bottom = ui.min_rect().top() + height;
    let field = ui.add(egui::TextEdit::singleline(&mut state.filter).desired_width(f32::INFINITY));
    field.request_focus();
    if state.scanning.is_some() {
        ui.weak(t().palettes.scanning_project);
        return None;
    }
    let listed = state.listed();
    if listed.is_empty() {
        ui.weak(if state.map.components.is_empty() { t().palettes.no_components } else { t().common.no_matches });
        return None;
    }
    let picked = state.shown.as_ref().map(Neighborhood::center);
    let position = listed.iter().position(|index| Some(*index) == picked);
    let step = |key| ui.input(|input| input.key_pressed(key));
    let moved = match position {
        _ if field.changed() => Some(0),
        None => Some(0),
        Some(at) if step(Key::ArrowDown) => Some((at + 1).min(listed.len() - 1)),
        Some(at) if step(Key::ArrowUp) => Some(at.saturating_sub(1)),
        _ => None,
    };
    let mut next = moved.map(|at| listed[at]);
    let row_height = ui.spacing().interact_size.y;
    // The dialog scrolls as a whole where it has to, so it tells no height.
    let height = (bottom - ui.cursor().top()).max(row_height);
    let mut area = egui::ScrollArea::vertical().auto_shrink(false).max_height(height).min_scrolled_height(height);
    if let Some(at) = moved {
        let row = row_height + ui.spacing().item_spacing.y;
        area = area.vertical_scroll_offset((at as f32 * row - height / 2.0).max(0.0));
    }
    let mut goes_to = None;
    area.show_rows(ui, row_height, listed.len(), |ui, rows| {
        for index in listed[rows].iter().copied() {
            let component = &state.map.components[index].1;
            let text = format!("{}  {}", component.name, component.kind);
            let row = egui::Button::selectable(next.or(picked) == Some(index), text).truncate();
            let row = ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| ui.add(row)).inner;
            let row = row.on_hover_text(component.type_.shown());
            if row.double_clicked() {
                goes_to = Some((index, None));
            } else if row.clicked() {
                next = Some(index);
            }
        }
    });
    if let Some(index) = next {
        state.shown = Some(Neighborhood::new(&state.map, index));
    }
    let entered = ui.input(|input| input.key_pressed(Key::Enter));
    goes_to.or_else(|| state.shown.as_ref().filter(|_| entered).map(|shown| (shown.center(), None)))
}

/// The one picked: what it is, what the sources leave open, and the graph.
fn picked(ui: &mut egui::Ui, state: &mut ComponentMapState) -> Option<Target> {
    let shown = state.shown.as_ref()?;
    let center = shown.center();
    let (path, component) = &state.map.components[center];
    let mut goes_to = None;
    ui.horizontal(|ui| {
        ui.strong(&component.name);
        ui.label(format!("{} {}", component.kind, component.type_.shown()));
        if ui.button(t().palettes.open_source).on_hover_text(path.display().to_string()).clicked() {
            goes_to = Some((center, None));
        }
    });
    for (index, need) in component.needs.iter().enumerate() {
        let given = &state.map.given[center][index];
        if given.len() > 1 && !need.takes_all {
            let names: Vec<&str> = given.iter().map(|given| state.map.components[*given].1.name.as_str()).collect();
            let text = msg::several_components_fit(&need.label, &need.type_.shown(), &names.join(", "));
            if ui.link(egui::RichText::new(text).color(ui.visuals().warn_fg_color)).clicked() {
                goes_to = Some((center, Some(index)));
            }
        }
    }
    ui.separator();
    if let Some(index) = graph::show(ui, &state.map, shown) {
        if index == center {
            goes_to = Some((center, None));
        } else {
            state.filter.clear();
            state.shown = Some(Neighborhood::new(&state.map, index));
        }
    }
    goes_to
}

#[cfg(test)]
#[path = "component_map_test.rs"]
mod component_map_test;
