//! Experimental local read-only telemetry provider.
use arctarust::monitor::{Snapshot, ProcessSample, TelemetryProvider, MAX_PROCESSES};
use std::{io, time::{Instant, SystemTime}};
use sysinfo::{System, MINIMUM_CPU_UPDATE_INTERVAL, ProcessRefreshKind, ProcessesToUpdate, Disks, DiskRefreshKind, Networks};
use std::collections::BTreeMap;
use std::time::Duration;

type Counters = BTreeMap<String, (u64,u64)>;
#[derive(Default)]
struct RateTracker { previous: Option<(Instant, Counters)> }
impl RateTracker {
    fn sample(&mut self, now: Instant, current: Counters) -> (Option<u64>, Option<u64>) {
        let old = self.previous.replace((now, current));
        let Some((then, prior)) = old else { return (None,None); };
        let Some((_, current)) = &self.previous else { return (None,None); };
        let elapsed = now.saturating_duration_since(then);
        if elapsed < Duration::from_millis(100) || current.is_empty() || current.len() != prior.len() { return (None,None); }
        let mut totals = (0u64,0u64);
        for (key, &(a,b)) in current {
            let Some(&(x,y)) = prior.get(key) else { return (None,None); };
            let Some(da) = a.checked_sub(x) else { return (None,None); };
            let Some(db) = b.checked_sub(y) else { return (None,None); };
            totals.0 = totals.0.saturating_add(da);
            totals.1 = totals.1.saturating_add(db);
        }
        (Some((totals.0 as f64 / elapsed.as_secs_f64()) as u64), Some((totals.1 as f64 / elapsed.as_secs_f64()) as u64))
    }
}

pub struct Provider {
    system: Option<System>,
    previous: Option<Instant>,
    disks: Option<Disks>,
    networks: Option<Networks>,
    disk_rates: RateTracker,
    network_rates: RateTracker,
}
impl Provider {
    pub fn new() -> Self { Self { system: None, previous: None, disks: None, networks: None, disk_rates: RateTracker::default(), network_rates: RateTracker::default() } }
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
        // Rate counters are compared by identity and actual elapsed time, not a fixed interval.
        // Duplicate mount aliases and unknown IDs are excluded from the disk aggregate.
        let disk_kind = DiskRefreshKind::nothing().with_io_usage();
        if self.disks.is_none() { self.disks = Disks::new().ok(); }
        let mut disk_counts = Counters::new();
        if let Some(disks) = &mut self.disks {
            disks.refresh_specifics(true, disk_kind);
            for disk in disks.iter() {
                if let Some(id) = disk.id() {
                    let u = disk.usage();
                    // A provider returning zero for both cumulative counters may lack I/O support.
                    if u.total_read_bytes != 0 || u.total_written_bytes != 0 {
                        disk_counts.entry(id.to_string()).or_insert((u.total_read_bytes, u.total_written_bytes));
                    }
                }
            }
        }
        let (disk_read, disk_write) = self.disk_rates.sample(Instant::now(), disk_counts);
        if self.networks.is_none() { self.networks = Networks::new().ok(); }
        let mut network_counts = Counters::new();
        if let Some(networks) = &mut self.networks {
            networks.refresh(true);
            for (name, data) in networks.iter() {
                network_counts.insert(name.display().to_string(), (data.total_received(), data.total_transmitted()));
            }
        }
        let (rx, tx) = self.network_rates.sample(Instant::now(), network_counts);
        Ok(Snapshot {
            captured_at: SystemTime::now(), cpu_percent: cpu,
            memory_total_bytes: (total > 0).then_some(total),
            memory_used_bytes: (total > 0).then(|| system.used_memory()),
            uptime_seconds: System::uptime().ok(),
            gpu_busiest_engine_percent: None,
            disk_read_bytes_sec: disk_read, disk_write_bytes_sec: disk_write,
            network_rx_bytes_sec: rx, network_tx_bytes_sec: tx,
            processes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_requires_two_stable_samples() {
        let mut r = RateTracker::default();
        let start = Instant::now();
        assert_eq!(r.sample(start, Counters::from([("a".into(), (100,200))])), (None,None));
        assert_eq!(r.sample(start + Duration::from_secs(2), Counters::from([("a".into(), (300,600))])), (Some(100),Some(200)));
        assert_eq!(r.sample(start + Duration::from_secs(4), Counters::from([("a".into(), (1,2))])), (None,None));
        assert_eq!(r.sample(start + Duration::from_secs(6), Counters::from([("b".into(), (100,200))])), (None,None));
    }
}
