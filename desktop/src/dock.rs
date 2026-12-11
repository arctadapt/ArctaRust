//! Optional companion viewport; never replaces or modifies Windows taskbar.
use arctarust::{preferences::{DockPosition, Preferences}, workspace::Page};
use eframe::egui;

#[derive(Default)]
pub struct DockState {
    pub open: bool,
    compact: bool,
}
impl DockState {
    pub fn open(&mut self, preferences: Preferences) {
        self.compact = preferences.dock_compact;
        self.open = true;
    }
    pub fn render(&mut self, ctx: &egui::Context, p: Preferences) -> Option<Page> {
        if !self.open { return None; }
        let width = f32::from(p.dock_width());
        let height = if self.compact { 64.0 } else { 120.0 };
        let mut builder = egui::ViewportBuilder::default()
            .with_title("ArctaRust Dock")
            .with_inner_size([width, height])
            .with_resizable(false)
            .with_taskbar(true);
        // Position relative to the parent window, not the OS taskbar or monitor work area.
        if let Some(parent) = ctx.input(|i| i.viewport().outer_rect) {
            let x = parent.center().x - width / 2.0;
            let y = match p.dock_position {
                DockPosition::Top => parent.top() + 24.0,
                DockPosition::Bottom => (parent.bottom() - height - 56.0).max(parent.top()),
            };
            builder = builder.with_position([x,y]);
        }
        let mut selected = None;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("arcta-dock"), builder, |ui, _class| {
            if ui.ctx().input(|i| i.viewport().close_requested()) { self.open = false; return; }
            super::theme::apply(ui,p);
            ui.horizontal(|ui| {
                ui.strong("ArctaRust");
                if ui.button(if self.compact { "Expand" } else { "Collapse" }).clicked() { self.compact = !self.compact; }
                if ui.button("Close").clicked() { self.open = false; }
            });
            if !self.compact {
                // Opacity preference controls the tint only, not OS window transparency.
                let base = ui.visuals().panel_fill;
                let alpha = f32::from(p.dock_opacity()) / 100.0;
                let tint = super::theme::accent(p.accent).gamma_multiply(1.0-alpha);
                let fill = egui::Color32::from_rgb(base.r().saturating_add(tint.r()),base.g().saturating_add(tint.g()),base.b().saturating_add(tint.b()));
                egui::Frame::group(ui.style()).fill(fill).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (page,label) in [(Page::Explorer,"Files"),(Page::Search,"Search"),(Page::Monitor,"Monitor"),(Page::Settings,"Settings")] {
                            if ui.button(label).clicked() { selected = Some(page); }
                        }
                    });
                });
            }
        });
        selected
    }
}
