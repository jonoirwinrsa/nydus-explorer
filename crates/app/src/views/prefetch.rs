use egui::{Sense, Ui};
use egui_extras::{Column, TableBuilder};

use super::empty_state;
use crate::data::Loaded;
use crate::logic;
use crate::nav::Nav;

pub fn show(ui: &mut Ui, loaded: &Loaded, nav: &mut Nav) {
    use crate::help::prefetch as h;
    let list = &loaded.image.prefetch;
    ui.add_space(4.0);
    ui.add_space(4.0);
    ui.add_space(6.0);
    if list.is_empty() {
        empty_state(ui, "No prefetch table", h::EMPTY);
        return;
    }
    ui.label(format!(
        "{} files, {} in prefetch order",
        logic::format_count(list.len() as u64),
        logic::format_bytes(loaded.analysis.prefetch_bytes)
    ));
    ui.add_space(4.0);
    let mut clicked = None;
    let avail_h = ui.available_height();
    TableBuilder::new(ui)
        .id_salt("prefetch_table")
        .striped(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .sense(Sense::click())
        .max_scroll_height(avail_h)
        .column(Column::exact(60.0))
        .column(Column::remainder().clip(true))
        .column(Column::exact(100.0))
        .header(22.0, |mut h| {
            for t in ["#", "Path", "Size"] {
                h.col(|ui| {
                    ui.strong(t);
                });
            }
        })
        .body(|body| {
            body.rows(22.0, list.len(), |mut row| {
                let i = row.index();
                let id = list[i];
                row.set_selected(nav.selected == Some(id));
                row.col(|ui| {
                    ui.weak((i + 1).to_string());
                });
                row.col(|ui| {
                    ui.label(loaded.image.path_of(id));
                });
                row.col(|ui| {
                    ui.label(logic::format_bytes(loaded.size(id)));
                });
                if row
                    .response()
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    clicked = Some(id);
                }
            });
        });
    if let Some(id) = clicked {
        nav.selected = Some(id);
    }
}
