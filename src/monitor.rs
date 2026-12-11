//! UI-independent telemetry contract; providers must only read local metrics.
use std::{io, time::SystemTime};
pub const MAX_PROCESSES: usize = 100;
pub const MAX_HISTORY: usize = 60;

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessSample {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: Option<f32>,
    pub working_set_bytes: Option<u64>,
}
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub captured_at: SystemTime,
    pub cpu_percent: Option<f32>,
    pub memory_total_bytes: Option<u64>,
    pub memory_used_bytes: Option<u64>,
    pub gpu_busiest_engine_percent: Option<f32>,
    pub disk_read_bytes_sec: Option<u64>,
    pub disk_write_bytes_sec: Option<u64>,
    pub network_rx_bytes_sec: Option<u64>,
    pub network_tx_bytes_sec: Option<u64>,
    pub uptime_seconds: Option<u64>,
    pub processes: Vec<ProcessSample>,
}
fn percent(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite() && (0.0..=100.0).contains(v))
}
impl Snapshot {
    pub fn memory_percent(&self) -> Option<f32> {
        let total = self.memory_total_bytes?;
        let used = self.memory_used_bytes?;
        if total == 0 || used > total { return None; }
        Some((100.0 * used as f64 / total as f64) as f32)
    }
    pub fn normalize(&mut self) {
        self.cpu_percent = percent(self.cpu_percent);
        self.gpu_busiest_engine_percent = percent(self.gpu_busiest_engine_percent);
        if self.memory_percent().is_none() { self.memory_used_bytes = None; }
        for process in &mut self.processes {
            process.cpu_percent = percent(process.cpu_percent);
            process.name = process.name.chars().filter(|c| !c.is_control()).take(256).collect();
        }
        self.processes.sort_by(|a,b| b.working_set_bytes.cmp(&a.working_set_bytes).then_with(|| a.pid.cmp(&b.pid)));
        self.processes.truncate(MAX_PROCESSES);
    }
}
pub trait TelemetryProvider: Send {
    fn snapshot(&mut self) -> io::Result<Snapshot>;
}
#[derive(Debug, Clone, Copy)]
pub struct HistorySample {
    pub captured_at: SystemTime,
    pub cpu_percent: Option<f32>,
    pub memory_percent: Option<f32>,
}
#[derive(Default)]
pub struct MonitorState {
    latest: Option<Snapshot>,
    history: std::collections::VecDeque<HistorySample>,
}
impl MonitorState {
    pub fn latest(&self) -> Option<&Snapshot> { self.latest.as_ref() }
    pub fn history(&self) -> &std::collections::VecDeque<HistorySample> { &self.history }
    pub fn update(&mut self, mut snapshot: Snapshot) {
        snapshot.normalize();
        if self.history.len() >= MAX_HISTORY { self.history.pop_front(); }
        self.history.push_back(HistorySample { captured_at: snapshot.captured_at, cpu_percent: snapshot.cpu_percent, memory_percent: snapshot.memory_percent() });
        self.latest = Some(snapshot);
    }
    pub fn clear(&mut self) { self.latest = None; self.history.clear(); }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Snapshot {
        Snapshot {
            captured_at: SystemTime::UNIX_EPOCH, cpu_percent: Some(12.5),
            memory_total_bytes: Some(1000), memory_used_bytes: Some(500),
            gpu_busiest_engine_percent: None, disk_read_bytes_sec: None, disk_write_bytes_sec: None,
            network_rx_bytes_sec: None, network_tx_bytes_sec: None, uptime_seconds: None,
            processes: Vec::new(),
        }
    }
    #[test]
    fn invalid_metrics_remain_unavailable() {
        let mut s = sample();
        s.cpu_percent = Some(f32::NAN);
        s.memory_used_bytes = Some(1001);
        s.normalize();
        assert_eq!(s.cpu_percent, None);
        assert_eq!(s.memory_percent(), None);
        assert_eq!(s.gpu_busiest_engine_percent, None);
    }
    #[test]
    fn history_and_process_limits() {
        let mut state = MonitorState::default();
        for _ in 0..70 { state.update(sample()); }
        assert_eq!(state.history().len(), MAX_HISTORY);
        assert_eq!(state.latest().unwrap().memory_percent(), Some(50.0));
        let mut s = sample();
        s.processes = (0..150).map(|pid| ProcessSample { pid, name: "test".into(), cpu_percent: Some(1.0), working_set_bytes: Some(u64::from(pid)) }).collect();
        state.update(s);
        assert_eq!(state.latest().unwrap().processes.len(), MAX_PROCESSES);
        assert_eq!(state.latest().unwrap().processes[0].pid, 149);
        state.clear();
        assert!(state.latest().is_none());
    }
}
