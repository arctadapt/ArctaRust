//! Read-only telemetry presentation.
use arctarust::monitor::MonitorState;
use eframe::egui;

pub fn render(ui: &mut egui::Ui, state: &MonitorState) {
        ui.heading("System Monitor");
        ui.label("Read-only local performance metrics. Unsupported counters are shown as N/A.");
        if let Some(s) = state.latest() {
            for (name, value) in [("CPU", s.cpu_percent), ("Memory", s.memory_percent())] {
                ui.label(name);
                if let Some(p) = value {
                    ui.add(egui::ProgressBar::new(p / 100.0).text(format!("{p:.1}%")));
                } else { ui.label("N/A"); }
            }
            if let Some(seconds) = s.uptime_seconds { ui.label(format!("Uptime: {} min", seconds / 60)); }
            ui.label(format!("History: {} samples", state.history().len()));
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
