use crate::theme;
use egui::{vec2, Align2, FontId, Sense, Stroke, StrokeKind, Ui};
use egui_extras::{Column, TableBuilder};

use crate::data::Loaded;
use crate::logic;

pub fn show(ui: &mut Ui, loaded: &Loaded) {
    let image = &loaded.image;
    let total: u64 = image.blobs.iter().map(|b| b.compressed_size).sum();

    ui.add_space(4.0);
    ui.add_space(8.0);
    crate::help::heading(ui, "Share of compressed bytes", crate::help::blobs::SHARE);
    ui.add_space(4.0);
    let (resp, painter) = ui.allocate_painter(vec2(ui.available_width(), 34.0), Sense::hover());
    let rect = resp.rect;
    painter.rect_filled(rect, 3.0, theme::CARD);
    let mut x = rect.min.x;
    let mut hover_text = None;
    for b in &image.blobs {
        if total == 0 {
            break;
        }
        let w = rect.width() * (b.compressed_size as f32 / total as f32);
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.min.y), vec2(w, rect.height()));
        painter.rect_filled(r, 0, theme::accent(b.index as usize));
        painter.rect_stroke(r, 0, Stroke::new(1.0, theme::BG), StrokeKind::Inside);
        let pct = 100.0 * b.compressed_size as f32 / total as f32;
        if w > 70.0 {
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                format!("#{} · {pct:.1}%", b.index),
                FontId::proportional(12.0),
                logic::text_on(theme::accent(b.index as usize)),
            );
        }
        if resp.hover_pos().is_some_and(|p| r.contains(p)) {
            hover_text = Some(format!(
                "Blob #{} {}\n{} compressed ({pct:.1}%)",
                b.index,
                logic::short_digest(&b.id),
                logic::format_bytes(b.compressed_size)
            ));
        }
        x += w;
    }
    if let Some(t) = hover_text {
        resp.on_hover_text(t);
    }

    ui.add_space(12.0);
    crate::help::heading(ui, "Blobs", crate::help::blobs::TABLE);
    ui.add_space(4.0);
    let rows = image.blobs.len();
    let h = (28.0 + rows as f32 * 22.0).min(260.0);
    TableBuilder::new(ui)
        .id_salt("blobs_table")
        .striped(true)
        .cell_layout(cell_layout())
        .max_scroll_height(h)
        .column(Column::exact(36.0))
        .column(Column::exact(150.0))
        .column(Column::exact(120.0))
        .column(Column::exact(135.0))
        .column(Column::exact(80.0))
        .column(Column::exact(90.0))
        .column(Column::exact(90.0))
        .column(Column::remainder().at_least(200.0).clip(true))
        .header(22.0, |mut hd| {
            use crate::help::blobs as h;
            hd.col(|ui| {
                ui.strong("#");
            });
            hd.col(|ui| super::col_header(ui, "Blob", h::ID));
            for (t, text) in [
                ("Compressed", h::COMPRESSED),
                ("Uncompressed", h::UNCOMPRESSED),
                ("Ratio", h::RATIO),
                ("Chunks", h::CHUNKS),
                ("Files", h::FILES),
            ] {
                hd.col(|ui| super::col_header_right(ui, t, text));
            }
            hd.col(|ui| super::col_header(ui, "Created by", h::CREATED_BY));
        })
        .body(|body| {
            body.rows(22.0, rows, |mut row| {
                let idx = row.index();
                let b = &image.blobs[idx];
                let files = loaded
                    .analysis
                    .blobs
                    .iter()
                    .find(|u| u.blob_index == b.index)
                    .map(|u| u.files)
                    .unwrap_or(0);
                let ratio = if b.compressed_size > 0 {
                    b.uncompressed_size as f64 / b.compressed_size as f64
                } else {
                    0.0
                };
                row.col(|ui| {
                    ui.colored_label(theme::accent(b.index as usize), format!("{}", b.index));
                });
                row.col(|ui| {
                    ui.monospace(logic::short_digest(&b.id));
                });
                row.col(|ui| {
                    right_cell(ui, logic::format_bytes(b.compressed_size));
                });
                row.col(|ui| {
                    right_cell(ui, logic::format_bytes(b.uncompressed_size));
                });
                row.col(|ui| {
                    right_cell(ui, format!("{ratio:.2}×"));
                });
                row.col(|ui| {
                    right_cell(ui, logic::format_count(b.chunk_count as u64));
                });
                row.col(|ui| {
                    right_cell(ui, logic::format_count(files));
                });
                row.col(|ui| match image.blob_history.get(idx) {
                    Some(step) => {
                        let full = step.created_by.trim();
                        ui.add(egui::Label::new(clean_step(full)).truncate())
                            .on_hover_text(full);
                    }
                    None => {
                        ui.weak("unknown");
                    }
                });
            });
        });
    ui.add_space(4.0);
    let note = match &image.history_source {
        Some(src) if !image.blob_history.is_empty() => format!("Build steps from {src}"),
        _ => "Build history isn't recorded in this image or its source.".to_string(),
    };
    ui.label(egui::RichText::new(note).size(11.0).color(theme::TEXT_FAINT));

    if !image.manifest_layers.is_empty() {
        ui.add_space(16.0);
        crate::help::heading(ui, "Manifest layers", crate::help::blobs::LAYERS);
        ui.add_space(4.0);
        let n = image.manifest_layers.len();
        let avail_h = ui.available_height();
        TableBuilder::new(ui)
            .id_salt("manifest_layers_table")
            .striped(true)
            .cell_layout(cell_layout())
            .max_scroll_height(avail_h)
            .column(Column::exact(150.0))
            .column(Column::exact(380.0))
            .column(Column::exact(100.0))
            .column(Column::remainder())
            .header(22.0, |mut hd| {
                hd.col(|ui| {
                    ui.strong("Digest");
                });
                hd.col(|ui| super::col_header(ui, "Media type", crate::help::blobs::MEDIA_TYPE));
                hd.col(|ui| {
                    right_cell(ui, egui::RichText::new("Size").strong());
                });
                hd.col(|ui| super::col_header(ui, "Bootstrap", crate::help::blobs::BOOTSTRAP));
            })
            .body(|body| {
                body.rows(22.0, n, |mut row| {
                    let l = &image.manifest_layers[row.index()];
                    row.col(|ui| {
                        ui.monospace(logic::short_digest(&l.digest));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(&l.media_type).truncate());
                    });
                    row.col(|ui| {
                        right_cell(ui, logic::format_bytes(l.size));
                    });
                    row.col(|ui| {
                        if l.is_bootstrap {
                            ui.colored_label(crate::theme::ACCENT, "bootstrap");
                        }
                    });
                });
            });
    }
}

