use crate::theme;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui};
use ne_model::{NodeId, NodeKind};

use crate::data::Loaded;
use crate::logic::{self, ColorMode};
use crate::nav::Nav;

const HEADER_H: f32 = 17.0;
const PAD: f32 = 2.0;
const MAX_CHILDREN: usize = 400;
const MAX_CELLS: usize = 40_000;
const MAX_DEPTH: u8 = 12;
const MIN_CELL: f32 = 2.0;
const ZOOM_SECS: f64 = 0.2;

#[derive(Clone, Copy)]
pub struct Cell {
    pub id: NodeId,
    pub rect: Rect,
    pub depth: u8,
    pub header: bool,
}

struct CachedLayout {
    load_id: u64,
    dir: NodeId,
    size: (u32, u32),
    cells: Vec<Cell>,
}

#[derive(Clone, Copy)]
enum ZoomKind {
    In { from: Rect },
    Out { child: NodeId },
}

struct Zoom {
    start: f64,
    kind: ZoomKind,
}

pub struct TreemapState {
    pub mode: ColorMode,
    layout: Option<CachedLayout>,
    prev_dir: Option<(u64, NodeId)>,
    zoom: Option<Zoom>,
}

impl Default for TreemapState {
    fn default() -> Self {
        Self {
            mode: ColorMode::Type,
            layout: None,
            prev_dir: None,
            zoom: None,
        }
    }
}

impl TreemapState {
    pub fn reset(&mut self) {
        self.layout = None;
        self.prev_dir = None;
        self.zoom = None;
    }
}

pub fn compute_layout(loaded: &Loaded, dir: NodeId, w: f32, h: f32) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut stack = vec![(dir, Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)), 0u8)];
    while let Some((parent, area, depth)) = stack.pop() {
        if cells.len() >= MAX_CELLS {
            break;
        }
        let kids: Vec<NodeId> = loaded.derived.sorted_children[parent]
            .iter()
            .copied()
            .filter(|&c| loaded.size(c) > 0)
            .take(MAX_CHILDREN)
            .collect();
        let weights: Vec<f64> = kids.iter().map(|&c| loaded.size(c) as f64).collect();
        let rects = ne_treemap::squarify(
            &weights,
            ne_treemap::Rect {
                x: area.min.x,
                y: area.min.y,
                w: area.width(),
                h: area.height(),
            },
        );
        for (&id, r) in kids.iter().zip(&rects) {
            if r.w < MIN_CELL || r.h < MIN_CELL {
                continue;
            }
            let rect = Rect::from_min_size(pos2(r.x, r.y), vec2(r.w, r.h));
            let is_dir = loaded.image.nodes[id].kind == NodeKind::Dir;
            let header = is_dir && r.w >= 44.0 && r.h >= 34.0;
            cells.push(Cell {
                id,
                rect,
                depth,
                header,
            });
            if !is_dir || depth >= MAX_DEPTH {
                continue;
            }
            let top = if header { HEADER_H } else { PAD };
            let inner = Rect::from_min_max(
                pos2(rect.min.x + PAD, rect.min.y + top),
                pos2(rect.max.x - PAD, rect.max.y - PAD),
            );
            if inner.width() >= 6.0 && inner.height() >= 6.0 {
                stack.push((id, inner, depth + 1));
            }
        }
    }
    cells.sort_by_key(|c| c.depth);
    cells
}

fn map_rect(r: Rect, src: Rect, dst: Rect) -> Rect {
    let sx = dst.width() / src.width().max(1e-3);
    let sy = dst.height() / src.height().max(1e-3);
    Rect::from_min_max(
        pos2(
            dst.min.x + (r.min.x - src.min.x) * sx,
            dst.min.y + (r.min.y - src.min.y) * sy,
        ),
        pos2(
            dst.min.x + (r.max.x - src.min.x) * sx,
            dst.min.y + (r.max.y - src.min.y) * sy,
        ),
    )
}

fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::from_min_max(a.min.lerp(b.min, t), a.max.lerp(b.max, t))
}

