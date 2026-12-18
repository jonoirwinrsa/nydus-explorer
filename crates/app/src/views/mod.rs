pub mod blobs;
pub mod dedup;
pub mod details;
pub mod files;
pub mod prefetch;

use egui::{RichText, Ui};

pub fn col_header(ui: &mut Ui, title: &str, text: &str) {
    crate::help::explained_label(ui, RichText::new(title).strong(), text);
}

pub fn col_header_right(ui: &mut Ui, title: &str, text: &str) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(8.0);
        crate::help::explained_label(ui, RichText::new(title).strong(), text);
    });
}

pub fn empty_state(ui: &mut Ui, title: &str, body: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).size(18.0).strong());
        ui.add_space(6.0);
        ui.label(RichText::new(body).color(crate::theme::TEXT_DIM));
    });
}
