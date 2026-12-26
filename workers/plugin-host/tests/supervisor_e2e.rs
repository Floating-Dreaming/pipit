use std::{collections::HashMap, fs, path::PathBuf, time::Duration};

#[cfg(windows)]
use std::path::Path;

use pipit_capability_broker::{CapabilityBroker, HttpTransport, NullActionSink, NullHttpTransport};
use pipit_plugin_supervisor::{PluginSupervisor, SupervisorConfig};
use pipit_protocol::plugin::PluginPermissions;

fn worker_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pipit-plugin-host"))
}

/// Minimal hand-assembled valid WASM binary implementing:
/// - `memory` (1 page)
/// - `pipit_alloc(len) -> ptr` (bump allocator starting at offset 256)
/// - `pipit_query(ptr, len) -> packed (ptr<<32)|len` returning 1 item ("Hello WASM")
/// - `pipit_execute(ptr, len) -> packed` returning status "executed"
fn hello_wasm_module() -> Vec<u8> {
    let mut payload = Vec::<u8>::new();
    // QueryResult wire format: [count=1u16][id][title][subtitle][icon_kind][action_kind][action_value]
    payload.extend_from_slice(&1u16.to_le_bytes());
    for s in [
        "item1",
        "Hello WASM",
        "From isolated worker",
        "code",
        "copy_text",
        "wasm-ok",
        "",
    ] {
        payload.extend_from_slice(&(s.len() as u32).to_le_bytes());
        payload.extend_from_slice(s.as_bytes());
    }

    let mut exec_payload = Vec::<u8>::new();
    let status = "executed";
    exec_payload.extend_from_slice(&(status.len() as u32).to_le_bytes());
    exec_payload.extend_from_slice(status.as_bytes());
    exec_payload.extend_from_slice(&[0u8, 0u8, 0u8, 0u8]); // 4 None Option<String>

    build_wasm_module(1, &payload, &exec_payload, QueryBehavior::ReturnData)
}

fn infinite_loop_wasm_module() -> Vec<u8> {
    build_wasm_module(1, &[], &[], QueryBehavior::Loop)
}

fn memory_bomb_wasm_module() -> Vec<u8> {
    build_wasm_module(1, &[], &[], QueryBehavior::GrowBomb)
}

fn slow_http_host_call() -> Vec<u8> {
    let mut request = vec![5];
    for value in ["GET", "https://example.com/"] {
        request.extend_from_slice(&(value.len() as u32).to_le_bytes());
        request.extend_from_slice(value.as_bytes());
    }
    request.extend_from_slice(&0u32.to_le_bytes());
    request
}

#[test]
fn host_call_fixture_is_valid_wasm() {
    let host_call = slow_http_host_call();
    let wasm = build_wasm_module(1, &host_call, &[], QueryBehavior::HostCall);
    let mut config = wasmi::Config::default();
    config.consume_fuel(true);
    wasmi::Module::new(&wasmi::Engine::new(&config), &wasm)
        .expect("host-call fixture must validate");
}

struct SlowHttpTransport;

impl HttpTransport for SlowHttpTransport {
    fn send(
        &mut self,
        _method: &str,
        _url: &str,
        _body: &[u8],
        _content_type: Option<&str>,
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        std::thread::sleep(Duration::from_millis(150));
        Ok((200, Vec::new()))
    }
}

struct FixedDelayHttpTransport(Duration);

impl HttpTransport for FixedDelayHttpTransport {
    fn send(
        &mut self,
        _method: &str,
        _url: &str,
        _body: &[u8],
        _content_type: Option<&str>,
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        std::thread::sleep(self.0);
        Ok((200, Vec::new()))
    }
}

fn host_call_wasm() -> Vec<u8> {
    let host_call = slow_http_host_call();
    build_wasm_module(1, &host_call, &[], QueryBehavior::HostCall)
}

fn network_permissions() -> PluginPermissions {
    PluginPermissions {
        network: vec!["example.com".into()],
        ..Default::default()
    }
}

fn delay_broker(
    dir: &std::path::Path,
    plugin_id: &str,
    delay: Duration,
) -> CapabilityBroker<FixedDelayHttpTransport, NullActionSink> {
    CapabilityBroker::new(
        plugin_id.to_owned(),
        network_permissions(),
        HashMap::new(),
        dir.to_path_buf(),
        FixedDelayHttpTransport(delay),
        NullActionSink,
    )
}