fn cell_layout() -> egui::Layout {
    egui::Layout::left_to_right(egui::Align::Center)
}

fn right_cell(ui: &mut Ui, text: impl Into<egui::WidgetText>) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(8.0);
        ui.label(text);
    });
}

fn clean_step(raw: &str) -> String {
    let mut s = raw.trim();
    s = s.strip_suffix("# buildkit").unwrap_or(s).trim_end();
    s = s.strip_prefix("/bin/sh -c ").unwrap_or(s);
    s = s.strip_prefix("#(nop)").unwrap_or(s).trim_start();
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(rest) = joined.strip_prefix("RUN /bin/sh -c ") {
        return format!("RUN {rest}");
    }
    for op in ["ADD ", "COPY "] {
        if let Some(rest) = joined.strip_prefix(op) {
            let is_hashed =
                rest.starts_with("file:") || rest.starts_with("dir:") || rest.starts_with("multi:");
            if let (true, Some((_, dest))) = (is_hashed, rest.rsplit_once(" in ")) {
                return format!("{}to {}", op, dest.trim());
            }
        }
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::clean_step;

    #[test]
    fn cleans_build_steps() {
        assert_eq!(clean_step("/bin/sh -c #(nop)  ADD file:abc in / "), "ADD to /");
        assert_eq!(
            clean_step("/bin/sh -c #(nop) COPY file:0b86 in /docker-entrypoint.d "),
            "COPY to /docker-entrypoint.d"
        );
        assert_eq!(
            clean_step("/bin/sh -c #(nop) COPY dir:9f1 in /app"),
            "COPY to /app"
        );
        assert_eq!(
            clean_step("/bin/sh -c apt-get update  \\\n && true"),
            "apt-get update \\ && true"
        );
        assert_eq!(
            clean_step("RUN /bin/sh -c pip install -r req.txt # buildkit"),
            "RUN pip install -r req.txt"
        );
        assert_eq!(clean_step("COPY . /app # buildkit"), "COPY . /app");
        assert_eq!(clean_step("Nydus Converter"), "Nydus Converter");
    }
}
