//! Unit tests for `kernel::update`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use pipit_protocol::rpc::WindowControlAction;

use super::*;
use crate::host::{
    ClipboardError, IconRaster, KernelHost, ProcessInvocation, ProcessSample, ProcessSummary,
    WindowSummary,
};

struct FakeHost {
    responses: Mutex<HashMap<String, (u16, Vec<u8>)>>,
    requests: Mutex<Vec<(String, u32, usize, u32)>>,
    data_dir: Option<PathBuf>,
}

impl FakeHost {
    fn new() -> Self {
        Self {
            responses: Mutex::new(HashMap::new()),
            requests: Mutex::new(Vec::new()),
            data_dir: None,
        }
    }

    fn respond(self, url: &str, status: u16, body: impl Into<Vec<u8>>) -> Self {
        self.responses
            .lock()
            .unwrap()
            .insert(url.to_owned(), (status, body.into()));
        self
    }

    fn with_data_dir(mut self, path: PathBuf) -> Self {
        self.data_dir = Some(path);
        self
    }

    fn requests(&self) -> Vec<(String, u32, usize, u32)> {
        self.requests.lock().unwrap().clone()
    }
}

impl KernelHost for FakeHost {
    fn home_dir(&self) -> Option<PathBuf> {
        None
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.data_dir.clone()
    }

    fn settings_file(&self) -> Option<PathBuf> {
        None
    }

    fn quicklinks_file(&self) -> Option<PathBuf> {
        None
    }

    fn search_history_file(&self) -> Option<PathBuf> {
        None
    }

    fn installed_plugins_dir(&self) -> Option<PathBuf> {
        None
    }

    fn plugin_data_dir(&self) -> Option<PathBuf> {
        None
    }

    fn plugin_workers_dir(&self) -> Option<PathBuf> {
        None
    }

    fn bundled_plugins_dir(&self) -> Option<PathBuf> {
        None
    }

    fn make_executable(&self, _path: &Path) -> Result<(), String> {
        Ok(())
    }

    fn atomic_replace_file(&self, _replacement: &Path, _target: &Path) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn protect_secret(&self, _plaintext: &[u8]) -> Result<Vec<u8>, String> {
        Err("unsupported".to_owned())
    }

