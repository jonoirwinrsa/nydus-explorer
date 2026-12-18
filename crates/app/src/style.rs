use egui::Stroke;

use crate::theme;

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = theme::BG;
    v.window_fill = theme::PANEL;
    v.window_stroke = Stroke::new(1.0, theme::BORDER);
    v.extreme_bg_color = theme::BG;
    v.faint_bg_color = theme::STRIPE;
    v.code_bg_color = theme::CARD;
    v.hyperlink_color = theme::ACCENT;
    v.warn_fg_color = theme::BRIGHT_YELLOW;
    v.error_fg_color = theme::WARN;
    v.selection.bg_fill = theme::SELECTION;
    v.selection.stroke = Stroke::new(1.0, theme::ACCENT);
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = theme::PANEL;
    w.noninteractive.weak_bg_fill = theme::PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, theme::BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, theme::TEXT);
    w.inactive.bg_fill = theme::CARD;
    w.inactive.weak_bg_fill = theme::CARD;
    w.inactive.bg_stroke = Stroke::new(1.0, theme::BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0, theme::TEXT);
    w.hovered.bg_fill = theme::HOVER;
    w.hovered.weak_bg_fill = theme::HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, theme::ACCENT);
    w.hovered.fg_stroke = Stroke::new(1.5, theme::WHITE);
    w.active.bg_fill = theme::PRESSED;
    w.active.weak_bg_fill = theme::PRESSED;
    w.active.bg_stroke = Stroke::new(1.0, theme::ACCENT);
    w.active.fg_stroke = Stroke::new(2.0, theme::WHITE);
    w.open.bg_fill = theme::PRESSED;
    w.open.weak_bg_fill = theme::PRESSED;
    w.open.bg_stroke = Stroke::new(1.0, theme::ACCENT);
    w.open.fg_stroke = Stroke::new(1.0, theme::WHITE);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.interaction.tooltip_delay = 0.25;
        s.interaction.show_tooltips_only_when_still = false;
    });
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 24.0;
    });
}
