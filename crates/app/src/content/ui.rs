use egui::{RichText, Ui};
use ne_content::stored_size;
use ne_model::{NodeId, NodeKind, Source};

use super::preview::{progress_text, Preview};
use super::{Request, State, Status, Viewer};
use crate::data::Loaded;
use crate::help;
use crate::logic;
use crate::theme;

pub(super) fn show_viewer(ctx: &egui::Context, viewer: &mut Option<Viewer>) {
    let Some(v) = viewer else { return };
    let mut open = true;
    egui::Window::new(v.title.clone())
        .id(egui::Id::new("file_viewer"))
        .open(&mut open)
        .resizable(true)
        .default_size([800.0, 600.0])
        .show(ctx, |ui| {
            if let Some(note) = &v.note {
                ui.label(RichText::new(note).color(theme::TEXT_DIM));
                ui.add_space(4.0);
            }
            match &v.body {
                Preview::Empty => {
                    ui.label("(empty file)");
                }
                Preview::Text(t) | Preview::Hex(t) => {
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        let mut text: &str = t;
                        ui.add(
                            egui::TextEdit::multiline(&mut text)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY),
                        );
                    });
                }
            }
        });
    if !open {
        *viewer = None;
    }
}

enum Target {
    Ready { node: NodeId, via: Option<String> },
    Blocked(String),
}

fn target(loaded: &Loaded, id: NodeId) -> Option<Target> {
    let image = &loaded.image;
    let node = match image.nodes[id].kind {
        NodeKind::File => id,
        NodeKind::Symlink => match image.resolve_symlink(id) {
            Ok(t) => t,
            Err(e) => return Some(Target::Blocked(e.to_string())),
        },
        _ => return None,
    };
    if image.nodes[node].kind != NodeKind::File {
        return Some(Target::Blocked(
            "This symlink does not point to a regular file.".into(),
        ));
    }
    let via = (node != id).then(|| image.path_of(node));
    if !matches!(image.source, Source::Registry { .. }) {
        return Some(Target::Blocked(help::content::UNAVAILABLE.into()));
    }
    if loaded.size(node) == 0 {
        return Some(Target::Blocked("This file is empty.".into()));
    }
    Some(Target::Ready { node, via })
}

pub fn is_actionable(loaded: &Loaded, id: NodeId) -> bool {
    matches!(loaded.image.nodes[id].kind, NodeKind::File | NodeKind::Symlink)
}

pub fn actions_ui(ui: &mut Ui, loaded: &Loaded, id: NodeId, state: &mut State, menu: bool) {
    let Some(t) = target(loaded, id) else { return };
    let (node, reason) = match &t {
        Target::Ready { node, via } => {
            if let Some(p) = via {
                ui.add(egui::Label::new(RichText::new(format!("Symlink to {p}")).weak()).wrap());
            }
            (Some(*node), None)
        }
        Target::Blocked(r) => (None, Some(r.as_str())),
    };
    let enabled = node.is_some() && !state.busy();
    let mut buttons = |ui: &mut Ui| {
        let mut clicked = None;
        for (label, hint, is_view) in [
            ("View", help::content::VIEW, true),
            ("Save as\u{2026}", help::content::SAVE, false),
        ] {
            let resp = ui.add_enabled(enabled, egui::Button::new(label));
            let resp = if node.is_some() {
                if state.busy() {
                    resp
                } else {
                    resp.on_hover_text(hint)
                }
            } else {
                resp.on_disabled_hover_text(reason.unwrap_or_default())
            };
            if resp.clicked() {
                clicked = Some(is_view);
            }
        }
        if let (Some(node), Some(is_view)) = (node, clicked) {
            state.request = Some(if is_view {
                Request::View(node)
            } else {
                Request::Save {
                    node,
                    confirmed: false,
                }
            });
            return true;
        }
        false
    };
    if menu {
        if buttons(ui) {
            ui.close();
        }
    } else {
        ui.horizontal(|ui| {
            buttons(ui);
        });
    }
    if let Some(node) = node {
        status_ui(ui, loaded, state, node);
    }
}