    fn unprotect_secret(&self, _protected: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn load_or_extract_icon_raster(&self, _path: &Path, _key: u64) -> Option<IconRaster> {
        None
    }

    fn decode_and_normalize_png(&self, _bytes: &[u8]) -> Result<IconRaster, String> {
        Err("unsupported".to_owned())
    }

    fn process_sample(&self) -> Result<ProcessSample, String> {
        Err("unsupported".to_owned())
    }

    fn current_process_handle_count(&self) -> u32 {
        0
    }

    fn send_http_request(
        &self,
        _method: &str,
        _url: &str,
        _body: &[u8],
        _content_type: Option<&str>,
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        Err("unsupported".to_owned())
    }

    fn send_http_get_follow_redirects(
        &self,
        url: &str,
        timeout_ms: u32,
        max_bytes: usize,
        max_redirects: u32,
    ) -> Result<(u16, Vec<u8>), String> {
        self.requests
            .lock()
            .unwrap()
            .push((url.to_owned(), timeout_ms, max_bytes, max_redirects));
        self.responses
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .ok_or_else(|| format!("unexpected request: {url}"))
    }

    fn show_notification(&self, _title: &str, _body: &str) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn copy_text_to_clipboard(&self, _text: &str) -> Result<(), ClipboardError> {
        Err(ClipboardError::Unavailable("unsupported".to_owned()))
    }

    fn spawn_process_invocation(
        &self,
        _invocation: &ProcessInvocation,
        _cwd: Option<&Path>,
        _hidden: bool,
    ) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn resolve_app_path(&self, _program: &str) -> Option<PathBuf> {
        None
    }

    fn resolve_plugin_program_macos(
        &self,
        _program: &str,
        _prefer_app_bundle: bool,
    ) -> Option<PathBuf> {
        None
    }

    fn build_plugin_invocation(
        &self,
        _executable: &Path,
        _args: &[String],
    ) -> Result<ProcessInvocation, String> {
        Err("unsupported".to_owned())
    }

    fn build_terminal_invocation(
        &self,
        _executable: &Path,
        _args: &[String],
        _cwd: Option<&Path>,
    ) -> Result<ProcessInvocation, String> {
        Err("unsupported".to_owned())
    }

    fn list_windows(&self, _limit: usize) -> Vec<WindowSummary> {
        Vec::new()
    }

    fn last_foreground_window(&self) -> isize {
        0
    }

    fn window_control(&self, _hwnd: isize, _action: WindowControlAction) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn list_processes(&self, _limit: usize) -> Vec<ProcessSummary> {
        Vec::new()
    }

    fn terminate_process(&self, _pid: u32) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn confirm(&self, _title: &str, _message: &str) -> bool {
        false
    }

    fn lock_workstation(&self) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn open_recycle_bin(&self) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn empty_recycle_bin(&self) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn sleep_system(&self) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn restart_system(&self) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn power_off_system(&self) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn log_off_user(&self) -> Result<(), String> {
        Err("unsupported".to_owned())
    }

    fn open_settings_uri(&self, _uri: &str) -> Result<(), String> {
        Err("unsupported".to_owned())
    }
}

fn temp_root(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!(
        "pipit-update-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn write_file(root: &Path, relative: &str, bytes: &[u8]) {
    let path = resolve_relative_path(root, relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

fn make_manifest(version: &str, entries: &[(&str, &[u8])]) -> UpdateManifest {
    UpdateManifest {
        version: version.to_owned(),
        tag: format!("v{version}"),
        files: entries
            .iter()
            .map(|(path, bytes)| ManifestFile {
                path: (*path).to_owned(),
                sha256: sha256_hex(bytes),
                size: bytes.len() as u64,
                asset: path.rsplit('/').next().unwrap().to_owned(),
            })
            .collect(),
    }
}

fn update_fixture(label: &str, entries: &[(&str, &[u8])]) -> (PathBuf, FakeHost, UpdateManifest) {
    let root = temp_root(label);
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).unwrap();
    let manifest = make_manifest("0.11.0", entries);
    let mut host = FakeHost::new();
    for file in &manifest.files {
        let url = manifest.asset_url(&file.asset).unwrap();
        let bytes = entries
            .iter()
            .find(|(path, _)| *path == file.path)
            .map(|(_, bytes)| bytes.to_vec())
            .unwrap();
        host = host.respond(&url, 200, bytes);
    }
    host = host.respond(MANIFEST_URL, 200, manifest.format().into_bytes());
    (root, host, manifest)
}

#[test]
fn sha256_matches_known_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    assert_eq!(
        sha256_hex(b"The quick brown fox jumps over the lazy dog"),
        "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
    );
    assert_eq!(
        sha256_hex(&[b'a'; 64]),
        "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
    );

    // Incremental updates over awkward chunk boundaries match the one-shot hash.
    let data: Vec<u8> = (0..1_000u32).map(|value| (value % 251) as u8).collect();
    for chunk_size in [1usize, 7, 55, 56, 63, 64, 65, 127] {
        let mut hasher = Sha256::new();
        for chunk in data.chunks(chunk_size) {
            hasher.update(chunk);
        }
        assert_eq!(
            encode_hex(&hasher.finalize()),
            sha256_hex(&data),
            "chunk size {chunk_size}"
        );
    }

    let root = temp_root("sha-file");
    let path = root.join("payload.bin");
    std::fs::write(&path, &data).unwrap();
    assert_eq!(sha256_file_hex(&path).unwrap(), sha256_hex(&data));
}

#[test]
fn manifest_round_trips_and_is_order_tolerant() {
    let manifest = make_manifest(
        "0.11.0",
        &[
            ("pipit.exe", b"pipit-binary"),
            (
                "plugin-packages/com.pipit.agent-sessions.pipitpkg",
                b"plugin-bytes",
            ),
        ],
    );
    let text = manifest.format();
    assert!(text.starts_with("pipit-update-manifest v1\nversion=0.11.0\ntag=v0.11.0\n"));
    assert_eq!(UpdateManifest::parse(&text).unwrap(), manifest);
    assert_eq!(manifest.file("pipit.exe").unwrap().size, 12);
    assert_eq!(
        manifest.asset_url("pipit.exe").unwrap(),
        "https://github.com/Floating-Dreaming/pipit/releases/download/v0.11.0/pipit.exe"
    );

    let reordered = format!(
        "pipit-update-manifest v1\ntag=v0.11.0\nversion=0.11.0\nasset=pipit.exe size=12 file=pipit.exe sha256={}\nasset=com.pipit.agent-sessions.pipitpkg size=12 sha256={} file=plugin-packages/com.pipit.agent-sessions.pipitpkg\n",
        manifest.files[0].sha256, manifest.files[1].sha256
    );
    assert_eq!(UpdateManifest::parse(&reordered).unwrap(), manifest);

    let empty = UpdateManifest {
        version: "0.11.0".to_owned(),
        tag: "v0.11.0".to_owned(),
        files: Vec::new(),
    };
    assert!(UpdateManifest::parse(&empty.format()).is_err());
    // Staging metadata may list only the downloaded subset, but still needs
    // at least one file.
    assert!(UpdateManifest::parse_staged(&empty.format()).is_err());
    let staged_subset = make_manifest(
        "0.11.0",
        &[("plugin-packages/com.pipit.agent-sessions.pipitpkg", b"only")],
    );
    assert_eq!(
        UpdateManifest::parse_staged(&staged_subset.format()).unwrap(),
        staged_subset
    );
    assert!(UpdateManifest::parse(&staged_subset.format()).is_err());
}

#[test]
fn manifest_rejects_malformed_input() {
    let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let header = "pipit-update-manifest v1\n";
    let meta = "version=0.11.0\ntag=v0.11.0\n";
    let file_line = format!("file=pipit.exe sha256={sha} size=3 asset=pipit.exe\n");

    let too_many_files = {
        let mut text = format!("{header}{meta}");
        for index in 0..MAX_MANIFEST_FILES + 1 {
            text.push_str(&format!(
                "file=plugin-packages/p{index}.pipitpkg sha256={sha} size=3 asset=p{index}.pipitpkg\n"
            ));
        }
        text
    };
    let over_size = format!(
        "{header}version=0.11.0\ntag=v0.11.0\nfile=pipit.exe sha256={sha} size=3 asset={}\n",
        "a".repeat(MAX_MANIFEST_BYTES)
    );
    let bad = vec![
        String::new(),
        "\n".to_owned(),
        format!("pipit-update-manifest v2\n{meta}"),
        meta.to_owned(),
        // A release manifest must list at least one file and include pipit.exe.
        format!("{header}{meta}"),
        format!(
            "{header}{meta}file=plugin-packages/a.pipitpkg sha256={sha} size=3 asset=a.pipitpkg\n"
        ),
        format!("{header}{meta}file=PIPIT.EXE sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}file={STAGING_MANIFEST_FILE} sha256={sha} size=3 asset=staging\n"),
        format!("{header}tag=v0.11.0\n"),
        format!("{header}version=0.11.0\n"),
        format!("{header}{meta}version=0.12.0\n"),
        format!("{header}{meta}tag=v0.12.0\n"),
        format!("{header}{meta}channel=stable\n"),
        "pipit-update-manifest v1\r\nversion=0.11.0\r\ntag=v0.11.0\n".to_owned(),
        format!("{header}{meta}\n"),
        format!("{header}{meta}broken-token\n"),
        format!("{header}{meta}version=0.12.0\n"),
        format!("{header}{meta}{file_line}file=pipit.exe sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}{file_line}file=PIPIT.EXE sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=3\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} asset=pipit.exe\n"),
        format!("{header}{meta}file=pipit.exe size=3 asset=pipit.exe\n"),
        format!("{header}{meta}sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}{file_line}extra=1\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=3 asset=pipit.exe extra=1\n"),
        format!("{header}{meta}file=/pipit.exe sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}file=../pipit.exe sha256={sha} size=3 asset=pipit.exe\n"),
        format!(
            "{header}{meta}file=plugin-packages/../pipit.exe sha256={sha} size=3 asset=pipit.exe\n"
        ),
        format!(
            "{header}{meta}file=plugin-packages\\a.pipitpkg sha256={sha} size=3 asset=a.pipitpkg\n"
        ),
        format!("{header}{meta}file=C:/pipit.exe sha256={sha} size=3 asset=pipit.exe\n"),
        format!(
            "{header}{meta}file=plugin-packages//a.pipitpkg sha256={sha} size=3 asset=a.pipitpkg\n"
        ),
        format!("{header}{meta}file=plugin-packages/ sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}file=plugin-packages/a./b sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}file=con.txt sha256={sha} size=3 asset=pipit.exe\n"),
        format!("{header}{meta}file=file=pipit.exe sha256={sha} size=3 asset=pipit.exe\n"),
        format!(
            "{header}{meta}file=pipit.exe sha256={} size=3 asset=pipit.exe\n",
            &sha[..63]
        ),
        format!("{header}{meta}file=pipit.exe sha256={sha}0 size=3 asset=pipit.exe\n"),
        format!(
            "{header}{meta}file=pipit.exe sha256={} size=3 asset=pipit.exe\n",
            sha.to_uppercase()
        ),
        format!(
            "{header}{meta}file=pipit.exe sha256={} size=3 asset=pipit.exe\n",
            "g".repeat(64)
        ),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=abc asset=pipit.exe\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=-1 asset=pipit.exe\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=0 asset=pipit.exe\n"),
        format!(
            "{header}{meta}file=pipit.exe sha256={sha} size={} asset=pipit.exe\n",
            MAX_FILE_BYTES + 1
        ),
        format!(
            "{header}{meta}file=pipit.exe sha256={sha} size=99999999999999999999999 asset=pipit.exe\n"
        ),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=3 asset=\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=3 asset=../pipit.exe\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=3 asset=a/b\n"),
        format!("{header}{meta}file=pipit.exe sha256={sha} size=3 asset=a?b\n"),
        format!("{header}version=v0.11.0\ntag=v0.11.0\n"),
        format!("{header}version=0..11\ntag=v0.11.0\n"),
        format!("{header}version=0.11.0-beta\ntag=v0.11.0\n"),
        format!("{header}version=0.11.0\ntag=v0.11.0/inject\n"),
        format!("{header}version=0.11.0\ntag=..\n"),
        too_many_files,
        over_size,
    ];
    for (index, text) in bad.iter().enumerate() {
        assert!(
            UpdateManifest::parse(text).is_err(),
            "case {index} must be rejected: {text:?}"
        );
    }

    // Reordering the fields on an otherwise valid file line is accepted.
    let reordered_fields =
        format!("{header}{meta}file=pipit.exe asset=pipit.exe sha256={sha} size=3\n");
    assert!(UpdateManifest::parse(&reordered_fields).is_ok());

    // The default host fails closed instead of attempting network access.
    let root = temp_root("default-host");
    let error = check_for_update_with_host(&crate::host::DefaultHost, &root, "0.10.0").unwrap_err();
    assert!(error.contains("unsupported"), "{error}");
}

#[test]
fn check_reports_up_to_date_for_same_or_older_manifest() {
    let root = temp_root("uptodate");
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).unwrap();
    write_file(&install_dir, "pipit.exe", b"current-exe");
    let manifest = make_manifest("0.10.0", &[("pipit.exe", b"current-exe")]);
    let host = FakeHost::new().respond(MANIFEST_URL, 200, manifest.format().into_bytes());

    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert!(!check.available);
    assert!(check.files.is_empty());
    assert_eq!(check.unchanged_files, 1);
    assert_eq!(check.total_bytes, 0);
    let requests = host.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, MANIFEST_URL);
    assert_eq!(requests[0].1, HTTP_TIMEOUT_MS);
    assert_eq!(requests[0].2, MAX_MANIFEST_BYTES + 1);
    assert_eq!(requests[0].3, MAX_REDIRECTS);

