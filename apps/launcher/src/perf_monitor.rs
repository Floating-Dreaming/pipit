use std::collections::{HashMap, VecDeque};
use std::time::Instant;

use pipit_ui::{PerfMonitorSnapshot, PerfPluginRowItem};

use crate::windows_metrics::{self, ProcessSample};

const MAX_QUERY_SAMPLES: usize = 128;
const CIRCUIT_BREAKER_THRESHOLD: u32 = 5;

#[derive(Clone, Debug, Default)]
struct PluginTelemetry {
    calls: u64,
    failures: u64,
    consecutive_failures: u32,
    total_us: u64,
    last_us: u64,
    tripped: bool,
}

pub struct PerfMonitor {
    started_at: Instant,
    query_samples_us: VecDeque<u64>,
    total_queries: u64,
    last_cpu_sample: Option<(Instant, u64)>,
    last_cpu_percent: f32,
    logical_cpus: usize,
    plugins: HashMap<String, PluginTelemetry>,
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
            plugins: HashMap::new(),
        }
    }

    pub fn record_query(&mut self, duration_us: u64) {
        self.total_queries = self.total_queries.saturating_add(1);
        if self.query_samples_us.len() >= MAX_QUERY_SAMPLES {
            self.query_samples_us.pop_front();
        }
        self.query_samples_us.push_back(duration_us);
    }

    pub fn record_plugin_call(&mut self, plugin_id: &str, duration_us: u64, ok: bool) {
        let entry = self.plugins.entry(plugin_id.to_owned()).or_default();
        entry.calls = entry.calls.saturating_add(1);
        entry.last_us = duration_us;
        entry.total_us = entry.total_us.saturating_add(duration_us);
        if ok {
            entry.consecutive_failures = 0;
        } else {
            entry.failures = entry.failures.saturating_add(1);
            entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
            if entry.consecutive_failures >= CIRCUIT_BREAKER_THRESHOLD {
                entry.tripped = true;
            }
        }
    }

    pub fn is_plugin_tripped(&self, plugin_id: &str) -> bool {
        self.plugins.get(plugin_id).is_some_and(|t| t.tripped)
    }

    pub fn reset_plugin_breaker(&mut self, plugin_id: &str) {
        if let Some(entry) = self.plugins.get_mut(plugin_id) {
            entry.consecutive_failures = 0;
            entry.tripped = false;
        }
    }

    pub fn reset_stats(&mut self) {
        self.query_samples_us.clear();
        self.total_queries = 0;
        self.plugins.clear();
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
        plugin_meta: &[(String, String, String, bool)],
    ) -> PerfMonitorSnapshot {
        let sample = windows_metrics::sample_current_process().ok();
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
        let handles = windows_metrics::current_process_handle_count();
        let uptime_secs = self.started_at.elapsed().as_secs();
        let (query_last_us, query_avg_us, query_p95_us) = self.query_stats();

        let mut plugin_rows = plugin_meta
            .iter()
            .map(|(id, name, kind, enabled)| {
                let t = self.plugins.get(id).cloned().unwrap_or_default();
                let avg_ms = t
                    .total_us
                    .checked_div(t.calls)
                    .map_or(0.0, |v| v as f32 / 1000.0);
                let status = if t.tripped {
                    "已熔断".to_owned()
                } else if !enabled {
                    "已停用".to_owned()
                } else {
                    "正常".to_owned()
                };
                PerfPluginRowItem {
                    id: id.clone(),
                    name: name.clone(),
                    kind: kind.clone(),
                    calls: t.calls,
                    failures: t.failures,
                    avg_ms,
                    total_ms: t.total_us as f32 / 1000.0,
                    last_ms: t.last_us as f32 / 1000.0,
                    status,
                    tripped: t.tripped,
                }
            })
            .collect::<Vec<_>>();
        // 按累计耗时降序：占用大的排前面，一眼看出谁最慢。
        // 只按 calls 排会漏掉「调用少但每次很慢」的情况。
        plugin_rows.sort_by(|left, right| {
            right
                .total_ms
                .total_cmp(&left.total_ms)
                .then(right.calls.cmp(&left.calls))
                .then(left.id.cmp(&right.id))
        });

        PerfMonitorSnapshot {
            private_ws_mb: private_mb,
            working_set_mb: ws_mb,
            private_commit_mb: commit_mb,
            tree_ws_mb: ws_mb,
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
            plugins: plugin_rows,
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

    #[test]
    fn trips_and_resets_plugin_circuit_breaker() {
        let mut perf = PerfMonitor::new();
        for _ in 0..4 {
            perf.record_plugin_call("com.test.p", 500, false);
            assert!(!perf.is_plugin_tripped("com.test.p"));
        }
        perf.record_plugin_call("com.test.p", 500, false);
        assert!(perf.is_plugin_tripped("com.test.p"));
        perf.reset_plugin_breaker("com.test.p");
        assert!(!perf.is_plugin_tripped("com.test.p"));
    }
}