pub fn show(ui: &mut Ui, loaded: &Loaded, state: &mut TreemapState, nav: &mut Nav) {
    ui.add_space(4.0);
    ui.add_space(4.0);
    header(ui, loaded, state, nav);
    ui.add_space(4.0);

    let avail = ui.available_size();
    let (resp, painter) = ui.allocate_painter(avail, Sense::click());
    let vp = resp.rect;
    let size = (
        vp.width().round().max(1.0) as u32,
        vp.height().round().max(1.0) as u32,
    );
    let now = ui.input(|i| i.time);

    let stale = state
        .layout
        .as_ref()
        .is_none_or(|l| l.load_id != loaded.id || l.dir != nav.cwd || l.size != size);
    if stale {
        let old = state.layout.take();
        let cells = compute_layout(loaded, nav.cwd, size.0 as f32, size.1 as f32);
        if let Some((lid, prev)) = state.prev_dir {
            if lid == loaded.id && prev != nav.cwd {
                if loaded.image.nodes[prev].parent == Some(nav.cwd) {
                    state.zoom = Some(Zoom {
                        start: now,
                        kind: ZoomKind::Out { child: prev },
                    });
                } else if loaded.image.nodes[nav.cwd].parent == Some(prev) {
                    let from = old
                        .as_ref()
                        .filter(|l| l.load_id == lid && l.dir == prev)
                        .and_then(|l| {
                            let s = vec2(l.size.0 as f32, l.size.1 as f32);
                            l.cells.iter().find(|c| c.id == nav.cwd).map(|c| {
                                Rect::from_min_max(
                                    pos2(c.rect.min.x / s.x, c.rect.min.y / s.y),
                                    pos2(c.rect.max.x / s.x, c.rect.max.y / s.y),
                                )
                            })
                        });
                    if let Some(from) = from {
                        state.zoom = Some(Zoom {
                            start: now,
                            kind: ZoomKind::In { from },
                        });
                    }
                } else {
                    state.zoom = None;
                }
            }
        }
        state.prev_dir = Some((loaded.id, nav.cwd));
        state.layout = Some(CachedLayout {
            load_id: loaded.id,
            dir: nav.cwd,
            size,
            cells,
        });
    }
    let layout = state.layout.as_ref().expect("layout computed above");

    let whole = Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0 as f32, size.1 as f32));
    let mut animating = false;
    let (src, dst) = match &state.zoom {
        Some(z) => {
            let t = ((now - z.start) / ZOOM_SECS).clamp(0.0, 1.0) as f32;
            if t >= 1.0 {
                (whole, vp)
            } else {
                animating = true;
                let e = 1.0 - (1.0 - t).powi(3);
                match z.kind {
                    ZoomKind::In { from } => {
                        let from_abs = Rect::from_min_max(
                            pos2(
                                vp.min.x + from.min.x * vp.width(),
                                vp.min.y + from.min.y * vp.height(),
                            ),
                            pos2(
                                vp.min.x + from.max.x * vp.width(),
                                vp.min.y + from.max.y * vp.height(),
                            ),
                        );
                        (whole, lerp_rect(from_abs, vp, e))
                    }
                    ZoomKind::Out { child } => {
                        let cr = layout
                            .cells
                            .iter()
                            .find(|c| c.id == child)
                            .map(|c| c.rect)
                            .unwrap_or(whole);
                        (lerp_rect(cr, whole, e), vp)
                    }
                }
            }
        }
        None => (whole, vp),
    };
    if animating {
        ui.ctx().request_repaint();
    } else {
        state.zoom = None;
    }

    let painter = painter.with_clip_rect(vp);
    painter.rect_filled(vp, CornerRadius::same(4), theme::TREEMAP_BG);

    let pointer = if animating { None } else { resp.hover_pos() };
    let mut hovered: Option<Cell> = None;
    let mut mapped: Vec<(Cell, Rect)> = Vec::with_capacity(layout.cells.len());
    for c in &layout.cells {
        let r = map_rect(c.rect, src, dst);
        if !r.intersects(vp) || r.width() < 1.0 || r.height() < 1.0 {
            continue;
        }
        if let Some(p) = pointer {
            if r.contains(p) {
                hovered = Some(*c);
            }
        }
        mapped.push((*c, r));
    }

    let bg = theme::TREEMAP_BG;
    for (c, r) in &mapped {
        let node = &loaded.image.nodes[c.id];
        let fill = logic::node_color(state.mode, &loaded.image, &loaded.derived, c.id);
        painter.rect_filled(*r, 0, fill);
        if c.header {
            let hr = Rect::from_min_size(
                r.min,
                vec2(r.width(), HEADER_H * (r.height() / (c.rect.height())).min(1.5)),
            );
            painter.rect_filled(hr, 0, theme::DIR_HEADER);
            label(&painter, hr, &node.name, theme::TEXT, true);
        } else if node.kind != NodeKind::Dir {
            let tc = logic::text_on(fill);
            if r.width() > 54.0 && r.height() > 18.0 {
                label(&painter, *r, &node.name, tc, false);
            }
        }
        painter.rect_stroke(*r, 0, Stroke::new(1.0, bg), StrokeKind::Inside);
    }

    if let Some(sel) = nav.selected {
        if let Some((_, r)) = mapped.iter().find(|(c, _)| c.id == sel) {
            painter.rect_stroke(*r, 0, Stroke::new(2.0, theme::WHITE), StrokeKind::Inside);
        }
    }
    if let Some(h) = hovered {
        if let Some((_, r)) = mapped.iter().find(|(c, _)| c.id == h.id) {
            painter.rect_stroke(*r, 0, Stroke::new(1.5, theme::BRIGHT_CYAN), StrokeKind::Inside);
        }
    }

    if layout.cells.is_empty() {
        painter.text(
            vp.center(),
            Align2::CENTER_CENTER,
            "Nothing to show in this directory",
            FontId::proportional(15.0),
            theme::TEXT_DIM,
        );
    }

    if let Some(h) = hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        resp.clone()
            .on_hover_ui_at_pointer(|ui| tooltip(ui, loaded, h.id));
        if resp.clicked() {
            nav.selected = Some(h.id);
            if loaded.image.nodes[h.id].kind == NodeKind::Dir {
                nav.cwd = h.id;
            }
        }
    }
    let up = resp.secondary_clicked()
        || (!ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Backspace)));
    if up && !animating {
        if let Some(p) = logic::parent_dir(&loaded.image, nav.cwd) {
            nav.cwd = p;
        }
    }
}