    let older = make_manifest("0.9.0", &[("pipit.exe", b"older")]);
    let host = FakeHost::new().respond(MANIFEST_URL, 200, older.format().into_bytes());
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert!(!check.available);
    assert!(check.files.is_empty());

    assert!(check_for_update_with_host(&host, &install_dir, "dev").is_err());
    assert!(check_for_update_with_host(&host, &root.join("missing"), "0.10.0").is_err());
}

#[test]
fn check_plans_only_changed_and_missing_files() {
    let root = temp_root("plan");
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).unwrap();

    let exe_old = b"old-exe-bytes";
    let host_new = b"new-host-bytes";
    let plugin_same = b"same-plugin";
    let plugin_missing = b"missing-plugin";

    let manifest = make_manifest(
        "0.11.0",
        &[
            ("pipit.exe", b"new-exe-bytes"),
            ("pipit-plugin-host.exe", host_new),
            (
                "plugin-packages/com.pipit.agent-sessions.pipitpkg",
                plugin_same,
            ),
            (
                "plugin-packages/com.pipit.developer-tools.pipitpkg",
                plugin_missing,
            ),
        ],
    );
    let host = FakeHost::new().respond(MANIFEST_URL, 200, manifest.format().into_bytes());

    write_file(&install_dir, "pipit.exe", exe_old);
    write_file(&install_dir, "pipit-plugin-host.exe", host_new);
    write_file(
        &install_dir,
        "plugin-packages/com.pipit.agent-sessions.pipitpkg",
        plugin_same,
    );

    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert!(check.available);
    assert_eq!(check.current_version, "0.10.0");
    assert_eq!(check.latest_version, "0.11.0");
    assert_eq!(check.tag, "v0.11.0");
    assert_eq!(check.unchanged_files, 2);
    assert_eq!(
        check
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.change))
            .collect::<Vec<_>>(),
        [
            ("pipit.exe", FileChange::Modified),
            (
                "plugin-packages/com.pipit.developer-tools.pipitpkg",
                FileChange::Missing
            ),
        ]
    );
    assert_eq!(
        check.total_bytes,
        (b"new-exe-bytes".len() + plugin_missing.len()) as u64
    );
    assert_eq!(
        host.requests().len(),
        1,
        "planning must not download assets"
    );

    // Only the missing plugin changes when the executables already match.
    write_file(&install_dir, "pipit.exe", b"new-exe-bytes");
    write_file(&install_dir, "pipit-plugin-host.exe", host_new);
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert_eq!(check.files.len(), 1);
    assert_eq!(
        check.files[0].path,
        "plugin-packages/com.pipit.developer-tools.pipitpkg"
    );
    assert_eq!(check.files[0].change, FileChange::Missing);

    // Only the exe changes when everything else matches.
    write_file(
        &install_dir,
        "plugin-packages/com.pipit.developer-tools.pipitpkg",
        plugin_missing,
    );
    write_file(&install_dir, "pipit.exe", b"wrong-exe");
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert_eq!(check.files.len(), 1);
    assert_eq!(check.files[0].path, "pipit.exe");
    assert_eq!(check.files[0].change, FileChange::Modified);

    // A same-size but different-content file is detected by SHA-256.
    write_file(&install_dir, "pipit.exe", b"bad-exe-bytes");
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert_eq!(check.files.len(), 1);
    assert_eq!(check.files[0].path, "pipit.exe");

    // A local path that is a directory counts as changed.
    std::fs::remove_file(install_dir.join("pipit.exe")).unwrap();
    std::fs::create_dir_all(install_dir.join("pipit.exe")).unwrap();
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert_eq!(check.files.len(), 1);
    assert_eq!(check.files[0].change, FileChange::Modified);
}

