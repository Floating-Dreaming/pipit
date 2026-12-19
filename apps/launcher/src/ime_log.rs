use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
    thread::{self, JoinHandle},
};

const QUEUE_CAPACITY: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct ImeCommitRecord {
    pub sequence: u64,
    pub monotonic_micros: u64,
    pub utf8_bytes: usize,
    pub char_count: usize,
}

pub struct ImeCommitLog {
    sender: Option<SyncSender<ImeCommitRecord>>,
    dropped: Arc<AtomicU64>,
    writer: Option<JoinHandle<io::Result<()>>>,
}

impl ImeCommitLog {
    pub fn create(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(path)?;
        let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));

        let writer = thread::Builder::new()
            .name("pipit-ime-log".to_owned())
            .spawn(move || write_records(file, receiver))?;

        Ok(Self {
            sender: Some(sender),
            dropped,
            writer: Some(writer),
        })
    }

    pub fn record(&self, record: ImeCommitRecord) {
        let Some(sender) = &self.sender else {
            return;
        };
        if let Err(TrySendError::Full(_)) = sender.try_send(record) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Drop for ImeCommitLog {
    fn drop(&mut self) {
        let dropped = self.dropped.load(Ordering::Relaxed);
        if dropped > 0 {
            eprintln!("pipit: IME metadata log queue dropped {dropped} records");
        }
        self.sender.take();
        if let Some(writer) = self.writer.take() {
            match writer.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => eprintln!("pipit: failed to write IME metadata log: {error}"),
                Err(_) => eprintln!("pipit: IME metadata log thread panicked"),
            }
        }
    }
}

fn write_records(
    file: File,
    receiver: std::sync::mpsc::Receiver<ImeCommitRecord>,
) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    writeln!(writer, "sequence,monotonic_us,utf8_bytes,char_count")?;

    for record in receiver {
        writeln!(
            writer,
            "{},{},{},{}",
            record.sequence, record.monotonic_micros, record.utf8_bytes, record.char_count
        )?;
    }
    writer.flush()
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{ImeCommitLog, ImeCommitRecord};

    #[test]
    fn writes_only_metadata_in_bounded_queue_order() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after the epoch")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("pipit-ime-log-{}-{nonce}.csv", std::process::id()));

        {
            let log = ImeCommitLog::create(&path).expect("log should open");
            log.record(ImeCommitRecord {
                sequence: 1,
                monotonic_micros: 10,
                utf8_bytes: 6,
                char_count: 2,
            });
            log.record(ImeCommitRecord {
                sequence: 2,
                monotonic_micros: 20,
                utf8_bytes: 4,
                char_count: 4,
            });
        }

        let contents = fs::read_to_string(&path).expect("log should be readable");
        fs::remove_file(&path).expect("temporary log should be removable");
        assert_eq!(
            contents,
            "sequence,monotonic_us,utf8_bytes,char_count\n1,10,6,2\n2,20,4,4\n"
        );
    }
}