fn label(painter: &egui::Painter, r: Rect, text: &str, color: Color32, bold: bool) {
    let p = painter.with_clip_rect(r.shrink(1.0));
    let font = if bold {
        FontId::proportional(12.5)
    } else {
        FontId::proportional(12.0)
    };
    p.text(r.min + vec2(5.0, 3.0), Align2::LEFT_TOP, text, font, color);
}

fn header(ui: &mut Ui, loaded: &Loaded, state: &mut TreemapState, nav: &mut Nav) {
    ui.horizontal(|ui| {
        let crumbs = logic::breadcrumb(&loaded.image, nav.cwd);
        let last = crumbs.len() - 1;
        for (i, (id, name)) in crumbs.iter().enumerate() {
            if i == last {
                ui.strong(name);
            } else {
                if crate::help::clickable(ui.link(name)).clicked() {
                    nav.cwd = *id;
                }
                ui.weak("›");
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for m in ColorMode::ALL.iter().rev() {
                ui.selectable_value(&mut state.mode, *m, m.label());
            }
            crate::help::explained_label(ui, "Color by", crate::help::treemap::COLOR);
        });
    });
}

fn tooltip(ui: &mut Ui, loaded: &Loaded, id: NodeId) {
    let node = &loaded.image.nodes[id];
    ui.set_max_width(420.0);
    ui.strong(loaded.image.path_of(id));
    ui.label(format!("Size: {}", logic::format_bytes(loaded.size(id))));
    if node.kind == NodeKind::Dir {
        ui.label(format!("Files: {}", logic::format_count(loaded.files(id))));
    }
    ui.label(format!(
        "Chunks: {}",
        logic::format_count(loaded.derived.subtree_chunks[id])
    ));
}