#[test]
fn check_cleans_stale_old_and_new_leftovers() {
    let root = temp_root("cleanup");
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).unwrap();
    let manifest = make_manifest("0.10.0", &[("pipit.exe", b"exe")]);
    let host = FakeHost::new().respond(MANIFEST_URL, 200, manifest.format().into_bytes());

    write_file(&install_dir, "pipit.exe", b"exe");
    write_file(&install_dir, "pipit.exe.old", b"old");
    write_file(&install_dir, "pipit.exe.new", b"new");
    write_file(&install_dir, "pipit-plugin-host.exe.old", b"old");
    write_file(&install_dir, "pipit-plugin-host.exe.new", b"new");
    write_file(&install_dir, "notes.txt", b"keep");
    write_file(&install_dir, "notes.txt.old", b"unrelated-old");
    write_file(&install_dir, "unrelated.new", b"unrelated-new");
    write_file(&install_dir, "plugin-packages/a.pipitpkg.old", b"old");
    write_file(&install_dir, "plugin-packages/b.pipitpkg.new", b"new");
    write_file(&install_dir, "plugin-packages/c.pipitpkg", b"keep");
    write_file(&install_dir, "plugin-packages/other.old", b"unrelated-old");
    write_file(&install_dir, "plugin-packages/readme.new", b"unrelated-new");
    write_file(
        &install_dir,
        "plugin-packages/notes.pipitpkg.bak",
        b"unrelated-bak",
    );

    let _ = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();

    assert!(install_dir.join("pipit.exe").is_file());
    assert!(!install_dir.join("pipit.exe.old").exists());
    assert!(!install_dir.join("pipit.exe.new").exists());
    assert!(!install_dir.join("pipit-plugin-host.exe.old").exists());
    assert!(!install_dir.join("pipit-plugin-host.exe.new").exists());
    assert!(!install_dir.join("plugin-packages/a.pipitpkg.old").exists());
    assert!(!install_dir.join("plugin-packages/b.pipitpkg.new").exists());
    for kept in [
        "notes.txt",
        "notes.txt.old",
        "unrelated.new",
        "plugin-packages/c.pipitpkg",
        "plugin-packages/other.old",
        "plugin-packages/readme.new",
        "plugin-packages/notes.pipitpkg.bak",
    ] {
        assert!(
            install_dir.join(kept).is_file(),
            "unrelated file must not be deleted: {kept}"
        );
    }
}

#[test]
fn download_and_stage_fetches_only_planned_files_and_verifies() {
    let new_exe = b"new-exe-payload";
    let new_plugin = b"new-plugin-payload";
    let same_host = b"same-host-payload";
    let (root, host, manifest) = update_fixture(
        "download",
        &[
            ("pipit.exe", new_exe),
            ("pipit-plugin-host.exe", same_host),
            (
                "plugin-packages/com.pipit.agent-sessions.pipitpkg",
                new_plugin,
            ),
        ],
    );
    // The host executable already matches the manifest, so only the exe and
    // one plugin are planned and requested.
    let install_dir = root.join("install");
    write_file(&install_dir, "pipit.exe", b"old-exe-payload");
    write_file(&install_dir, "pipit-plugin-host.exe", same_host);
    write_file(
        &install_dir,
        "plugin-packages/com.pipit.agent-sessions.pipitpkg",
        b"old-plugin-payload",
    );
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    assert_eq!(
        check
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        [
            "pipit.exe",
            "plugin-packages/com.pipit.agent-sessions.pipitpkg"
        ]
    );

    let update_root = root.join("data").join("update");
    let staging = download_and_stage_with_host(&host, &check, &update_root).unwrap();
    assert_eq!(staging, update_root.join("0.11.0"));
    assert_eq!(std::fs::read(staging.join("pipit.exe")).unwrap(), new_exe);
    assert_eq!(
        std::fs::read(staging.join("plugin-packages/com.pipit.agent-sessions.pipitpkg")).unwrap(),
        new_plugin
    );
    assert!(!staging.join("pipit-plugin-host.exe").exists());
    let staged_manifest = read_staging_manifest(&staging).unwrap();
    assert_eq!(staged_manifest.version, "0.11.0");
    assert_eq!(staged_manifest.tag, "v0.11.0");
    assert_eq!(
        staged_manifest
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        [
            "pipit.exe",
            "plugin-packages/com.pipit.agent-sessions.pipitpkg"
        ]
    );
    assert_eq!(
        staged_manifest.file("pipit.exe").unwrap().sha256,
        sha256_hex(new_exe)
    );

    let requests = host.requests();
    assert_eq!(requests.len(), 3, "manifest + two changed assets only");
    assert_eq!(requests[0].0, MANIFEST_URL);
    assert_eq!(
        requests[1].0,
        "https://github.com/Floating-Dreaming/pipit/releases/download/v0.11.0/pipit.exe"
    );
    assert_eq!(requests[1].2, new_exe.len() + DOWNLOAD_SLACK_BYTES as usize);
    assert_eq!(requests[1].3, MAX_REDIRECTS);
    assert_eq!(
        requests[2].0,
        "https://github.com/Floating-Dreaming/pipit/releases/download/v0.11.0/com.pipit.agent-sessions.pipitpkg"
    );
    assert_eq!(
        requests[2].2,
        new_plugin.len() + DOWNLOAD_SLACK_BYTES as usize
    );

    // SHA-256 mismatch: download fails and the staging directory is removed.
    let host_bad_hash = {
        let mut rebuilt =
            FakeHost::new().respond(MANIFEST_URL, 200, manifest.format().into_bytes());
        for file in &manifest.files {
            let bytes: Vec<u8> = match file.path.as_str() {
                "pipit.exe" => vec![b'X'; new_exe.len()],
                "pipit-plugin-host.exe" => same_host.to_vec(),
                _ => new_plugin.to_vec(),
            };
            rebuilt = rebuilt.respond(&file_url(&manifest, file), 200, bytes);
        }
        rebuilt
    };
    let update_root_bad = root.join("data-bad-hash");
    let error = download_and_stage_with_host(&host_bad_hash, &check, &update_root_bad).unwrap_err();
    assert!(error.contains("SHA-256"), "{error}");
    assert!(!update_root_bad.join("0.11.0").exists());

    // Size mismatch (short body) is rejected.
    let host_bad_size = {
        let mut rebuilt =
            FakeHost::new().respond(MANIFEST_URL, 200, manifest.format().into_bytes());
        for file in &manifest.files {
            let bytes: Vec<u8> = match file.path.as_str() {
                "pipit.exe" => new_exe[..4].to_vec(),
                "pipit-plugin-host.exe" => same_host.to_vec(),
                _ => new_plugin.to_vec(),
            };
            rebuilt = rebuilt.respond(&file_url(&manifest, file), 200, bytes);
        }
        rebuilt
    };
    let update_root_bad = root.join("data-bad-size");
    let error = download_and_stage_with_host(&host_bad_size, &check, &update_root_bad).unwrap_err();
    assert!(error.contains("大小不匹配"), "{error}");
    assert!(!update_root_bad.join("0.11.0").exists());

    // HTTP errors on an asset are surfaced.
    let host_404 = FakeHost::new().respond(
        &manifest.asset_url("pipit.exe").unwrap(),
        404,
        b"missing".to_vec(),
    );
    let update_root_404 = root.join("data-404");
    let error = download_and_stage_with_host(&host_404, &check, &update_root_404).unwrap_err();
    assert!(error.contains("HTTP 404"), "{error}");
}

