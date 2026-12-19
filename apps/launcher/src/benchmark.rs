use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::windows_metrics::{ProcessSample, sample_current_process};

#[derive(Debug, Clone)]
struct MemoryRecord {
    sample_id: u32,
    phase: &'static str,
    at_unix_ms: u128,
    process: ProcessSample,
}

#[derive(Debug, Clone)]
pub struct QueryTiming {
    pub injection_to_callback_us: u64,
    pub callback_to_model_commit_us: u64,
    pub injection_to_model_commit_us: u64,
    pub injection_to_redraw_requested_us: u64,
    pub matched_rows: usize,
}

pub struct Recorder {
    output_dir: PathBuf,
    items: usize,
    target_samples: u32,
    idle_ms: u64,
    memory: Vec<MemoryRecord>,
    startup: Vec<(&'static str, u128, u64)>,
    queries: Vec<(u32, u128, QueryTiming)>,
}

impl Recorder {
    pub fn new(
        output_dir: &Path,
        items: usize,
        target_samples: u32,
        idle_ms: u64,
    ) -> io::Result<Self> {
        fs::create_dir_all(output_dir)?;
        Ok(Self {
            output_dir: output_dir.to_path_buf(),
            items,
            target_samples,
            idle_ms,
            memory: Vec::with_capacity(8),
            startup: Vec::with_capacity(8),
            queries: Vec::with_capacity(target_samples as usize),
        })
    }

    pub fn record_memory(&mut self, phase: &'static str) -> Result<(), String> {
        let process = sample_current_process()?;
        let sample_id = self.memory.len() as u32 + 1;
        self.memory.push(MemoryRecord {
            sample_id,
            phase,
            at_unix_ms: unix_millis(),
            process,
        });
        Ok(())
    }

    pub fn record_startup(&mut self, phase: &'static str, duration_us: u64) {
        self.startup.push((phase, unix_millis(), duration_us));
    }

    pub fn record_query(&mut self, sequence: u32, timing: QueryTiming) {
        self.queries.push((sequence, unix_millis(), timing));
    }

    pub fn write(&self) -> io::Result<()> {
        self.write_run_info()?;
        self.write_memory()?;
        self.write_startup()?;
        self.write_queries()
    }

    fn write_run_info(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("run-info.txt"))?);
        writeln!(writer, "schema=m0-01-v1")?;
        writeln!(writer, "package_version={}", env!("CARGO_PKG_VERSION"))?;
        writeln!(writer, "items={}", self.items)?;
        writeln!(writer, "target_samples={}", self.target_samples)?;
        writeln!(writer, "idle_ms={}", self.idle_ms)?;
        writeln!(writer, "slint_version=1.19.1")?;
        writeln!(writer, "renderer=software")?;
        writeln!(writer, "backend=winit")?;
        writeln!(writer, "target_os={}", std::env::consts::OS)?;
        writeln!(writer, "target_arch={}", std::env::consts::ARCH)?;
        writer.flush()
    }

    fn write_memory(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("memory.csv"))?);
        writeln!(
            writer,
            "sample_id,phase,at_unix_ms,private_working_set_bytes,private_commit_bytes,working_set_bytes,shared_commit_bytes,user_cpu_100ns,kernel_cpu_100ns"
        )?;
        for record in &self.memory {
            writeln!(
                writer,
                "{},{},{},{},{},{},{},{},{}",
                record.sample_id,
                record.phase,
                record.at_unix_ms,
                record.process.private_working_set_bytes,
                record.process.private_commit_bytes,
                record.process.working_set_bytes,
                record.process.shared_commit_bytes,
                record.process.user_cpu_100ns,
                record.process.kernel_cpu_100ns
            )?;
        }
        writer.flush()
    }

    fn write_startup(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("startup.csv"))?);
        writeln!(writer, "phase,at_unix_ms,duration_us")?;
        for (phase, at_unix_ms, duration_us) in &self.startup {
            writeln!(writer, "{phase},{at_unix_ms},{duration_us}")?;
        }
        writer.flush()
    }

    fn write_queries(&self) -> io::Result<()> {
        let mut writer = BufWriter::new(File::create(self.output_dir.join("queries.csv"))?);
        writeln!(
            writer,
            "sequence,at_unix_ms,injection_to_callback_us,callback_to_model_commit_us,injection_to_model_commit_us,injection_to_redraw_requested_us,matched_rows"
        )?;
        for (sequence, at_unix_ms, timing) in &self.queries {
            writeln!(
                writer,
                "{sequence},{at_unix_ms},{},{},{},{},{}",
                timing.injection_to_callback_us,
                timing.callback_to_model_commit_us,
                timing.injection_to_model_commit_us,
                timing.injection_to_redraw_requested_us,
                timing.matched_rows
            )?;
        }
        writer.flush()
    }
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}
