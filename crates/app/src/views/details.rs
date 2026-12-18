use egui::{RichText, Ui};
use egui_extras::{Column, TableBuilder};
use ne_model::NodeKind;

use crate::content;
use crate::data::Loaded;
use crate::logic;
use crate::nav::Nav;

pub fn show(ui: &mut Ui, loaded: &Loaded, nav: &mut Nav, content: &mut content::State) -> bool {
    let mut show_in_treemap = false;
    let Some(id) = nav.selected else {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.weak("Select a file or directory to see details");
        });
        return false;
    };
    let node = &loaded.image.nodes[id];
    ui.add_space(4.0);
    ui.label(
        RichText::new(if id == ne_model::ROOT {
            "/".to_string()
        } else {
            node.name.clone()
        })
        .size(17.0)
        .strong(),
    );
    ui.add(egui::Label::new(RichText::new(loaded.image.path_of(id)).weak().monospace()).wrap());
    ui.add_space(6.0);
    if ui.button("Show in treemap").clicked() {
        show_in_treemap = true;
    }
    if content::is_actionable(loaded, id) {
        ui.add_space(4.0);
        content::actions_ui(ui, loaded, id, content, false);
    }
    ui.add_space(8.0);

    let kind = match node.kind {
        NodeKind::Dir => "Directory",
        NodeKind::File => "Regular file",
        NodeKind::Symlink => "Symlink",
        NodeKind::Other => "Other",
    };
    egui::Grid::new("details-grid")
        .num_columns(2)
        .spacing([14.0, 5.0])
        .show(ui, |ui| {
            let mut row_with = |k: &str, v: String, hint: Option<&str>| {
                let key = ui.weak(k);
                let val = ui.label(v);
                if let Some(text) = hint {
                    key.on_hover_text(text);
                    val.on_hover_text(text);
                }
                ui.end_row();
            };
            row_with("Kind", kind.into(), None);
            row_with(
                "Size",
                format!(
                    "{} ({} B)",
                    logic::format_bytes(loaded.size(id)),
                    logic::format_count(loaded.size(id))
                ),
                None,
            );
            if node.kind == NodeKind::Dir {
                row_with("Files", logic::format_count(loaded.files(id)), None);
            }
            row_with(
                "Mode",
                format!(
                    "{} ({:04o})",
                    logic::mode_string(node.mode, node.kind),
                    node.mode & 0o7777
                ),
                None,
            );
            row_with("uid / gid", format!("{} / {}", node.uid, node.gid), None);
            row_with("mtime", logic::format_mtime(node.mtime), None);
            row_with(
                "ino / nlink",
                format!("{} / {}", node.ino, node.nlink),
                Some(crate::help::details::INO),
            );
            if let Some(t) = &node.symlink_target {
                row_with("Target", t.clone(), None);
            }
            if loaded.derived.prefetched[id] {
                row_with("Prefetch", "yes".into(), None);
            }
        });

    if !node.chunks.is_empty() {
        ui.add_space(10.0);
        crate::help::heading(
            ui,
            &format!("Chunks ({})", logic::format_count(node.chunks.len() as u64)),
            crate::help::details::CHUNKS,
        );
        ui.add_space(4.0);
        let avail_h = ui.available_height();
        TableBuilder::new(ui)
            .id_salt(("chunks", id))
            .striped(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .max_scroll_height(avail_h)
            .column(Column::auto().at_least(40.0))
            .column(Column::auto().at_least(90.0))
            .column(Column::auto().at_least(70.0))
            .column(Column::auto().at_least(70.0))
            .column(Column::remainder().at_least(110.0).clip(true))
            .header(20.0, |mut h| {
                for t in ["Blob", "C.off", "C.size", "U.size", "Digest"] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|body| {
                body.rows(20.0, node.chunks.len(), |mut row| {
                    let c = &node.chunks[row.index()];
                    row.col(|ui| {
                        ui.colored_label(
                            crate::theme::accent(c.blob_index as usize),
                            format!("#{}", c.blob_index),
                        );
                    });
                    row.col(|ui| {
                        ui.label(logic::format_count(c.compressed_offset));
                    });
                    row.col(|ui| {
                        ui.label(logic::format_bytes(c.compressed_size as u64));
                    });
                    row.col(|ui| {
                        ui.label(logic::format_bytes(c.uncompressed_size as u64));
                    });
                    row.col(|ui| {
                        ui.monospace(logic::short_digest(&c.digest));
                    });
                });
            });
    }
    show_in_treemap
}