fn file_url(manifest: &UpdateManifest, file: &ManifestFile) -> String {
    manifest.asset_url(&file.asset).unwrap()
}

fn write_staging_manifest(
    staging: &Path,
    version: &str,
    entries: &[(&str, &[u8])],
) -> UpdateManifest {
    let manifest = make_manifest(version, entries);
    std::fs::write(staging.join(STAGING_MANIFEST_FILE), manifest.format()).unwrap();
    manifest
}

#[test]
fn apply_staged_replaces_files_and_removes_backups() {
    let root = temp_root("apply");
    let install_dir = root.join("install");
    let staging = root.join("data").join("update").join("0.11.0");
    std::fs::create_dir_all(&install_dir).unwrap();
    write_file(&install_dir, "pipit.exe", b"old-exe");
    write_file(&install_dir, "pipit-plugin-host.exe", b"old-host");
    write_file(&install_dir, "plugin-packages/a.pipitpkg", b"old-a");
    write_file(&install_dir, "plugin-packages/keep.pipitpkg", b"keep");
    write_file(&install_dir, "pipit.exe.old", b"stale-backup");

    write_file(&staging, "pipit.exe", b"new-exe");
    write_file(&staging, "plugin-packages/a.pipitpkg", b"new-a");
    write_file(&staging, "plugin-packages/new.pipitpkg", b"new-plugin");
    write_staging_manifest(
        &staging,
        "0.11.0",
        &[
            ("pipit.exe", b"new-exe"),
            ("plugin-packages/a.pipitpkg", b"new-a"),
            ("plugin-packages/new.pipitpkg", b"new-plugin"),
        ],
    );

    let report = apply_staged(&staging, &install_dir).unwrap();
    assert_eq!(
        report.files,
        vec![
            "pipit.exe".to_owned(),
            "plugin-packages/a.pipitpkg".to_owned(),
            "plugin-packages/new.pipitpkg".to_owned(),
        ]
    );
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"new-exe"
    );
    assert_eq!(
        std::fs::read(install_dir.join("pipit-plugin-host.exe")).unwrap(),
        b"old-host"
    );
    assert_eq!(
        std::fs::read(install_dir.join("plugin-packages/a.pipitpkg")).unwrap(),
        b"new-a"
    );
    assert_eq!(
        std::fs::read(install_dir.join("plugin-packages/new.pipitpkg")).unwrap(),
        b"new-plugin"
    );
    assert_eq!(
        std::fs::read(install_dir.join("plugin-packages/keep.pipitpkg")).unwrap(),
        b"keep"
    );
    assert!(!install_dir.join("pipit.exe.old").exists());
    assert!(!install_dir.join("plugin-packages/a.pipitpkg.old").exists());
    assert!(!install_dir.join("pipit.exe.new").exists());
    assert!(!staging.exists());
}

#[test]
fn apply_staged_rolls_back_on_failure() {
    let root = temp_root("rollback");
    let install_dir = root.join("install");
    let staging = root.join("staging");
    std::fs::create_dir_all(&install_dir).unwrap();
    write_file(&install_dir, "pipit.exe", b"old-exe");
    // A regular file where a directory is required makes the second staged
    // file fail after the first one has already been applied.
    std::fs::write(install_dir.join("plugin-packages"), b"not-a-directory").unwrap();
    write_file(&staging, "pipit.exe", b"new-exe");
    write_file(&staging, "plugin-packages/a.pipitpkg", b"new-a");
    write_staging_manifest(
        &staging,
        "0.11.0",
        &[
            ("pipit.exe", b"new-exe"),
            ("plugin-packages/a.pipitpkg", b"new-a"),
        ],
    );

    let error = apply_staged(&staging, &install_dir).unwrap_err();
    assert!(error.contains("plugin-packages/a.pipitpkg"), "{error}");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe",
        "previous file must be restored from .old"
    );
    assert!(!install_dir.join("pipit.exe.old").exists());
    assert!(!install_dir.join("pipit.exe.new").exists());
    assert_eq!(
        std::fs::read(install_dir.join("plugin-packages")).unwrap(),
        b"not-a-directory"
    );
}

#[test]
fn apply_staged_rejects_unusable_staging_directories() {
    let root = temp_root("apply-invalid");
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).unwrap();

    assert!(apply_staged(&root.join("missing"), &install_dir).is_err());
    let not_a_dir = root.join("staging-file");
    std::fs::write(&not_a_dir, b"x").unwrap();
    assert!(apply_staged(&not_a_dir, &install_dir).is_err());
    assert!(apply_staged(&root.join("staging"), &root.join("missing-install")).is_err());

    // An empty staging directory has no payload files: nothing to apply, and
    // the directory is removed best-effort.
    let empty = root.join("empty-staging");
    std::fs::create_dir_all(&empty).unwrap();
    let report = apply_staged(&empty, &install_dir).unwrap();
    assert!(report.files.is_empty());
    assert!(!empty.exists());

    // A manifest-only leftover (payload files already moved) is also harmless.
    let manifest_only = root.join("0.11.0");
    std::fs::create_dir_all(&manifest_only).unwrap();
    write_staging_manifest(&manifest_only, "0.11.0", &[("pipit.exe", b"new-exe")]);
    let report = apply_staged(&manifest_only, &install_dir).unwrap();
    assert!(report.files.is_empty());
    assert!(!manifest_only.exists());
    assert!(!install_dir.join("pipit.exe").exists());

    // Metadata whose version disagrees with a version-named staging directory
    // is refused.
    let mismatched = root.join("0.12.0");
    write_file(&mismatched, "pipit.exe", b"new-exe");
    write_staging_manifest(&mismatched, "0.11.0", &[("pipit.exe", b"new-exe")]);
    let error = apply_staged(&mismatched, &install_dir).unwrap_err();
    assert!(error.contains("不一致"), "{error}");
    assert!(!install_dir.join("pipit.exe").exists());
}