#[derive(Clone, Copy)]
enum QueryBehavior {
    ReturnData,
    Loop,
    GrowBomb,
    HostCall,
}

fn write_uleb(buf: &mut Vec<u8>, mut val: u32) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn push_section(wasm: &mut Vec<u8>, id: u8, body: &[u8]) {
    wasm.push(id);
    write_uleb(wasm, body.len() as u32);
    wasm.extend_from_slice(body);
}

fn build_wasm_module(
    init_pages: u32,
    query_data: &[u8],
    exec_data: &[u8],
    query_behavior: QueryBehavior,
) -> Vec<u8> {
    let mut wasm = b"\0asm\x01\0\0\0".to_vec();

    // Type section (1):
    // 0: (i32) -> i32      (pipit_alloc)
    // 1: (i32, i32) -> i64 (pipit_query / pipit_execute)
    let mut types = vec![2, 0x60, 1, 0x7F, 1, 0x7F, 0x60, 2, 0x7F, 0x7F, 1, 0x7E];
    push_section(&mut wasm, 1, &types);
    types.clear();

    let imported_functions = match query_behavior {
        QueryBehavior::HostCall => {
            let import = b"\x01\x05pipit\x09host_call\x00\x01";
            push_section(&mut wasm, 2, import);
            1u8
        }
        _ => 0,
    };

    // Function section (3): 3 functions (types 0, 1, 1)
    push_section(&mut wasm, 3, &[3, 0, 1, 1]);

    // Memory section (5): 1 memory with min=init_pages
    let mut mem = vec![1, 0x00];
    write_uleb(&mut mem, init_pages);
    push_section(&mut wasm, 5, &mem);

    // Export section (7)
    let mut exp = vec![4];
    for (name, kind, idx) in [
        ("memory", 2u8, 0u8),
        ("pipit_alloc", 0, imported_functions),
        ("pipit_query", 0, imported_functions + 1),
        ("pipit_execute", 0, imported_functions + 2),
    ] {
        write_uleb(&mut exp, name.len() as u32);
        exp.extend_from_slice(name.as_bytes());
        exp.push(kind);
        exp.push(idx);
    }
    push_section(&mut wasm, 7, &exp);

    // Code section (10)
    let q_ptr = 1024u32;
    let e_ptr = 2048u32;

    // func 0: pipit_alloc(_) -> 4096
    let mut f0 = vec![0]; // 0 locals
    f0.push(0x41);
    write_uleb(&mut f0, 4096);
    f0.push(0x0B);

    // func 1: pipit_query
    let mut f1 = vec![0];
    match query_behavior {
        QueryBehavior::Loop => {
            // loop br 0 end; i64.const 0
            f1.extend_from_slice(&[0x03, 0x40, 0x0C, 0x00, 0x0B, 0x42, 0x00]);
        }
        QueryBehavior::GrowBomb => {
            // memory.grow(512) -> drop; i64.const -1
            f1.push(0x41);
            write_uleb(&mut f1, 512);
            f1.extend_from_slice(&[0x40, 0x00]); // memory.grow 0
            f1.extend_from_slice(&[0x41, 0x00, 0x48]); // i32.lt_s (if grow returned -1)
            f1.extend_from_slice(&[0x04, 0x40, 0x00, 0x0B]); // if unreachable end
            f1.extend_from_slice(&[0x42, 0x00]);
        }
        QueryBehavior::HostCall => {
            f1.push(0x41);
            write_uleb(&mut f1, q_ptr);
            f1.push(0x41);
            write_uleb(&mut f1, query_data.len() as u32);
            f1.extend_from_slice(&[0x10, 0x00, 0x1A, 0x42, 0x00]);
        }
        QueryBehavior::ReturnData => {
            let packed = ((q_ptr as u64) << 32) | (query_data.len() as u64);
            f1.push(0x42);
            write_uleb_i64(&mut f1, packed as i64);
        }
    }
    f1.push(0x0B);

    // func 2: pipit_execute
    let mut f2 = vec![0];
    let e_packed = ((e_ptr as u64) << 32) | (exec_data.len() as u64);
    f2.push(0x42);
    write_uleb_i64(&mut f2, e_packed as i64);
    f2.push(0x0B);

    let mut code = vec![3];
    for f in [f0, f1, f2] {
        write_uleb(&mut code, f.len() as u32);
        code.extend_from_slice(&f);
    }
    push_section(&mut wasm, 10, &code);

    // Data section (11)
    let mut data = vec![2];
    // segment 0: query_data at q_ptr
    data.push(0);
    data.push(0x41);
    write_uleb(&mut data, q_ptr);
    data.push(0x0B);
    write_uleb(&mut data, query_data.len() as u32);
    data.extend_from_slice(query_data);
    // segment 1: exec_data at e_ptr
    data.push(0);
    data.push(0x41);
    write_uleb(&mut data, e_ptr);
    data.push(0x0B);
    write_uleb(&mut data, exec_data.len() as u32);
    data.extend_from_slice(exec_data);
    push_section(&mut wasm, 11, &data);

    wasm
}

