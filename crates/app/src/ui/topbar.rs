use std::path::PathBuf;

use egui::{RichText, Ui};

use crate::help;
use crate::theme;

pub const PLATFORMS: [&str; 2] = ["linux/arm64", "linux/amd64"];

#[derive(Default)]
pub struct TopBar {
    pub reference: String,
    pub platform: usize,
    pub show_help: bool,
}

pub enum Action {
    Fetch,
    Open(PathBuf),
}

pub fn show(ui: &mut Ui, bar: &mut TopBar, running: Option<&str>) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Nydus Explorer")
                .strong()
                .size(16.0)
                .color(theme::ACCENT),
        );
        ui.add_space(12.0);
        let busy = running.is_some();
        let edit = ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut bar.reference)
                .hint_text("registry.example.com/org/image:tag")
                .desired_width(380.0),
        );
        if !edit.has_focus() {
            edit.clone().on_hover_ui(|ui| {
                ui.set_max_width(360.0);
                ui.label(help::topbar::REFERENCE);
            });
        }
        egui::ComboBox::from_id_salt("platform")
            .selected_text(PLATFORMS[bar.platform])
            .show_ui(ui, |ui| {
                for (i, p) in PLATFORMS.iter().enumerate() {
                    ui.selectable_value(&mut bar.platform, i, *p);
                }
            })
            .response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(help::topbar::PLATFORM);
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.add_enabled(!busy, egui::Button::new("Fetch")).clicked() || enter) && !busy {
            action = Some(Action::Fetch);
        }
        let open = ui
            .add_enabled(!busy, egui::Button::new("Open bootstrap…"))
            .on_hover_text(help::topbar::OPEN);
        if open.clicked() {
            if let Some(p) = rfd::FileDialog::new()
                .set_title("Open Nydus bootstrap")
                .pick_file()
            {
                action = Some(Action::Open(p));
            }
        }
        if let Some(status) = running {
            ui.spinner();
            ui.label(status);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.toggle_value(&mut bar.show_help, "? Help");
        });
    });
    action
}
