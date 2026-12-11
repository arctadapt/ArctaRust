//! Shared native theme tokens. No OS theme changes.
use arctarust::preferences::{Accent, Preferences, Theme};
use eframe::egui::{self, Color32};

pub fn accent(value: Accent) -> Color32 {
    match value {
        Accent::Blue => Color32::from_rgb(59,120,199),
        Accent::Teal => Color32::from_rgb(22,132,119),
        Accent::Purple => Color32::from_rgb(121,86,200),
        Accent::Rose => Color32::from_rgb(185,78,119),
    }
}
pub fn apply(ui: &mut egui::Ui, preferences: Preferences) {
    let color = accent(preferences.accent);
    let ctx = ui.ctx().clone();
    match preferences.theme {
        Theme::Dark => ctx.set_theme(egui::Theme::Dark),
        Theme::Light => ctx.set_theme(egui::Theme::Light),
        Theme::System => ctx.set_theme(egui::ThemePreference::System),
    }
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.visuals.selection.bg_fill = color;
        style.visuals.selection.stroke.color = Color32::WHITE;
    });
    let style = ui.style_mut();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.visuals.selection.bg_fill = color;
    style.visuals.selection.stroke.color = Color32::WHITE;
}