fn write_uleb_i64(buf: &mut Vec<u8>, mut val: i64) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        if !done {
            byte |= 0x80;
        }
        buf.push(byte);
        if done {
            break;
        }
    }
}

#[test]
fn real_wasm_worker_executes_query_action_and_unloads_cleanly() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-ok-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut sup = PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_millis(50),
        query_timeout: Duration::from_secs(3),
        execute_timeout: Duration::from_secs(3),
        max_active_workers: 2,
        breaker_threshold: 3,
        breaker_cooldown: Duration::from_secs(10),
    });
    let mut broker = CapabilityBroker::new(
        "com.test.hello".into(),
        PluginPermissions::default(),
        HashMap::new(),
        dir.clone(),
        NullHttpTransport,
        NullActionSink,
    );

    let wasm = hello_wasm_module();
    let generation = sup.next_generation("com.test.hello");
    let items = sup
        .query(
            "com.test.hello",
            pipit_plugin_supervisor::WorkerSource::Wasm(&wasm),
            4,
            &PluginPermissions::default(),
            &[],
            generation,
            "hello",
            "hi",
            10,
            None,
            &mut broker,
        )
        .expect("query succeeds");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "Hello WASM");
    assert_eq!(sup.active_worker_count(), 1);

    let outcome = sup
        .execute(
            "com.test.hello",
            pipit_plugin_supervisor::WorkerSource::Wasm(&wasm),
            4,
            &PluginPermissions::default(),
            &[],
            generation + 1,
            "run",
            "arg",
            &mut broker,
        )
        .expect("execute succeeds");
    assert_eq!(outcome.status, "executed");

    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(sup.reap_idle(), 1);
    assert_eq!(sup.active_worker_count(), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hostile_wasm_plugins_trap_and_trip_circuit_breaker() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-hostile-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut sup = PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_secs(30),
        query_timeout: Duration::from_secs(2),
        execute_timeout: Duration::from_secs(2),
        max_active_workers: 2,
        breaker_threshold: 3,
        breaker_cooldown: Duration::from_secs(30),
    });
    let mut broker = CapabilityBroker::new(
        "com.test.evil".into(),
        PluginPermissions::default(),
        HashMap::new(),
        dir.clone(),
        NullHttpTransport,
        NullActionSink,
    );

    let loop_wasm = infinite_loop_wasm_module();
    for _ in 0..3 {
        let generation = sup.next_generation("com.test.loop");
        assert!(
            sup.query(
                "com.test.loop",
                pipit_plugin_supervisor::WorkerSource::Wasm(&loop_wasm),
                4,
                &PluginPermissions::default(),
                &[],
                generation,
                "s",
                "q",
                5,
                None,
                &mut broker,
            )
            .is_err()
        );
    }
    assert!(sup.is_breaker_open("com.test.loop"));

    let bomb_wasm = memory_bomb_wasm_module();
    let generation = sup.next_generation("com.test.bomb");
    assert!(
        sup.query(
            "com.test.bomb",
            pipit_plugin_supervisor::WorkerSource::Wasm(&bomb_wasm),
            4,
            &PluginPermissions::default(),
            &[],
            generation,
            "s",
            "q",
            5,
            None,
            &mut broker,
        )
        .is_err()
    );

    sup.unload_all();
    assert_eq!(sup.active_worker_count(), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cancellation_kills_worker_without_tripping_breaker() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-cancel-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut sup = PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_secs(30),
        query_timeout: Duration::from_secs(2),
        execute_timeout: Duration::from_secs(2),
        max_active_workers: 1,
        breaker_threshold: 1,
        breaker_cooldown: Duration::from_secs(30),
    });
    let mut broker = CapabilityBroker::new(
        "com.test.cancel".into(),
        PluginPermissions {
            network: vec!["example.com".into()],
            ..Default::default()
        },
        HashMap::new(),
        dir.clone(),
        SlowHttpTransport,
        NullActionSink,
    );
    let host_call = slow_http_host_call();
    let wasm = build_wasm_module(1, &host_call, &[], QueryBehavior::HostCall);
    let started = std::time::Instant::now();
    let generation = sup.next_generation("com.test.cancel");
    let result = sup.query_cancellable(
        "com.test.cancel",
        pipit_plugin_supervisor::WorkerSource::Wasm(&wasm),
        4,
        &PluginPermissions::default(),
        &[],
        generation,
        "s",
        "q",
        5,
        None,
        &mut broker,
        &|| started.elapsed() >= Duration::from_millis(50),
    );
    let error = result.expect_err("a cancelled host-call query must return an error");
    assert!(
        error.contains("cancelled"),
        "query should exit through cancellation: {error}"
    );
    assert!(
        !sup.is_breaker_open("com.test.cancel"),
        "cancellation opened the breaker: {error}"
    );
    assert_eq!(sup.active_worker_count(), 0);
    let _ = fs::remove_dir_all(&dir);
}

