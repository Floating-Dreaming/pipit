use std::{collections::HashMap, fs, path::PathBuf, time::Duration};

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
            &PluginPermissions::default(),
            &[],
            generation,
            "hello",
            "hi",
            10,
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
                &PluginPermissions::default(),
                &[],
                generation,
                "s",
                "q",
                5,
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
            &PluginPermissions::default(),
            &[],
            generation,
            "s",
            "q",
            5,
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
        &PluginPermissions::default(),
        &[],
        generation,
        "s",
        "q",
        5,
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
