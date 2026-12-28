//! Single-instance coordination for the resident launcher process.
//!
//! A primary instance owns a per-user Unix domain socket. A second launch
//! connects to that socket, sends [`SHOW_MESSAGE`], and exits so the running
//! instance shows and activates its window. Stale sockets left by a crashed
//! process are detected by a failed connect and replaced once.
//!
//! The message parsing and socket path rules are plain std helpers that
//! compile on every target so they can be unit tested on non-macOS hosts. The
//! Unix socket transport itself is `#[cfg(unix)]`; other targets keep the
//! previous "always primary" placeholder.

use std::path::{Path, PathBuf};

pub enum InstanceAcquisition {
    Primary(PrimaryInstance),
    AlreadyRunning,
}

/// Request sent by a second launch to reveal the running launcher.
pub const SHOW_MESSAGE: &str = "show\n";
/// Upper bound read from an accepted connection before it is closed.
pub const MAX_MESSAGE_BYTES: usize = 64;

const SOCKET_FILE_NAME: &str = "pipit-launcher.sock";
/// macOS `sun_path` is 104 bytes including the trailing NUL; keep headroom.
const MAX_SOCKET_PATH_BYTES: usize = 100;

/// Accepts the wire format sent by [`signal_existing`].
pub fn is_show_message(bytes: &[u8]) -> bool {
    matches!(bytes, b"show" | b"show\n" | b"show\r\n")
}

/// Builds the per-user socket path from the temp dir, falling back to `/tmp`
/// with a short hash suffix when the temp path would exceed the socket limit.
pub fn socket_path_for(temp_dir: &Path, home_dir: Option<&Path>) -> PathBuf {
    let preferred = temp_dir.join(SOCKET_FILE_NAME);
    if socket_path_fits(&preferred) {
        return preferred;
    }
    let seed = home_dir
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pipit".to_owned());
    PathBuf::from(format!(
        "/tmp/pipit-launcher-{:016x}.sock",
        fnv1a64(seed.as_bytes())
    ))
}

fn socket_path_fits(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.len() <= MAX_SOCKET_PATH_BYTES && !bytes.contains(&0)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(unix)]
fn socket_path() -> PathBuf {
    let temp_dir = std::env::temp_dir();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    socket_path_for(&temp_dir, home.as_deref())
}

pub struct PrimaryInstance {
    #[cfg(unix)]
    _inner: Option<unix::PrimaryGuard>,
    #[cfg(not(unix))]
    _private: (),
}

/// Acquires the primary-instance role or reports that another instance owns it.
pub fn acquire<F>(on_show: F) -> Result<InstanceAcquisition, String>
where
    F: Fn() + Send + 'static,
{
    #[cfg(unix)]
    {
        unix::acquire(on_show, socket_path())
    }
    #[cfg(not(unix))]
    {
        let _ = on_show;
        Ok(InstanceAcquisition::Primary(PrimaryInstance {
            _private: (),
        }))
    }
}

/// Wakes a running primary instance so it shows and activates its window.
pub fn signal_existing() -> Result<(), String> {
    #[cfg(unix)]
    {
        unix::signal_existing()
    }
    #[cfg(not(unix))]
    {
        Ok(())
    }
}

#[cfg(unix)]
mod unix {
    use super::{
        InstanceAcquisition, MAX_MESSAGE_BYTES, PrimaryInstance, SHOW_MESSAGE, is_show_message,
        socket_path,
    };
    use std::{
        fs,
        io::{Read, Write},
        os::unix::{
            fs::FileTypeExt,
            net::{UnixListener, UnixStream},
        },
        panic::{AssertUnwindSafe, catch_unwind},
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread::{self, JoinHandle},
        time::Duration,
    };

    const BIND_ATTEMPTS: usize = 3;
    const MESSAGE_READ_TIMEOUT: Duration = Duration::from_millis(500);
    const SIGNAL_WRITE_TIMEOUT: Duration = Duration::from_millis(500);

