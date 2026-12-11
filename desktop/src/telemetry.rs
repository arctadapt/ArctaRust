//! Experimental local read-only telemetry provider.
use arctarust::monitor::{Snapshot, ProcessSample, TelemetryProvider, MAX_PROCESSES};
use std::{io, time::{Instant, SystemTime}};
use sysinfo::{System, MINIMUM_CPU_UPDATE_INTERVAL, ProcessRefreshKind, ProcessesToUpdate};

pub struct Provider {
    system: Option<System>,
    previous: Option<Instant>,
}
impl Provider {
    pub fn new() -> Self { Self { system: None, previous: None } }
}
impl TelemetryProvider for Provider {
    fn snapshot(&mut self) -> io::Result<Snapshot> {
        if self.system.is_none() {
            self.system = Some(System::new().map_err(|e| io::Error::other(e.to_string()))?);
        }
        let system = self.system.as_mut().ok_or_else(|| io::Error::other("System unavailable"))?;
        let now = Instant::now();
        let ready = self.previous.is_some_and(|t| now.duration_since(t) >= MINIMUM_CPU_UPDATE_INTERVAL);
        let refresh = self.previous.is_none() || ready;
        let cpu = if refresh {
            system.refresh_cpu_usage();
            self.previous = Some(now);
            ready.then(|| system.global_cpu_usage())
        } else { None };
        system.refresh_memory();
        let total = system.total_memory();
        if refresh {
            system.refresh_processes_specifics(ProcessesToUpdate::All, true,
                ProcessRefreshKind::nothing().with_cpu().with_memory());
        }
        let logical = system.cpus().len();
        let mut processes: Vec<_> = system.processes().iter().map(|(pid,p)| ProcessSample {
            pid: pid.as_u32(), name: p.name().to_string_lossy().into_owned(),
            cpu_percent: (ready && logical > 0).then(|| p.cpu_usage() / logical as f32),
            working_set_bytes: Some(p.memory()),
        }).collect();
        processes.sort_by(|a,b| b.working_set_bytes.cmp(&a.working_set_bytes).then_with(|| a.pid.cmp(&b.pid)));
        processes.truncate(MAX_PROCESSES);
        Ok(Snapshot {
            captured_at: SystemTime::now(), cpu_percent: cpu,
            memory_total_bytes: (total > 0).then_some(total),
            memory_used_bytes: (total > 0).then(|| system.used_memory()),
            uptime_seconds: System::uptime().ok(),
            gpu_busiest_engine_percent: None,
            disk_read_bytes_sec: None, disk_write_bytes_sec: None,
            network_rx_bytes_sec: None, network_tx_bytes_sec: None,
            processes,
        })
    }
}