fn supervisor_with_timeout(query_timeout: Duration) -> PluginSupervisor {
    PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_secs(30),
        query_timeout,
        execute_timeout: Duration::from_secs(2),
        max_active_workers: 1,
        breaker_threshold: 10,
        breaker_cooldown: Duration::from_secs(30),
    })
}

#[test]
fn query_timeout_override_and_config_default_both_apply() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-timeout-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut broker = delay_broker(&dir, "com.test.loop", Duration::from_millis(250));
    let host_call_wasm = host_call_wasm();
    let permissions = network_permissions();

    // Config default is generous (3s); the per-call override cuts it to 100ms
    // so the 250ms host call cannot finish in time.
    let mut sup = supervisor_with_timeout(Duration::from_secs(3));
    let started = std::time::Instant::now();
    let error = sup
        .query(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            1,
            "s",
            "q",
            5,
            Some(Duration::from_millis(100)),
            &mut broker,
        )
        .expect_err("slow query must time out");
    assert!(error.contains("超时"), "{error}");
    assert!(
        started.elapsed() < Duration::from_millis(2500),
        "override timeout was not applied: {:?}",
        started.elapsed()
    );

    // Omitting the override falls back to the configured 100ms default (a
    // hardcoded 3s fallback would let the 250ms host call succeed).
    let mut sup = supervisor_with_timeout(Duration::from_millis(100));
    let started = std::time::Instant::now();
    let error = sup
        .query(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            1,
            "s",
            "q",
            5,
            None,
            &mut broker,
        )
        .expect_err("slow query must time out");
    assert!(error.contains("超时"), "{error}");
    assert!(
        started.elapsed() < Duration::from_millis(2500),
        "configured query timeout was not used as fallback: {:?}",
        started.elapsed()
    );
    sup.unload_all();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn three_real_timeouts_open_breaker_and_reset_or_unload_clears_it() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-breaker-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut broker = delay_broker(&dir, "com.test.loop", Duration::from_millis(200));
    let host_call_wasm = host_call_wasm();
    let permissions = network_permissions();
    let mut sup = PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_secs(30),
        query_timeout: Duration::from_millis(100),
        execute_timeout: Duration::from_secs(2),
        max_active_workers: 1,
        breaker_threshold: 3,
        breaker_cooldown: Duration::from_secs(30),
    });
    for generation in 1..=3 {
        let error = sup
            .query(
                "com.test.loop",
                pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
                4,
                &permissions,
                &[],
                generation,
                "s",
                "q",
                5,
                None,
                &mut broker,
            )
            .expect_err("slow query must time out");
        assert!(error.contains("超时"), "{error}");
    }
    assert!(sup.is_breaker_open("com.test.loop"));
    let error = sup
        .query(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            4,
            "s",
            "q",
            5,
            None,
            &mut broker,
        )
        .expect_err("open breaker must reject calls");
    assert_eq!(error, "该插件因连续失败已暂时熔断，请稍后重试");

    sup.reset_breaker("com.test.loop");
    assert!(!sup.is_breaker_open("com.test.loop"));
    let error = sup
        .query(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            5,
            "s",
            "q",
            5,
            None,
            &mut broker,
        )
        .expect_err("reset breaker allows a new attempt");
    assert!(error.contains("超时"), "{error}");

    for generation in 6..=8 {
        let _ = sup.query(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            generation,
            "s",
            "q",
            5,
            None,
            &mut broker,
        );
    }
    assert!(sup.is_breaker_open("com.test.loop"));
    sup.unload_plugin("com.test.loop");
    assert!(
        !sup.is_breaker_open("com.test.loop"),
        "unload_plugin clears the breaker like before"
    );
    sup.unload_all();

    // Worker protocol/Error responses also count as failures.
    let bomb_wasm = memory_bomb_wasm_module();
    let mut sup = PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_secs(30),
        query_timeout: Duration::from_secs(2),
        execute_timeout: Duration::from_secs(2),
        max_active_workers: 1,
        breaker_threshold: 1,
        breaker_cooldown: Duration::from_secs(30),
    });
    let error = sup
        .query(
            "com.test.bomb",
            pipit_plugin_supervisor::WorkerSource::Wasm(&bomb_wasm),
            4,
            &PluginPermissions::default(),
            &[],
            1,
            "s",
            "q",
            5,
            None,
            &mut broker,
        )
        .expect_err("trapping worker returns an error");
    assert!(!error.is_empty());
    assert!(
        sup.is_breaker_open("com.test.bomb"),
        "worker Error response must count as a breaker failure"
    );
    sup.unload_all();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn breaker_cooldown_expires_after_configured_window() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-cooldown-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut broker = delay_broker(&dir, "com.test.loop", Duration::from_millis(200));
    let host_call_wasm = host_call_wasm();
    let permissions = network_permissions();
    let mut sup = PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_secs(30),
        query_timeout: Duration::from_millis(120),
        execute_timeout: Duration::from_secs(2),
        max_active_workers: 1,
        breaker_threshold: 1,
        breaker_cooldown: Duration::from_millis(300),
    });
    let error = sup
        .query(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            1,
            "s",
            "q",
            5,
            None,
            &mut broker,
        )
        .expect_err("slow query must time out");
    assert!(error.contains("超时"), "{error}");
    assert!(sup.is_breaker_open("com.test.loop"));
    std::thread::sleep(Duration::from_millis(350));
    assert!(!sup.is_breaker_open("com.test.loop"));
    let error = sup
        .query(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            2,
            "s",
            "q",
            5,
            None,
            &mut broker,
        )
        .expect_err("cooldown expiry allows a new call");
    assert!(error.contains("超时"), "{error}");
    sup.unload_all();
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(windows)]
const MOCK_NATIVE_WORKER_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$script:stdin = [Console]::OpenStandardInput()
$script:stdout = [Console]::OpenStandardOutput()