    pub(super) struct PrimaryGuard {
        path: PathBuf,
        stop: Arc<AtomicBool>,
        worker: Option<JoinHandle<()>>,
    }

    impl Drop for PrimaryGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // Wake a blocking accept() so the listener thread can exit.
            let _ = UnixStream::connect(&self.path);
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
            let _ = fs::remove_file(&self.path);
        }
    }

    pub(super) fn acquire<F>(on_show: F, path: PathBuf) -> Result<InstanceAcquisition, String>
    where
        F: Fn() + Send + 'static,
    {
        let mut last_error = String::new();
        for _ in 0..BIND_ATTEMPTS {
            match UnixListener::bind(&path) {
                Ok(listener) => return start_primary(listener, path, on_show),
                Err(error) => {
                    last_error = format!(
                        "unable to bind single-instance socket {}: {error}",
                        path.display()
                    );
                    // Probe without sending: the caller signals the existing
                    // instance explicitly after an AlreadyRunning result.
                    if UnixStream::connect(&path).is_ok() {
                        return Ok(InstanceAcquisition::AlreadyRunning);
                    }
                    if !is_stale_socket(&path) {
                        break;
                    }
                    match fs::remove_file(&path) {
                        Ok(()) => continue,
                        Err(remove_error)
                            if remove_error.kind() == std::io::ErrorKind::NotFound =>
                        {
                            continue;
                        }
                        Err(remove_error) => {
                            return Err(format!(
                                "unable to replace stale single-instance socket {}: {remove_error}",
                                path.display()
                            ));
                        }
                    }
                }
            }
        }
        Err(last_error)
    }

    fn is_stale_socket(path: &Path) -> bool {
        fs::symlink_metadata(path)
            .map(|metadata| metadata.file_type().is_socket())
            .unwrap_or(false)
    }

    fn start_primary<F>(
        listener: UnixListener,
        path: PathBuf,
        on_show: F,
    ) -> Result<InstanceAcquisition, String>
    where
        F: Fn() + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("pipit-instance-listener".to_owned())
            .spawn(move || listen(listener, worker_stop, on_show))
            .map_err(|error| {
                let _ = fs::remove_file(&path);
                format!("unable to start single-instance listener: {error}")
            })?;
        Ok(InstanceAcquisition::Primary(PrimaryInstance {
            _inner: Some(PrimaryGuard {
                path,
                stop,
                worker: Some(worker),
            }),
        }))
    }

    fn listen<F>(listener: UnixListener, stop: Arc<AtomicBool>, on_show: F)
    where
        F: Fn() + Send + 'static,
    {
        loop {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let _ = stream.set_read_timeout(Some(MESSAGE_READ_TIMEOUT));
            let mut buffer = Vec::new();
            let _ = Read::by_ref(&mut stream)
                .take((MAX_MESSAGE_BYTES + 1) as u64)
                .read_to_end(&mut buffer);
            if is_show_message(&buffer) {
                let _ = catch_unwind(AssertUnwindSafe(&on_show));
            }
        }
    }

    pub(super) fn signal_existing() -> Result<(), String> {
        signal_at(&socket_path())
    }

    fn signal_at(path: &Path) -> Result<(), String> {
        let mut stream = UnixStream::connect(path)
            .map_err(|error| format!("no running Pipit instance at {}: {error}", path.display()))?;
        let _ = stream.set_write_timeout(Some(SIGNAL_WRITE_TIMEOUT));
        stream
            .write_all(SHOW_MESSAGE.as_bytes())
            .map_err(|error| format!("unable to signal running Pipit instance: {error}"))?;
        stream
            .flush()
            .map_err(|error| format!("unable to flush instance signal: {error}"))?;
        let _ = stream.shutdown(std::net::Shutdown::Write);
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn acquire_at<F>(on_show: F, path: PathBuf) -> Result<InstanceAcquisition, String>
    where
        F: Fn() + Send + 'static,
    {
        acquire(on_show, path)
    }

    #[cfg(test)]
    pub(super) fn signal_at_for_test(path: &Path) -> Result<(), String> {
        signal_at(path)
    }
}

