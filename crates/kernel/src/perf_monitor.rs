use std::collections::VecDeque;
use std::time::Instant;

use pipit_protocol::PerfMonitorSnapshot;

use crate::host::{self, ProcessSample};

const MAX_QUERY_SAMPLES: usize = 128;

pub struct PerfMonitor {
    started_at: Instant,
    query_samples_us: VecDeque<u64>,
    total_queries: u64,
    last_cpu_sample: Option<(Instant, u64)>,
    last_cpu_percent: f32,
    logical_cpus: usize,
}

impl Default for PerfMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl PerfMonitor {
    pub fn new() -> Self {
        let logical_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .max(1);
        Self {
            started_at: Instant::now(),
            query_samples_us: VecDeque::with_capacity(MAX_QUERY_SAMPLES),
            total_queries: 0,
            last_cpu_sample: None,
            last_cpu_percent: 0.0,
            logical_cpus,
        }
    }

    pub fn record_query(&mut self, duration_us: u64) {
        self.total_queries = self.total_queries.saturating_add(1);
        if self.query_samples_us.len() >= MAX_QUERY_SAMPLES {
            self.query_samples_us.pop_front();
        }
        self.query_samples_us.push_back(duration_us);
    }

    pub fn reset_stats(&mut self) {
        self.query_samples_us.clear();
        self.total_queries = 0;
    }

    pub fn query_stats(&self) -> (u64, u64, u64) {
        if self.query_samples_us.is_empty() {
            return (0, 0, 0);
        }
        let last = *self.query_samples_us.back().unwrap_or(&0);
        let sum: u64 = self.query_samples_us.iter().copied().sum();
        let avg = sum / self.query_samples_us.len() as u64;
        let mut sorted: Vec<u64> = self.query_samples_us.iter().copied().collect();
        sorted.sort_unstable();
        let idx = ((sorted.len() as f64) * 0.95).ceil() as usize;
        let p95 = sorted[idx.saturating_sub(1).min(sorted.len() - 1)];
        (last, avg, p95)
    }

    fn update_cpu(&mut self, sample: ProcessSample) {
        let now = Instant::now();
        let cpu_100ns = sample
            .user_cpu_100ns
            .saturating_add(sample.kernel_cpu_100ns);
        if let Some((prev_at, prev_cpu)) = self.last_cpu_sample {
            let wall_100ns = now.saturating_duration_since(prev_at).as_nanos() as u64 / 100;
            if wall_100ns > 0 {
                let delta_cpu = cpu_100ns.saturating_sub(prev_cpu);
                let raw_pct =
                    (delta_cpu as f64 / (wall_100ns as f64 * self.logical_cpus as f64)) * 100.0;
                self.last_cpu_percent = raw_pct.clamp(0.0, 100.0) as f32;
            }
        }
        self.last_cpu_sample = Some((now, cpu_100ns));
    }

    pub fn capture_snapshot(
        &mut self,
        counts: (usize, usize, usize, usize, usize, usize),
    ) -> PerfMonitorSnapshot {
        let sample = host::host().process_sample().ok();
        let (private_mb, ws_mb, commit_mb) = if let Some(s) = sample {
            self.update_cpu(s);
            (
                bytes_to_mb(s.private_working_set_bytes),
                bytes_to_mb(s.working_set_bytes),
                bytes_to_mb(s.private_commit_bytes),
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        let handles = host::host().current_process_handle_count();
        let tree_bytes = host::host().process_tree_working_set_bytes();
        let tree_mb = if tree_bytes == 0 {
            ws_mb
        } else {
            bytes_to_mb(tree_bytes)
        };
        let uptime_secs = self.started_at.elapsed().as_secs();
        let (query_last_us, query_avg_us, query_p95_us) = self.query_stats();

        PerfMonitorSnapshot {
            private_ws_mb: private_mb,
            working_set_mb: ws_mb,
            private_commit_mb: commit_mb,
            tree_ws_mb: tree_mb,
            cpu_percent: self.last_cpu_percent,
            handles,
            uptime_text: format_uptime(uptime_secs),
            query_last_ms: query_last_us as f32 / 1000.0,
            query_avg_ms: query_avg_us as f32 / 1000.0,
            query_p95_ms: query_p95_us as f32 / 1000.0,
            total_queries: self.total_queries,
            apps_count: counts.0,
            files_count: counts.1,
            folders_count: counts.2,
            commands_count: counts.3,
            plugin_commands_count: counts.4,
            clipboard_count: counts.5,
        }
    }
}

fn bytes_to_mb(bytes: u64) -> f32 {
    bytes as f32 / (1024.0 * 1024.0)
}

fn format_uptime(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_p95_and_bounds_ring_buffer() {
        let mut perf = PerfMonitor::new();
        for i in 1..=200 {
            perf.record_query(i * 100);
        }
        assert_eq!(perf.total_queries, 200);
        assert_eq!(perf.query_samples_us.len(), MAX_QUERY_SAMPLES);
        let (last, avg, p95) = perf.query_stats();
        assert_eq!(last, 20_000);
        assert!(avg > 10_000 && avg < 20_000);
        assert!(p95 >= 19_000);
    }
}