#[test]
fn apply_staged_refuses_extra_missing_and_tampered_files() {
    let old_install = |label: &str| {
        let root = temp_root(label);
        let install_dir = root.join("install");
        std::fs::create_dir_all(&install_dir).unwrap();
        write_file(&install_dir, "pipit.exe", b"old-exe");
        (root, install_dir)
    };

    // Extra file not listed in the saved manifest.
    let (root, install_dir) = old_install("apply-extra");
    let staging = root.join("0.11.0");
    write_file(&staging, "pipit.exe", b"new-exe");
    write_file(&staging, "extra.txt", b"not-listed");
    write_staging_manifest(&staging, "0.11.0", &[("pipit.exe", b"new-exe")]);
    let error = apply_staged(&staging, &install_dir).unwrap_err();
    assert!(error.contains("清单之外"), "{error}");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe"
    );
    assert!(staging.exists());

    // Listed file missing from staging.
    let (root, install_dir) = old_install("apply-missing");
    let staging = root.join("0.11.0");
    write_file(&staging, "pipit.exe", b"new-exe");
    write_staging_manifest(
        &staging,
        "0.11.0",
        &[
            ("pipit.exe", b"new-exe"),
            ("plugin-packages/a.pipitpkg", b"new-a"),
        ],
    );
    let error = apply_staged(&staging, &install_dir).unwrap_err();
    assert!(error.contains("缺少清单中的文件"), "{error}");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe"
    );

    // Same-size file with different content fails SHA-256 verification.
    let (root, install_dir) = old_install("apply-hash");
    let staging = root.join("0.11.0");
    write_file(&staging, "pipit.exe", b"new-EXE");
    write_staging_manifest(&staging, "0.11.0", &[("pipit.exe", b"new-exe")]);
    let error = apply_staged(&staging, &install_dir).unwrap_err();
    assert!(error.contains("SHA-256"), "{error}");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe"
    );

    // Size mismatch fails size verification.
    let (root, install_dir) = old_install("apply-size");
    let staging = root.join("0.11.0");
    write_file(&staging, "pipit.exe", b"new-exe-longer");
    write_staging_manifest(&staging, "0.11.0", &[("pipit.exe", b"new-exe")]);
    let error = apply_staged(&staging, &install_dir).unwrap_err();
    assert!(error.contains("大小不匹配"), "{error}");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe"
    );
}

#[test]
fn startup_applies_verified_newer_staged_update() {
    let (root, host, _manifest) = update_fixture(
        "startup-apply",
        &[
            ("pipit.exe", b"new-exe"),
            (
                "plugin-packages/com.pipit.agent-sessions.pipitpkg",
                b"new-plugin",
            ),
        ],
    );
    let install_dir = root.join("install");
    write_file(&install_dir, "pipit.exe", b"old-exe");
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    let update_root = root.join("data").join("update");
    let staging = download_and_stage_with_host(&host, &check, &update_root).unwrap();
    assert!(staging.is_dir());

    let applied = apply_pending_staged_update("0.10.0", &update_root, &install_dir)
        .unwrap()
        .expect("staged newer update applies at startup");
    assert_eq!(
        applied,
        StartupApply {
            version: "0.11.0".to_owned(),
            files: 2,
        }
    );
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"new-exe"
    );
    assert_eq!(
        std::fs::read(install_dir.join("plugin-packages/com.pipit.agent-sessions.pipitpkg"))
            .unwrap(),
        b"new-plugin"
    );
    assert!(!staging.exists());

    // A second startup sees no staged update.
    assert_eq!(
        apply_pending_staged_update("0.11.0", &update_root, &install_dir).unwrap(),
        None
    );
    assert!(
        apply_pending_staged_update("0.10.0", &update_root, &install_dir)
            .unwrap()
            .is_none()
    );
}

#[test]
fn startup_ignores_missing_same_or_older_staged_updates() {
    let root = temp_root("startup-ignore");
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).unwrap();
    write_file(&install_dir, "pipit.exe", b"old-exe");
    let update_root = root.join("data").join("update");

    assert_eq!(
        apply_pending_staged_update("0.10.0", &update_root, &install_dir).unwrap(),
        None
    );

    let (fixture_root, host, _manifest) =
        update_fixture("startup-ignore-stage", &[("pipit.exe", b"new-exe")]);
    let fixture_install = fixture_root.join("install");
    write_file(&fixture_install, "pipit.exe", b"old-exe");
    let check = check_for_update_with_host(&host, &fixture_install, "0.10.0").unwrap();
    let staged_root = fixture_root.join("data").join("update");
    let staging = download_and_stage_with_host(&host, &check, &staged_root).unwrap();
    write_file(&staged_root, "notes.txt", b"ignore-file");
    write_file(&staged_root, "not-a-version/keep.txt", b"keep");

    // Same or older running version does not consume the staging directory.
    assert_eq!(
        apply_pending_staged_update("0.11.0", &staged_root, &fixture_install).unwrap(),
        None
    );
    assert_eq!(
        apply_pending_staged_update("0.12.0", &staged_root, &fixture_install).unwrap(),
        None
    );
    assert!(staging.exists());
    assert_eq!(
        std::fs::read(fixture_install.join("pipit.exe")).unwrap(),
        b"old-exe"
    );
    assert!(staged_root.join("not-a-version/keep.txt").is_file());
}

#[test]
fn startup_discards_tampered_or_mismatched_staged_update() {
    let (root, host, _manifest) = update_fixture("startup-tamper", &[("pipit.exe", b"new-exe")]);
    let install_dir = root.join("install");
    write_file(&install_dir, "pipit.exe", b"old-exe");
    let update_root = root.join("data").join("update");

    // Tamper a staged file (same size, different bytes).
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    let staging = download_and_stage_with_host(&host, &check, &update_root).unwrap();
    write_file(&staging, "pipit.exe", b"new-EXE");
    assert_eq!(
        apply_pending_staged_update("0.10.0", &update_root, &install_dir).unwrap(),
        None,
        "corrupt staging must not fail startup"
    );
    assert!(!staging.exists(), "corrupt staging directory is deleted");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe"
    );

    // Stage a fresh update, then make the staging directory name disagree with
    // the saved manifest version.
    let staging = download_and_stage_with_host(&host, &check, &update_root).unwrap();
    let renamed = update_root.join("0.12.0");
    std::fs::rename(&staging, &renamed).unwrap();
    assert_eq!(
        apply_pending_staged_update("0.10.0", &update_root, &install_dir).unwrap(),
        None
    );
    assert!(!renamed.exists(), "mismatched staging directory is deleted");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe"
    );
    assert_eq!(
        apply_pending_staged_update("0.10.0", &update_root, &install_dir).unwrap(),
        None,
        "no corrupt leftovers remain for later startups"
    );
}

