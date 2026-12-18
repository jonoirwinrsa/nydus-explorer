use egui::{Frame, Margin, RichText, Ui};

use crate::content;
use crate::data::Loaded;
use crate::nav::Nav;
use crate::theme;
use crate::views::details;

const TOGGLE_ID: &str = "details-toggle";

pub fn toggle_shortcut(ctx: &egui::Context, open: &mut bool) {
    if !ctx.egui_wants_keyboard_input()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::I))
    {
        *open = !*open;
    }
}

fn toggle_button(ui: &mut Ui, open: bool) -> bool {
    let (glyph, hint) = if open {
        ("›", "Hide details (⌘I)")
    } else {
        ("‹", "Show details (⌘I)")
    };
    ui.push_id(TOGGLE_ID, |ui| {
        ui.add(egui::Button::new(RichText::new(glyph).size(15.0).strong()).small())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(hint)
            .clicked()
    })
    .inner
}

pub fn side_panel(
    ui: &mut Ui,
    open: &mut bool,
    loaded: &Loaded,
    nav: &mut Nav,
    content: &mut content::State,
) -> bool {
    if !*open {
        egui::Panel::right("details-strip")
            .exact_size(22.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(Margin::symmetric(2, 6)),
            )
            .show(ui, |ui| {
                if toggle_button(ui, false) {
                    *open = true;
                }
            });
        return false;
    }
    let mut show_in_treemap = false;
    egui::Panel::right("details")
        .default_size(360.0)
        .min_size(280.0)
        .resizable(true)
        .show(ui, |ui| {
            if toggle_button(ui, true) {
                *open = false;
            }
            show_in_treemap = details::show(ui, loaded, nav, content);
        });
    show_in_treemap
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style;
    use egui_kittest::kittest::Queryable;

    struct S {
        open: bool,
        loaded: Loaded,
        nav: Nav,
        content: content::State,
    }

    fn harness() -> egui_kittest::Harness<'static, S> {
        let s = S {
            open: true,
            loaded: crate::demo::loaded(),
            nav: Nav::default(),
            content: content::State::default(),
        };
        egui_kittest::Harness::new_ui_state(
            |ui, s: &mut S| {
                style::apply(ui.ctx());
                toggle_shortcut(&ui.ctx().clone(), &mut s.open);
                side_panel(ui, &mut s.open, &s.loaded, &mut s.nav, &mut s.content);
            },
            s,
        )
    }

    #[test]
    fn details_panel_collapses_and_reopens() {
        let mut h = harness();
        h.run();
        h.get_by_label("Select a file or directory to see details");
        h.get_by_label("›").click();
        h.run();
        assert!(h
            .query_by_label("Select a file or directory to see details")
            .is_none());
        assert!(!h.state().open);
        h.get_by_label("‹");
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::I);
        h.run();
        assert!(h.state().open);
        h.get_by_label("Select a file or directory to see details");
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::I);
        h.run();
        assert!(!h.state().open);
        h.get_by_label("‹").click();
        h.run();
        assert!(h.state().open);
    }
}
