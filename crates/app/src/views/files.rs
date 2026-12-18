use std::collections::HashSet;

use crate::theme;
use egui::{pos2, RichText, Sense, Shape, Stroke, Ui};
use egui_extras::{Column, TableBuilder};
use ne_model::{NodeId, NodeKind, ROOT};

use crate::content;
use crate::data::Loaded;
use crate::logic::{self, Row};
use crate::nav::Nav;
use crate::theme::ACCENT;

const SEARCH_LIMIT: usize = 5000;

#[derive(Default)]
pub struct FilesState {
    pub query: String,
    pub expanded: HashSet<NodeId>,
    rows: Vec<Row>,
    rows_key: Option<(u64, usize)>,
    hits: Vec<NodeId>,
    hits_key: Option<(u64, String)>,
    pub scroll_to: Option<NodeId>,
}

impl FilesState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn reveal(&mut self, loaded: &Loaded, id: NodeId) {
        let mut cur = loaded.image.nodes[id].parent;
        while let Some(p) = cur {
            self.expanded.insert(p);
            cur = loaded.image.nodes[p].parent;
        }
        self.query.clear();
        self.rows_key = None;
        self.scroll_to = Some(id);
    }
}

pub fn show(
    ui: &mut Ui,
    loaded: &Loaded,
    state: &mut FilesState,
    nav: &mut Nav,
    content: &mut content::State,
) {
    use crate::help::files as h;
    ui.add_space(4.0);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Search");
        ui.add_sized(
            [320.0, ui.spacing().interact_size.y],
            egui::TextEdit::singleline(&mut state.query)
                .hint_text("path substring")
                .vertical_align(egui::Align::Center),
        );
        if !state.query.is_empty() && ui.button("Clear").clicked() {
            state.query.clear();
        }
        if ui
            .button("Collapse all")
            .on_hover_text("Collapse every expanded folder")
            .clicked()
        {
            state.expanded.clear();
        }
    });
    ui.add_space(4.0);

    let searching = !state.query.is_empty();
    if searching {
        let key = (loaded.id, state.query.clone());
        if state.hits_key.as_ref() != Some(&key) {
            state.hits = logic::search_paths(loaded, &state.query, SEARCH_LIMIT);
            state.hits_key = Some(key);
        }
        ui.weak(format!(
            "{} matches{}",
            logic::format_count(state.hits.len() as u64),
            if state.hits.len() >= SEARCH_LIMIT {
                " (truncated)"
            } else {
                ""
            }
        ));
    } else {
        let key = (loaded.id, state.expanded.len());
        if state.rows_key != Some(key) || state.rows.is_empty() {
            state.rows = logic::flatten_tree(&loaded.derived.sorted_children, &state.expanded, ROOT);
            state.rows_key = Some(key);
        }
    }

    let n = if searching {
        state.hits.len()
    } else {
        state.rows.len()
    };
    let avail_h = ui.available_height();
    let mut table = TableBuilder::new(ui)
        .striped(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .sense(Sense::click())
        .max_scroll_height(avail_h)
        .column(Column::remainder().at_least(200.0).clip(true))
        .column(Column::exact(90.0))
        .column(Column::exact(70.0))
        .column(Column::exact(84.0))
        .column(Column::exact(90.0))
        .column(Column::exact(90.0));
    if let Some(target) = state.scroll_to.take() {
        if let Some(i) = state.rows.iter().position(|r| r.id == target) {
            table = table.scroll_to_row(i, Some(egui::Align::Center));
        }
    }

    let mut toggle: Option<NodeId> = None;
    let mut clicked: Option<NodeId> = None;
    table
        .header(22.0, |mut hd| {
            hd.col(|ui| {
                ui.strong("Name");
            });
            for (t, text) in [
                ("Size", h::SIZE),
                ("Files", h::FILES),
                ("Chunks", h::CHUNKS),
                ("Mode", h::MODE),
                ("uid:gid", h::OWNER),
            ] {
                hd.col(|ui| super::col_header(ui, t, text));
            }
        })
        .body(|body| {
            body.rows(22.0, n, |mut row| {
                let (id, depth) = if searching {
                    (state.hits[row.index()], 0)
                } else {
                    let r = state.rows[row.index()];
                    (r.id, r.depth)
                };
                let node = &loaded.image.nodes[id];
                row.set_selected(nav.selected == Some(id));
                row.col(|ui| {
                    if searching {
                        ui.label(loaded.image.path_of(id));
                        return;
                    }
                    ui.add_space(depth as f32 * 14.0);
                    if node.kind == NodeKind::Dir && !node.children.is_empty() {
                        if arrow(ui, state.expanded.contains(&id)) {
                            toggle = Some(id);
                        }
                    } else {
                        ui.add_space(16.0 + ui.spacing().item_spacing.x);
                    }
                    let text = RichText::new(&node.name);
                    ui.label(if node.kind == NodeKind::Dir {
                        text.color(ACCENT)
                    } else {
                        text
                    });
                });
                row.col(|ui| {
                    ui.label(logic::format_bytes(loaded.size(id)));
                });
                row.col(|ui| {
                    if node.kind == NodeKind::Dir {
                        ui.label(logic::format_count(loaded.files(id)));
                    }
                });
                row.col(|ui| {
                    ui.label(logic::format_count(loaded.derived.subtree_chunks[id]));
                });
                row.col(|ui| {
                    ui.monospace(logic::mode_string(node.mode, node.kind));
                });
                row.col(|ui| {
                    ui.label(format!("{}:{}", node.uid, node.gid));
                });
                let resp = row.response().on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    clicked = Some(id);
                }
                if content::is_actionable(loaded, id) {
                    resp.context_menu(|ui| content::actions_ui(ui, loaded, id, content, true));
                }
                if row.response().double_clicked() && node.kind == NodeKind::Dir {
                    toggle = Some(id);
                }
            });
        });
    if let Some(id) = toggle {
        if !state.expanded.remove(&id) {
            state.expanded.insert(id);
        }
    }
    if let Some(id) = clicked {
        nav.selected = Some(id);
    }
}

fn arrow(ui: &mut Ui, open: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
    let c = rect.center();
    let col = if resp.hovered() {
        theme::WHITE
    } else {
        theme::TEXT_DIM
    };
    let pts = if open {
        vec![
            pos2(c.x - 4.0, c.y - 2.5),
            pos2(c.x + 4.0, c.y - 2.5),
            pos2(c.x, c.y + 3.5),
        ]
    } else {
        vec![
            pos2(c.x - 2.5, c.y - 4.0),
            pos2(c.x - 2.5, c.y + 4.0),
            pos2(c.x + 3.5, c.y),
        ]
    };
    ui.painter().add(Shape::convex_polygon(pts, col, Stroke::NONE));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