#[test]
fn startup_discards_corrupt_highest_candidate_and_tries_lower() {
    let (root, host, _manifest) = update_fixture("startup-lower", &[("pipit.exe", b"new-exe")]);
    let install_dir = root.join("install");
    write_file(&install_dir, "pipit.exe", b"old-exe");
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    let update_root = root.join("data").join("update");
    let staging = download_and_stage_with_host(&host, &check, &update_root).unwrap();
    assert_eq!(staging.file_name().unwrap(), "0.11.0");

    // A higher-version directory with a payload but no metadata fails
    // verification and is removed; the verified 0.11.0 candidate then applies.
    let corrupt = update_root.join("0.12.0");
    write_file(&corrupt, "pipit.exe", b"corrupt-exe");
    let applied = apply_pending_staged_update("0.10.0", &update_root, &install_dir)
        .unwrap()
        .expect("lower verified staging applies");
    assert_eq!(
        applied,
        StartupApply {
            version: "0.11.0".to_owned(),
            files: 1,
        }
    );
    assert!(!corrupt.exists(), "corrupt higher candidate is deleted");
    assert!(!staging.exists(), "applied lower candidate is removed");
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"new-exe"
    );
}

#[test]
fn startup_ignores_manifest_only_staging_directory() {
    let root = temp_root("startup-manifest-only");
    let install_dir = root.join("install");
    write_file(&install_dir, "pipit.exe", b"old-exe");
    let update_root = root.join("data").join("update");
    let staging = update_root.join("0.11.0");
    std::fs::create_dir_all(&staging).unwrap();
    write_staging_manifest(&staging, "0.11.0", &[("pipit.exe", b"new-exe")]);

    assert_eq!(
        apply_pending_staged_update("0.10.0", &update_root, &install_dir).unwrap(),
        None
    );
    assert!(
        !staging.exists(),
        "manifest-only staging directory is removed"
    );
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"old-exe"
    );
}

#[test]
fn check_and_install_cli_outcomes_and_formatting() {
    let (root, host, manifest) = update_fixture(
        "cli",
        &[
            ("pipit.exe", b"new-exe"),
            (
                "plugin-packages/com.pipit.agent-sessions.pipitpkg",
                b"new-plugin",
            ),
        ],
    );
    let host = host.with_data_dir(root.join("data"));
    let install_dir = root.join("install");
    write_file(&install_dir, "pipit.exe", b"old-exe");

    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    let text = format_update_check(&check);
    assert!(text.contains("当前版本：0.10.0"), "{text}");
    assert!(text.contains("最新版本：0.11.0"), "{text}");
    assert!(text.contains("需下载 2 个文件"), "{text}");
    assert!(text.contains("pipit.exe（已修改，7 字节）"), "{text}");
    assert!(
        text.contains("plugin-packages/com.pipit.agent-sessions.pipitpkg（缺失，10 字节）"),
        "{text}"
    );

    let up_to_date_check = UpdateCheck {
        current_version: "0.11.0".to_owned(),
        latest_version: "0.11.0".to_owned(),
        tag: "v0.11.0".to_owned(),
        available: false,
        files: Vec::new(),
        unchanged_files: 2,
        total_bytes: 0,
    };
    let up_to_date_text = format_update_check(&up_to_date_check);
    assert!(
        up_to_date_text.contains("已是最新版本。"),
        "{up_to_date_text}"
    );

    let version_only = UpdateCheck {
        current_version: "0.10.0".to_owned(),
        latest_version: "0.11.0".to_owned(),
        tag: "v0.11.0".to_owned(),
        available: true,
        files: Vec::new(),
        unchanged_files: 2,
        total_bytes: 0,
    };
    assert!(
        format_update_check(&version_only).contains("无需下载文件"),
        "{}",
        format_update_check(&version_only)
    );

    let outcome =
        run_update_cli_with_host(&host, UpdateSubcommand::Check, &install_dir, "0.10.0").unwrap();
    assert_eq!(outcome, UpdateCommandOutcome::UpdateAvailable);

    let outcome =
        run_update_cli_with_host(&host, UpdateSubcommand::Install, &install_dir, "0.10.0").unwrap();
    assert_eq!(outcome, UpdateCommandOutcome::Installed);
    assert_eq!(
        std::fs::read(install_dir.join("pipit.exe")).unwrap(),
        b"new-exe"
    );
    assert_eq!(
        std::fs::read(install_dir.join("plugin-packages/com.pipit.agent-sessions.pipitpkg"))
            .unwrap(),
        b"new-plugin"
    );
    assert!(
        !root.join("data").join("update").join("0.11.0").exists(),
        "staging directory is removed after apply"
    );
    assert_eq!(manifest.version, "0.11.0");

    let outcome =
        run_update_cli_with_host(&host, UpdateSubcommand::Check, &install_dir, "0.11.0").unwrap();
    assert_eq!(outcome, UpdateCommandOutcome::UpToDate);
    let outcome =
        run_update_cli_with_host(&host, UpdateSubcommand::Install, &install_dir, "0.11.0").unwrap();
    assert_eq!(outcome, UpdateCommandOutcome::UpToDate);

    // Install without a data directory fails before downloading anything.
    let host_without_data =
        FakeHost::new().respond(MANIFEST_URL, 200, manifest.format().into_bytes());
    let error = run_update_cli_with_host(
        &host_without_data,
        UpdateSubcommand::Install,
        &install_dir,
        "0.10.0",
    )
    .unwrap_err();
    assert!(error.contains("数据目录"), "{error}");
}