function Read-Exact([int]$count) {
  $buf = New-Object byte[] $count
  $offset = 0
  while ($offset -lt $count) {
    $n = $script:stdin.Read($buf, $offset, $count - $offset)
    if ($n -le 0) { return $null }
    $offset += $n
  }
  return ,$buf
}

function Read-Frame {
  $lenBytes = Read-Exact 4
  if ($null -eq $lenBytes) { return $null }
  $len = [BitConverter]::ToUInt32($lenBytes, 0)
  return ,(Read-Exact ([int]$len))
}

function Add-U16($list, [uint16]$value) {
  $list.AddRange([BitConverter]::GetBytes($value))
}

function Add-U64($list, [uint64]$value) {
  $list.AddRange([BitConverter]::GetBytes($value))
}

function Add-Str($list, [string]$value) {
  $bytes = [System.Text.Encoding]::UTF8.GetBytes($value)
  $list.AddRange([BitConverter]::GetBytes([uint32]$bytes.Length))
  $list.AddRange($bytes)
}

function Write-Frame([byte[]]$payload) {
  $header = [BitConverter]::GetBytes([uint32]$payload.Length)
  $script:stdout.Write($header, 0, 4)
  $script:stdout.Write($payload, 0, $payload.Length)
  $script:stdout.Flush()
}

$init = Read-Frame
if ($null -eq $init) { exit 0 }
$version = [BitConverter]::ToUInt16($init, 0)

$ready = New-Object System.Collections.Generic.List[byte]
Add-U16 $ready $version
$ready.Add([byte]1)
Write-Frame $ready.ToArray()

