use egui::{RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use super::empty_state;
use crate::data::Loaded;
use crate::logic;
use crate::nav::Nav;

const MAX_ROWS: usize = 1000;

pub fn show(ui: &mut Ui, loaded: &Loaded, nav: &mut Nav) {
    let d = &loaded.analysis.dedup;
    let saved = d.logical_bytes.saturating_sub(d.unique_bytes);
    let pct = if d.logical_bytes > 0 {
        100.0 * saved as f64 / d.logical_bytes as f64
    } else {
        0.0
    };
    use crate::help::dedup as h;
    ui.add_space(4.0);
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        stat(ui, "Logical", logic::format_bytes(d.logical_bytes), h::LOGICAL);
        stat(ui, "Unique", logic::format_bytes(d.unique_bytes), h::UNIQUE);
        stat(
            ui,
            "Saved",
            format!("{} ({pct:.1}%)", logic::format_bytes(saved)),
            h::SAVED,
        );
        stat(ui, "Chunk refs", logic::format_count(d.chunk_refs), h::REFS);
        stat(
            ui,
            "Unique chunks",
            logic::format_count(d.unique_chunks),
            h::UNIQUE_CHUNKS,
        );
    });
    ui.add_space(8.0);
    if d.shared.is_empty() {
        empty_state(
            ui,
            "No shared chunks",
            "No chunk is referenced by more than one file.",
        );
        return;
    }
    crate::help::heading(
        ui,
        &format!(
            "Top shared chunks (by bytes saved, first {})",
            d.shared.len().min(MAX_ROWS)
        ),
        h::TABLE,
    );
    ui.add_space(4.0);
    let n = d.shared.len().min(MAX_ROWS);
    let mut clicked = None;
    let avail_h = ui.available_height();
    TableBuilder::new(ui)
        .id_salt("dedup_table")
        .striped(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .sense(Sense::click())
        .max_scroll_height(avail_h)
        .column(Column::auto().at_least(110.0))
        .column(Column::auto().at_least(90.0))
        .column(Column::auto().at_least(60.0))
        .column(Column::auto().at_least(90.0))
        .column(Column::remainder().clip(true))
        .header(22.0, |mut hd| {
            for (t, text) in [
                ("Chunk", Some(h::CHUNK)),
                ("Size", Some(h::SIZE)),
                ("Refs", Some(h::CHUNK_REFS)),
                ("Saved", Some(h::CHUNK_SAVED)),
                ("Example paths", None),
            ] {
                hd.col(|ui| match text {
                    Some(text) => super::col_header(ui, t, text),
                    None => {
                        ui.strong(t);
                    }
                });
            }
        })
        .body(|body| {
            body.rows(22.0, n, |mut row| {
                let c = &d.shared[row.index()];
                row.set_selected(!c.nodes.is_empty() && nav.selected == c.nodes.first().copied());
                row.col(|ui| {
                    ui.monospace(logic::short_digest(&c.digest));
                });
                row.col(|ui| {
                    ui.label(logic::format_bytes(c.uncompressed_size as u64));
                });
                row.col(|ui| {
                    ui.label(c.refs.to_string());
                });
                row.col(|ui| {
                    ui.label(logic::format_bytes(
                        c.uncompressed_size as u64 * (c.refs as u64).saturating_sub(1),
                    ));
                });
                row.col(|ui| {
                    let paths: Vec<String> =
                        c.nodes.iter().take(2).map(|&i| loaded.image.path_of(i)).collect();
                    let more = c.nodes.len().saturating_sub(2);
                    let mut s = paths.join(", ");
                    if more > 0 {
                        s.push_str(&format!(" +{more}"));
                    }
                    ui.label(s);
                });
                if row
                    .response()
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    clicked = c.nodes.first().copied();
                }
            });
        });
    if let Some(id) = clicked {
        nav.selected = Some(id);
    }
}

fn stat(ui: &mut Ui, label: &str, value: String, text: &str) {
    let group = ui
        .group(|ui| {
            ui.vertical(|ui| {
                let key = ui.weak(label);
                crate::help::dotted_underline(ui, key.rect, false);
                ui.label(RichText::new(value).size(16.0).strong());
            });
        })
        .response;
    crate::help::explain(group, text);
}