fn status_ui(ui: &mut Ui, loaded: &Loaded, state: &mut State, node: NodeId) {
    if let Some(job) = state.job.as_ref().filter(|j| j.node == node) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(match job.progress {
                Some((d, t)) => progress_text(d, t),
                None => format!("Connecting{}", '\u{2026}'),
            });
        });
    }
    if state.confirm == Some(node) {
        ui.add(
            egui::Label::new(format!(
                "This file is {}. Download it anyway?",
                logic::format_bytes(stored_size(&loaded.image, node))
            ))
            .wrap(),
        );
        ui.horizontal(|ui| {
            if ui.button("Download").clicked() {
                state.request = Some(Request::Save {
                    node,
                    confirmed: true,
                });
            }
            if ui.button("Cancel").clicked() {
                state.confirm = None;
            }
        });
    }
    match &state.status {
        Some((n, Status::Info(m))) if *n == node => {
            ui.add(egui::Label::new(RichText::new(m).color(theme::OK)).wrap());
        }
        Some((n, Status::Error(m))) if *n == node => {
            ui.add(egui::Label::new(RichText::new(m).color(theme::WARN)).wrap());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ne_model::ROOT;

    use super::*;

    use egui_kittest::kittest::Queryable;

    fn registry_loaded() -> (Loaded, NodeId, NodeId) {
        let mut loaded = crate::demo::loaded();
        let image = Arc::make_mut(&mut loaded.image);
        image.source = Source::Registry {
            reference: "r.example/o/i:t".into(),
            manifest_digest: "sha256:0".into(),
            platform: "linux/amd64".into(),
        };
        let file = (0..image.nodes.len())
            .find(|&i| image.nodes[i].kind == NodeKind::File)
            .unwrap();
        let link = image.nodes.len();
        let mut n = image.nodes[file].clone();
        n.name = "link".into();
        n.kind = NodeKind::Symlink;
        n.symlink_target = Some(format!("/{}", image.path_of(file).trim_start_matches('/')));
        n.parent = Some(ROOT);
        n.chunks.clear();
        image.nodes.push(n);
        image.nodes[ROOT].children.push(link);
        let mut analysis_size = loaded.analysis.subtree_size.clone();
        analysis_size.push(0);
        loaded.analysis.subtree_size = analysis_size;
        (loaded, file, link)
    }

    fn panel(loaded: Loaded, id: NodeId) -> egui_kittest::Harness<'static, (Loaded, State)> {
        egui_kittest::Harness::new_ui_state(
            move |ui, (loaded, state): &mut (Loaded, State)| actions_ui(ui, loaded, id, state, false),
            (loaded, State::default()),
        )
    }

    #[test]
    fn view_click_requests_the_file_for_registry_images() {
        let (loaded, file, _) = registry_loaded();
        let mut h = panel(loaded, file);
        h.run();
        h.get_by_label("View").click();
        h.run();
        assert_eq!(h.state().1.request, Some(Request::View(file)));
    }

    #[test]
    fn save_click_requests_unconfirmed_save() {
        let (loaded, file, _) = registry_loaded();
        let mut h = panel(loaded, file);
        h.run();
        h.get_by_label("Save as\u{2026}").click();
        h.run();
        assert_eq!(
            h.state().1.request,
            Some(Request::Save {
                node: file,
                confirmed: false
            })
        );
    }

    #[test]
    fn symlink_actions_target_the_resolved_file_and_say_so() {
        let (loaded, file, link) = registry_loaded();
        let path = loaded.image.path_of(file);
        let mut h = panel(loaded, link);
        h.run();
        assert!(h.query_by_label_contains(&format!("Symlink to {path}")).is_some());
        h.get_by_label("View").click();
        h.run();
        assert_eq!(h.state().1.request, Some(Request::View(file)));
    }

    #[test]
    fn local_bootstrap_disables_both_buttons() {
        let (mut loaded, file, _) = registry_loaded();
        Arc::make_mut(&mut loaded.image).source = Source::File("x.boot".into());
        let mut h = panel(loaded, file);
        h.run();
        h.get_by_label("View").click();
        h.get_by_label("Save as\u{2026}").click();
        h.run();
        assert!(h.state().1.request.is_none());
    }

    #[test]
    fn dangling_symlink_disables_buttons() {
        let (mut loaded, _, link) = registry_loaded();
        Arc::make_mut(&mut loaded.image).nodes[link].symlink_target = Some("/does/not/exist".into());
        let mut h = panel(loaded, link);
        h.run();
        h.get_by_label("View").click();
        h.run();
        assert!(h.state().1.request.is_none());
    }
}
