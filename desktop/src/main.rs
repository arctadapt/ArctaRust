#![forbid(unsafe_code)]
// Experimental desktop frontend. Not included in the portable QA package.
mod telemetry;
mod storage;

use arctarust::{
    explorer::Kind,
    monitor::{Snapshot, TelemetryProvider},
    preferences::{Accent, DockPosition, Theme},
    search::Filter,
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
            workspace, preferences_path, preferences_status, root: String::new(), query: String::new(),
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
    fn explorer(&mut self, ui: &mut egui::Ui) {
        ui.heading("File Explorer");
        ui.label("Read-only browsing within a selected directory.");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.root);
            if ui.add_enabled(!self.workspace.busy(), egui::Button::new("Select folder")).clicked() {
                let result = self.workspace.request_root(PathBuf::from(self.root.trim()));
                self.report(result);
            }
        });
        let mut navigate = None;
        if let Some(nav) = self.workspace.navigator() {
            ui.label(nav.current().to_string_lossy());
            if let Ok(relative) = nav.current().strip_prefix(nav.root()) {
                if let Some(parent) = relative.parent() {
                    if ui.add_enabled(!self.workspace.busy(), egui::Button::new("Up")).clicked() {
                        navigate = Some(parent.to_path_buf());
                    }
                }
            }
            if let Some(listing) = self.workspace.listing() {
                ui.label(format!("{} entries | {} skipped{}", listing.entries.len(), listing.skipped, if listing.limited { " | partial" } else { "" }));
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for entry in &listing.entries {
                        ui.horizontal(|ui| {
                            let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                            if entry.kind == Kind::Directory {
                                if ui.add_enabled(!self.workspace.busy(), egui::Button::new(name.as_ref())).clicked() {
                                    if let Ok(relative) = entry.path.strip_prefix(nav.root()) { navigate = Some(relative.to_path_buf()); }
                                }
                            } else {
                                ui.label(name.as_ref());
                            }
                            ui.label(format!("{:?}", entry.kind));
                            if let Some(bytes) = entry.bytes { ui.label(format!("{bytes} B")); }
                        });
                    }
                });
            }
        }
        if let Some(path) = navigate {
            let result = self.workspace.request_browse(path);
            self.report(result);
        }
    }
    fn search(&mut self, ui: &mut egui::Ui) {
        ui.heading("Search");
        ui.label("Search file metadata within the selected root.");
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut self.query);
            ui.label("Extension");
            ui.text_edit_singleline(&mut self.extension);
        });
        if ui.add_enabled(!self.workspace.busy(), egui::Button::new("Search")).clicked() {
            let filter = Filter { name: self.query.clone(), ext: (!self.extension.trim().is_empty()).then(|| self.extension.trim().to_owned()), ..Default::default() };
            let result = self.workspace.start_search(filter);
            self.report(result);
        }
        if let Some(results) = self.workspace.results() {
            ui.label(format!("{} results | {} examined | {} skipped{}", results.records.len(), results.examined, results.skipped, if results.limited || results.cancelled || results.timed_out { " | partial" } else { "" }));
            egui::ScrollArea::vertical().show(ui, |ui| {
                for record in &results.records {
                    ui.label(format!("{} · {} B", record.relative.display(), record.bytes));
                }
            });
        }
    }
    fn monitor(&self, ui: &mut egui::Ui) {
        ui.heading("System Monitor");
        ui.label("Read-only local performance metrics. Unsupported counters are shown as N/A.");
        if let Some(s) = self.workspace.monitor.latest() {
            for (name, value) in [("CPU", s.cpu_percent), ("Memory", s.memory_percent())] {
                ui.label(name);
                if let Some(p) = value {
                    ui.add(egui::ProgressBar::new(p / 100.0).text(format!("{p:.1}%")));
                } else { ui.label("N/A"); }
            }
            if let Some(seconds) = s.uptime_seconds { ui.label(format!("Uptime: {} min", seconds / 60)); }
            ui.label(format!("History: {} samples", self.workspace.monitor.history().len()));
            ui.separator();
            egui::Grid::new("io-metrics").show(ui, |ui| {
                for (name, rate) in [
                    ("Disk read (reported volumes)", s.disk_read_bytes_sec),
                    ("Disk write (reported volumes)", s.disk_write_bytes_sec),
                    ("Network receive", s.network_rx_bytes_sec),
                    ("Network transmit", s.network_tx_bytes_sec),
                ] {
                    ui.label(name);
                    ui.label(rate.map_or_else(|| "N/A".into(), |v| format!("{:.2} MiB/s", v as f64 / 1048576.0)));
                    ui.end_row();
                }
                ui.label("GPU");
                ui.label("N/A — provider pending");
                ui.end_row();
            });
            ui.separator();
            ui.heading("Processes · top 100 by memory");
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("process-grid").striped(true).show(ui, |ui| {
                    for title in ["Name", "PID", "CPU %", "Memory MiB"] { ui.strong(title); }
                    ui.end_row();
                    for p in &s.processes {
                        ui.label(&p.name);
                        ui.label(p.pid.to_string());
                        ui.label(p.cpu_percent.map_or_else(|| "N/A".into(), |v| format!("{v:.1}")));
                        ui.label(p.working_set_bytes.map_or_else(|| "N/A".into(), |v| format!("{:.1}", v as f64 / 1048576.0)));
                        ui.end_row();
                    }
                });
            });
        } else {
            ui.label("Collecting first sample…");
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
        ui.label("Dock and accent controls are not yet connected to native rendering.");
    }
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        match self.workspace.preferences.theme {
            Theme::Dark => ui.ctx().set_theme(egui::Theme::Dark),
            Theme::Light => ui.ctx().set_theme(egui::Theme::Light),
            Theme::System => ui.ctx().set_theme(egui::ThemePreference::System),
        }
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
            Page::Monitor => self.monitor(ui),
            Page::Dock => { ui.heading("Dock"); ui.label("Native dock is not implemented. Windows taskbar is unchanged."); }
            Page::Settings => self.settings(ui),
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
