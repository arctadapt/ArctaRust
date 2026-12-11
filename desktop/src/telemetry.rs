//! Experimental native telemetry adapter. No process controls or persistent collection.
use arctarust::monitor::{Snapshot, TelemetryProvider};
use std::{io, time::{Instant, SystemTime}};
use sysinfo::{System, MINIMUM_CPU_UPDATE_INTERVAL};

pub struct Provider {
    system: System,
    previous: Option<Instant>,
}
impl Provider {
    pub fn new() -> Self { Self { system: System::new(), previous: None } }
}
impl TelemetryProvider for Provider {
    fn snapshot(&mut self) -> io::Result<Snapshot> {
        let now = Instant::now();
        let cpu = if self.previous.is_none_or(|t| now.duration_since(t) >= MINIMUM_CPU_UPDATE_INTERVAL) {
            self.system.refresh_cpu_usage();
            let ready = self.previous.is_some();
            self.previous = Some(now);
            ready.then(|| self.system.global_cpu_usage())
        } else { None };
        self.system.refresh_memory();
        let total = self.system.total_memory();
        Ok(Snapshot {
            captured_at: SystemTime::now(),
            cpu_percent: cpu,
            memory_total_bytes: (total > 0).then_some(total),
            memory_used_bytes: (total > 0).then(|| self.system.used_memory()),
            uptime_seconds: Some(System::uptime()),
            gpu_busiest_engine_percent: None,
            disk_read_bytes_sec: None, disk_write_bytes_sec: None,
            network_rx_bytes_sec: None, network_tx_bytes_sec: None,
            processes: Vec::new(),
        })
    }
}
