#![forbid(unsafe_code)]
// Experimental desktop frontend. Not included in the portable QA package.
mod telemetry;
mod storage;
mod monitor_view;
mod theme;
mod dock;
mod file_views;

use arctarust::{
    monitor::{Snapshot, TelemetryProvider},
    preferences::{Accent, DockPosition, Theme},
    workspace::{Page, Workspace},
};
use eframe::egui;
use std::{io, path::PathBuf, thread::{self, JoinHandle}, time::{Duration, Instant}};
use telemetry::Provider;

type SampleJob = JoinHandle<(Provider, io::Result<Snapshot>)>;
struct Desktop {
    workspace: Workspace,
    root: String,
    query: String,
    extension: String,
    status: String,
    provider: Option<Provider>,
    sample: Option<SampleJob>,
    next_sample: Instant,
    preferences_path: Option<PathBuf>,
    preferences_status: String,
    dock: dock::DockState,
}
impl Default for Desktop {
    fn default() -> Self {
        let mut workspace = Workspace::default();
        let (preferences_path, preferences_status) = match storage::path() {
            Ok(path) => {
                let status = match storage::load(&path) {
                    Ok(p) => { workspace.preferences = p; "Local preferences loaded.".into() }
                    Err(e) => format!("Using defaults: {e}"),
                };
                (Some(path), status)
            }
            Err(e) => (None, format!("Preferences unavailable: {e}")),
        };
        Self {
            workspace, preferences_path, preferences_status,
            dock: dock::DockState::default(), root: String::new(), query: String::new(),
            extension: String::new(), status: "Choose a local folder to begin.".into(),
            provider: Some(Provider::new()), sample: None, next_sample: Instant::now(),
        }
    }
}
impl Desktop {
    fn report(&mut self, result: io::Result<()>) {
        self.status = match result { Ok(()) => "Working…".into(), Err(e) => e.to_string() };
    }
    fn poll(&mut self) {
        for result in [self.workspace.poll_navigation(), self.workspace.poll_search()] {
            match result {
                Ok(true) => self.status = "Operation finished.".into(),
                Ok(false) => {},
                Err(e) => self.status = e.to_string(),
            }
        }
        if self.sample.as_ref().is_some_and(|job| job.is_finished()) {
            if let Some(job) = self.sample.take() {
                match job.join() {
                    Ok((provider, result)) => {
                        self.provider = Some(provider);
                        match result {
                            Ok(snapshot) => self.workspace.monitor.update(snapshot),
                            Err(e) => self.status = format!("Telemetry: {e}"),
                        }
                    }
                    Err(_) => {
                        self.provider = Some(Provider::new());
                        self.status = "Telemetry worker failed.".into();
                    }
                }
                self.next_sample = Instant::now() + Duration::from_secs(3);
            }
        }
        if self.workspace.page == Page::Monitor && self.sample.is_none() && Instant::now() >= self.next_sample {
            if let Some(mut provider) = self.provider.take() {
                self.sample = Some(thread::spawn(move || {
                    let snapshot = provider.snapshot();
                    (provider, snapshot)
                }));
            }
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Preferences");
        ui.label("Preferences are local to this native preview. Save explicitly to apply after restart.");
        let p = &mut self.workspace.preferences;
        ui.horizontal(|ui| {
            for theme in [Theme::Dark, Theme::Light, Theme::System] {
                ui.selectable_value(&mut p.theme, theme, theme.to_string());
            }
        });
        ui.horizontal(|ui| {
            for accent in [Accent::Blue, Accent::Teal, Accent::Purple, Accent::Rose] {
                ui.selectable_value(&mut p.accent, accent, accent.to_string());
            }
        });
        ui.horizontal(|ui| {
            for position in [DockPosition::Top, DockPosition::Bottom] {
                ui.selectable_value(&mut p.dock_position, position, position.to_string());
            }
        });
        let mut opacity = p.dock_opacity();
        if ui.add(egui::Slider::new(&mut opacity, 65..=100).text("Dock opacity")).changed() { let _ = p.set_dock_opacity(opacity); }
        let mut width = p.dock_width();
        if ui.add(egui::Slider::new(&mut width, 510..=720).text("Dock width")).changed() { let _ = p.set_dock_width(width); }
        ui.checkbox(&mut p.dock_compact, "Start dock collapsed");
        if ui.button("Reset defaults").clicked() {
            p.reset();
            self.preferences_status = "Defaults restored in memory; save to keep them.".into();
        }
        if ui.add_enabled(self.preferences_path.is_some(), egui::Button::new("Save preferences")).clicked() {
            if let Some(path) = &self.preferences_path {
                self.preferences_status = match storage::save(path, *p) {
                    Ok(()) => "Preferences saved.".into(),
                    Err(e) => format!("Save failed: {e}"),
                };
            }
        }
        ui.label(&self.preferences_status);
        ui.label("Dock settings apply to the optional companion viewport. Opacity controls tint, not window transparency.");
    }
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        theme::apply(ui, self.workspace.preferences);
        ui.heading("ArctaRust");
        ui.label("Native desktop preview — not for production");
        ui.horizontal_wrapped(|ui| {
            for (page, label) in [(Page::Explorer,"Explorer"), (Page::Search,"Search"), (Page::Monitor,"Monitor"), (Page::Dock,"Dock"), (Page::Settings,"Settings")] {
                ui.selectable_value(&mut self.workspace.page, page, label);
            }
        });
        ui.separator();
        if self.workspace.busy() && ui.button("Cancel pending work").clicked() {
            self.workspace.cancel_search();
            self.workspace.cancel_navigation();
            self.status = "Cancellation requested.".into();
        }
        ui.label(&self.status);
        match self.workspace.page {
            Page::Explorer => self.explorer(ui),
            Page::Search => self.search(ui),
            Page::Monitor => monitor_view::render(ui, &self.workspace.monitor),
            Page::Dock => {
                ui.heading("Companion Dock");
                ui.label("Optional companion window. Windows taskbar remains unchanged.");
                if ui.button(if self.dock.open { "Close dock" } else { "Open dock" }).clicked() {
                    if self.dock.open { self.dock.open = false; }
                    else { self.dock.open(self.workspace.preferences); }
                }
                ui.label("Position is relative to the workspace; opacity adjusts panel tint.");
            }
            Page::Settings => self.settings(ui),
        }
        if let Some(page) = self.dock.render(ui.ctx(), self.workspace.preferences) {
            self.workspace.page = page;
            ui.ctx().request_repaint();
        }
        if self.workspace.busy() || self.sample.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else if self.workspace.page == Page::Monitor {
            ui.ctx().request_repaint_after(self.next_sample.saturating_duration_since(Instant::now()));
        }
    }
}
fn main() -> eframe::Result {
    let mut app = Desktop::default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1024.0, 680.0]).with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };
    eframe::run_ui_native("ArctaRust Desktop Preview", options, move |ui, _frame| app.ui(ui))
}
