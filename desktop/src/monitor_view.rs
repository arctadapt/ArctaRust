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
            history_graph(ui, state);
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

fn history_graph(ui: &mut egui::Ui, state: &MonitorState) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 100.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, ui.visuals().faint_bg_color);
    for fraction in [0.25, 0.5, 0.75] {
        let y = rect.bottom() - rect.height() * fraction;
        painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], ui.visuals().widgets.noninteractive.bg_stroke);
    }
    let len = state.history().len();
    let stride = rect.width() / (arctarust::monitor::MAX_HISTORY - 1) as f32;
    for (cpu, color) in [(true, egui::Color32::from_rgb(72,142,227)), (false, egui::Color32::from_rgb(44,160,117))] {
        let mut previous = None;
        for (i, sample) in state.history().iter().enumerate() {
            let value = if cpu { sample.cpu_percent } else { sample.memory_percent };
            let Some(value) = value else { previous = None; continue; };
            let x = rect.right() - (len - 1 - i) as f32 * stride;
            let point = egui::pos2(x, rect.bottom() - rect.height() * value / 100.0);
            if let Some(from) = previous { painter.line_segment([from,point], egui::Stroke::new(2.0,color)); }
            previous = Some(point);
        }
    }
    ui.horizontal(|ui| {
        ui.colored_label(egui::Color32::from_rgb(72,142,227), "CPU");
        ui.colored_label(egui::Color32::from_rgb(44,160,117), "Memory");
        ui.label("0–100% · up to 60 samples");
    });
}