#[test]
fn update_phase_maps_to_about_page_ui_states() {
    assert_eq!(format_update_size(512), "512 B");
    assert_eq!(format_update_size(1536), "1.5 KB");
    assert_eq!(format_update_size(2 * 1024 * 1024 + 512 * 1024), "2.5 MB");
    assert_eq!(
        staging_dir_for(Path::new("data/update"), "0.11.0"),
        Path::new("data/update/0.11.0")
    );

    assert_eq!(platform_supported(), cfg!(target_os = "windows"));
    assert_eq!(
        UpdatePhase::initial(),
        if platform_supported() {
            UpdatePhase::Idle
        } else {
            UpdatePhase::Unsupported
        }
    );

    let idle = UpdatePhase::Idle.ui_snapshot();
    assert_eq!(idle.status, "尚未检查更新");
    assert!(idle.supported);
    assert!(!idle.busy && !idle.available && !idle.downloading && !idle.staged && !idle.error);

    let unsupported = UpdatePhase::Unsupported.ui_snapshot();
    assert_eq!(unsupported.status, "当前平台暂不支持自动更新");
    assert!(!unsupported.supported);
    assert!(
        !unsupported.busy
            && !unsupported.available
            && !unsupported.downloading
            && !unsupported.staged
            && !unsupported.error
    );
    assert!(!UpdatePhase::Unsupported.is_busy());

    let checking = UpdatePhase::Checking.ui_snapshot();
    assert!(checking.busy);
    assert!(checking.status.contains("正在检查更新"));

    let available_summary = UpdateCheckSummary {
        current_version: "0.10.0".to_owned(),
        latest_version: "0.11.0".to_owned(),
        tag: "v0.11.0".to_owned(),
        available: true,
        file_count: 3,
        total_bytes: 2 * 1024 * 1024 + 512 * 1024,
    };
    let available = UpdatePhase::Available(available_summary.clone()).ui_snapshot();
    assert_eq!(
        available.status,
        "发现新版本 v0.11.0（当前 v0.10.0）· 3 个文件 · 2.5 MB"
    );
    assert!(available.available);
    assert!(!available.busy && !available.staged && !available.error);

    let downloading = UpdatePhase::Downloading(available_summary.clone()).ui_snapshot();
    assert!(downloading.busy && downloading.downloading);
    assert!(!downloading.available && !downloading.staged && !downloading.error);
    assert!(
        downloading.status.contains("正在下载"),
        "{}",
        downloading.status
    );

    let staged = UpdatePhase::Staged {
        version: "0.11.0".to_owned(),
        files: 2,
    }
    .ui_snapshot();
    assert!(staged.staged);
    assert!(
        staged.status.contains("更新已就绪，重启后生效"),
        "{}",
        staged.status
    );
    assert!(!staged.busy && !staged.available && !staged.error);

    let up_to_date = UpdatePhase::UpToDate(UpdateCheckSummary {
        available: false,
        file_count: 0,
        total_bytes: 0,
        ..available_summary.clone()
    })
    .ui_snapshot();
    assert_eq!(up_to_date.status, "已是最新版本 v0.10.0");
    assert!(!up_to_date.available && !up_to_date.busy && !up_to_date.error);

    let failed = UpdatePhase::check_failed("超时").ui_snapshot();
    assert_eq!(failed.status, "检查更新失败：超时");
    assert!(failed.error && !failed.busy);
    assert_eq!(
        UpdatePhase::install_failed("HTTP 500").ui_snapshot().status,
        "下载更新失败：HTTP 500"
    );
    assert_eq!(
        UpdatePhase::apply_failed("无法写入").ui_snapshot().status,
        "应用更新失败：无法写入"
    );
    assert!(
        UpdatePhase::restart_failed("拒绝访问")
            .ui_snapshot()
            .status
            .contains("请手动重启 Pipit")
    );

    // Check/install worker results map back into the phase state machine.
    let up_to_date_summary = UpdateCheckSummary {
        available: false,
        file_count: 0,
        total_bytes: 0,
        ..available_summary.clone()
    };
    assert_eq!(
        UpdatePhase::from_check_result(Ok(available_summary.clone())),
        UpdatePhase::Available(available_summary.clone())
    );
    assert_eq!(
        UpdatePhase::from_check_result(Ok(up_to_date_summary.clone())),
        UpdatePhase::UpToDate(up_to_date_summary)
    );
    assert_eq!(
        UpdatePhase::from_check_result(Err("离线".to_owned())),
        UpdatePhase::check_failed("离线")
    );
    let staged_phase = UpdatePhase::Staged {
        version: "0.11.0".to_owned(),
        files: 2,
    };
    // A stale check result for the same release must keep Staged.
    assert_eq!(
        staged_phase
            .clone()
            .after_check_result(Ok(available_summary.clone())),
        staged_phase
    );
    assert_eq!(
        staged_phase
            .clone()
            .after_check_result(Err("离线".to_owned())),
        staged_phase
    );
    assert_eq!(
        staged_phase
            .clone()
            .after_check_result(Ok(UpdateCheckSummary {
                current_version: "0.10.0".to_owned(),
                latest_version: "0.12.0".to_owned(),
                tag: "v0.12.0".to_owned(),
                available: true,
                file_count: 1,
                total_bytes: 1,
            })),
        UpdatePhase::Available(UpdateCheckSummary {
            current_version: "0.10.0".to_owned(),
            latest_version: "0.12.0".to_owned(),
            tag: "v0.12.0".to_owned(),
            available: true,
            file_count: 1,
            total_bytes: 1,
        })
    );
    assert_eq!(
        UpdatePhase::Idle.after_check_result(Ok(available_summary.clone())),
        UpdatePhase::Available(available_summary.clone())
    );
    assert_eq!(
        UpdatePhase::from_install_result(Ok(UpdateInstallSummary {
            version: "0.11.0".to_owned(),
            files: 2,
        })),
        staged_phase
    );
    assert_eq!(
        UpdatePhase::from_install_result(Err("HTTP 403".to_owned())),
        UpdatePhase::install_failed("HTTP 403")
    );
    assert!(UpdatePhase::Checking.is_busy());
    assert!(
        UpdatePhase::Downloading(UpdateCheckSummary {
            current_version: "0.10.0".to_owned(),
            latest_version: "0.11.0".to_owned(),
            tag: "v0.11.0".to_owned(),
            available: true,
            file_count: 1,
            total_bytes: 1,
        })
        .is_busy()
    );
    assert!(!UpdatePhase::Idle.is_busy());
    assert!(
        !UpdatePhase::Staged {
            version: "0.11.0".to_owned(),
            files: 1
        }
        .is_busy()
    );
}

#[test]
fn update_check_summary_reflects_plan_without_paths() {
    let (root, host, _manifest) = update_fixture("summary", &[("pipit.exe", b"new-exe")]);
    let install_dir = root.join("install");
    write_file(&install_dir, "pipit.exe", b"old-exe");
    let check = check_for_update_with_host(&host, &install_dir, "0.10.0").unwrap();
    let summary = check.summary();
    assert_eq!(summary.current_version, "0.10.0");
    assert_eq!(summary.latest_version, "0.11.0");
    assert_eq!(summary.tag, "v0.11.0");
    assert!(summary.available);
    assert_eq!(summary.file_count, 1);
    assert_eq!(summary.total_bytes, 7);
    assert_eq!(
        UpdatePhase::from_check(&check),
        UpdatePhase::Available(summary)
    );
}