#[cfg(test)]
mod tests {
    use super::{is_show_message, socket_path_for};
    use std::path::Path;

    #[test]
    fn show_message_accepts_only_the_bounded_show_line() {
        assert!(is_show_message(b"show"));
        assert!(is_show_message(b"show\n"));
        assert!(is_show_message(b"show\r\n"));
        assert!(!is_show_message(b""));
        assert!(!is_show_message(b"show!!"));
        assert!(!is_show_message(b"SHOW\n"));
        assert!(!is_show_message(b"show\nshow\n"));
        assert!(!is_show_message(&[b'a'; 128]));
    }

    #[test]
    fn socket_path_prefers_a_short_temp_dir() {
        let path = socket_path_for(Path::new("/tmp"), Some(Path::new("/Users/alice")));
        assert_eq!(path, Path::new("/tmp/pipit-launcher.sock"));
    }

    #[test]
    fn socket_path_hash_fallback_is_short_and_stable() {
        let long_temp = Path::new(
            "/var/folders/xy/0123456789abcdef0123456789abcdef/T/com.example.long.Build.Directory",
        );
        let first = socket_path_for(long_temp, Some(Path::new("/Users/alice")));
        let second = socket_path_for(long_temp, Some(Path::new("/Users/alice")));
        assert_eq!(first, second);
        assert!(first.to_string_lossy().starts_with("/tmp/pipit-launcher-"));
        assert!(first.to_string_lossy().len() <= 100);
        let other = socket_path_for(long_temp, Some(Path::new("/Users/bob")));
        assert_ne!(first, other);
    }

    #[cfg(unix)]
    #[test]
    fn second_instance_hands_off_to_primary_and_cleans_up_socket() {
        use super::InstanceAcquisition;
        use super::unix::{acquire_at, signal_at_for_test};
        use std::{
            path::PathBuf,
            sync::{
                Arc,
                atomic::{AtomicUsize, Ordering},
            },
            thread,
            time::{Duration, Instant},
        };

        // Keep the socket path under the macOS `SUN_LEN` limit; `temp_dir()`
        // under a CI runner's `/var/folders/...` prefix is too long once the
        // unique test suffix and `pipit.sock` are appended.
        let dir: PathBuf = PathBuf::from("/tmp").join(format!(
            "pipit-instance-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("pipit.sock");

        let shows = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&shows);
        let primary = acquire_at(
            move || {
                counter.fetch_add(1, Ordering::SeqCst);
            },
            path.clone(),
        )
        .expect("primary acquisition");
        assert!(matches!(primary, InstanceAcquisition::Primary(_)));
        assert!(path.exists());

        let second = acquire_at(|| {}, path.clone()).expect("second acquisition");
        assert!(matches!(second, InstanceAcquisition::AlreadyRunning));
        assert_eq!(shows.load(Ordering::SeqCst), 0);
        assert!(signal_at_for_test(&path).is_ok());

        let deadline = Instant::now() + Duration::from_secs(3);
        while shows.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(shows.load(Ordering::SeqCst) >= 1);

        // A stale socket file from a crashed instance is replaced, not fatal.
        drop(primary);
        assert!(!path.exists());
        let stale = std::os::unix::net::UnixListener::bind(&path).expect("bind stale socket");
        drop(stale);
        assert!(path.exists());

        let (sender, receiver) = std::sync::mpsc::channel();
        let recovered = acquire_at(
            move || {
                let _ = sender.send(());
            },
            path.clone(),
        )
        .expect("replace stale socket");
        assert!(matches!(recovered, InstanceAcquisition::Primary(_)));
        assert!(signal_at_for_test(&path).is_ok());
        assert!(receiver.recv_timeout(Duration::from_secs(3)).is_ok());
        drop(recovered);
        assert!(!path.exists());

        let failed = signal_at_for_test(&dir.join("missing.sock"));
        assert!(failed.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