while ($true) {
  $frame = Read-Frame
  if ($null -eq $frame) { break }
  $frameVersion = [BitConverter]::ToUInt16($frame, 0)
  $tag = $frame[2]
  if ($tag -eq 5) { break }
  if ($tag -eq 2) {
    $generation = [BitConverter]::ToUInt64($frame, 3)
    $reply = New-Object System.Collections.Generic.List[byte]
    Add-U16 $reply $frameVersion
    $reply.Add([byte]2)
    Add-U64 $reply $generation
    Add-U16 $reply ([uint16]1)
    Add-Str $reply 'native-item'
    Add-Str $reply ('rpc-v' + $frameVersion)
    Add-Str $reply ''
    Add-Str $reply 'code'
    Add-Str $reply 'copy_text'
    Add-Str $reply 'ok'
    Add-Str $reply ''
    if ($frameVersion -eq 4) {
      Add-U16 $reply ([uint16]0)
      $reply.Add([byte]0)
    }
    Write-Frame $reply.ToArray()
  }
}
"#;

#[cfg(windows)]
fn write_mock_native_worker(dir: &Path) -> PathBuf {
    let script_path = dir.join("mock_native_worker.ps1");
    fs::write(&script_path, MOCK_NATIVE_WORKER_SCRIPT).unwrap();
    let cmd_path = dir.join("mock_native_worker.cmd");
    let cmd = format!(
        "@echo off\r\n\"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\"\r\n",
        script_path.display()
    );
    fs::write(&cmd_path, cmd).unwrap();
    cmd_path
}

#[cfg(windows)]
#[test]
fn native_worker_receives_rpc_version_negotiated_from_manifest_version() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-native-rpc-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let worker = write_mock_native_worker(&dir);
    for (manifest_version, expected_title) in [(4u16, "rpc-v3"), (5u16, "rpc-v4")] {
        let mut sup = PluginSupervisor::new(SupervisorConfig {
            worker_binary: worker_bin(),
            idle_timeout: Duration::from_secs(30),
            query_timeout: Duration::from_secs(15),
            execute_timeout: Duration::from_secs(5),
            max_active_workers: 1,
            breaker_threshold: 3,
            breaker_cooldown: Duration::from_secs(30),
        });
        let plugin_id = format!("com.test.native-v{manifest_version}");
        let mut broker = CapabilityBroker::new(
            plugin_id.clone(),
            PluginPermissions::default(),
            HashMap::new(),
            dir.clone(),
            NullHttpTransport,
            NullActionSink,
        );
        let generation = sup.next_generation(&plugin_id);
        let items = sup
            .query(
                &plugin_id,
                pipit_plugin_supervisor::WorkerSource::Native(&worker),
                manifest_version,
                &PluginPermissions::default(),
                &[],
                generation,
                "s",
                "q",
                5,
                None,
                &mut broker,
            )
            .expect("mock native worker query succeeds");
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].title, expected_title,
            "native manifest v{manifest_version} must receive {expected_title} frames"
        );
        sup.unload_plugin(&plugin_id);
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn repeated_cancellation_never_trips_a_single_failure_breaker() {
    let dir = std::env::temp_dir().join(format!("pipit-sup-cancel-breaker-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut broker = delay_broker(&dir, "com.test.loop", Duration::from_millis(100));
    let host_call_wasm = host_call_wasm();
    let permissions = network_permissions();
    let mut sup = PluginSupervisor::new(SupervisorConfig {
        worker_binary: worker_bin(),
        idle_timeout: Duration::from_secs(30),
        query_timeout: Duration::from_secs(2),
        execute_timeout: Duration::from_secs(2),
        max_active_workers: 1,
        breaker_threshold: 1,
        breaker_cooldown: Duration::from_secs(30),
    });
    for generation in 1..=3 {
        let started = std::time::Instant::now();
        let result = sup.query_cancellable(
            "com.test.loop",
            pipit_plugin_supervisor::WorkerSource::Wasm(&host_call_wasm),
            4,
            &permissions,
            &[],
            generation,
            "s",
            "q",
            5,
            None,
            &mut broker,
            &|| started.elapsed() >= Duration::from_millis(30),
        );
        let error = result.expect_err("cancelled query must return an error");
        assert!(error.contains("cancelled"), "{error}");
        assert!(
            !sup.is_breaker_open("com.test.loop"),
            "cancellation must not record a breaker failure: {error}"
        );
        assert_eq!(sup.active_worker_count(), 0);
    }
    sup.unload_all();
    let _ = fs::remove_dir_all(&dir);
}
