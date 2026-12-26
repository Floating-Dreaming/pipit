//! Deterministic fuzz-style robustness tests for the protocol parsers.
//!
//! No external fuzzing dependency is used: a tiny xorshift64 PRNG drives
//! grammar-biased random inputs and mutations of valid seeds. Every test
//! asserts that untrusted inputs never panic and that accepted values respect
//! the protocol's documented bounds.

use pipit_protocol::archive::{
    MAX_ARCHIVE_BYTES, MAX_ASSET_BYTES, MAX_MANIFEST_BYTES, MAX_NATIVE_BYTES,
    MAX_TOTAL_UNCOMPRESSED, MAX_WASM_BYTES, create_stored_zip, is_zip_archive,
    read_package_archive,
};
use pipit_protocol::native::MAX_NATIVE_TARGETS;
use pipit_protocol::plugin::{
    MAX_COMMANDS_PER_PLUGIN, MAX_CONTEXT_ACTIONS_PER_PLUGIN, MAX_PACKAGE_BYTES, MAX_PAGE_ACTIONS,
    MAX_PAGE_ITEMS, MAX_PAGES_PER_PLUGIN, MAX_SCOPES_PER_PLUGIN, MAX_SECONDARY_ACTIONS_PER_COMMAND,
    MAX_SETTINGS_PER_PLUGIN, MAX_TRAY_ITEMS_PER_PLUGIN, ParsedPluginBundle, PluginPackage,
    PluginPermissions, parse_package, parse_package_bytes,
};
use pipit_protocol::rpc::{
    DynamicActionOutcome, DynamicPluginItem, FileEntryInfo, HostCapabilityCall,
    HostCapabilityResult, MAX_LIST_ITEMS, RPC_PROTOCOL_VERSION_V3, RPC_PROTOCOL_VERSION_V4,
    WorkerRequest, WorkerResponse,
};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        assert!(n > 0);
        (self.next_u64() % n as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        (self.next_u64() >> 32) as u8
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

fn random_bytes(rng: &mut Rng, max_len: usize) -> Vec<u8> {
    let len = rng.below(max_len + 1);
    (0..len).map(|_| rng.byte()).collect()
}

fn mutate(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
    let mut out = input.to_vec();
    let max_len = input.len().saturating_mul(2).max(64);
    let ops = 1 + rng.below(6);
    for _ in 0..ops {
        if out.is_empty() {
            out.push(rng.byte());
            continue;
        }
        match rng.below(9) {
            0 => {
                let i = rng.below(out.len());
                out[i] ^= 1 << rng.below(8);
            }
            1 => {
                let i = rng.below(out.len());
                out[i] = rng.byte();
            }
            2 => {
                let i = rng.below(out.len());
                out.insert(i, rng.byte());
            }
            3 => {
                let i = rng.below(out.len());
                out.remove(i);
            }
            4 => {
                let i = rng.below(out.len());
                let span = 1 + rng.below(16);
                let end = (i + span).min(out.len());
                let copy = out[i..end].to_vec();
                let at = rng.below(out.len() + 1);
                out.splice(at..at, copy);
            }
            5 => {
                let n = rng.below(out.len() + 1);
                out.truncate(n);
            }
            6 => {
                let i = rng.below(out.len());
                out[i] = out[i].wrapping_add(1);
            }
            7 => {
                let i = rng.below(out.len());
                out[i] = out[i].wrapping_sub(1);
            }
            _ => {
                let i = rng.below(out.len());
                out[i] = b'=' ^ rng.byte();
            }
        }
        if out.len() > max_len {
            out.truncate(max_len);
        }
    }
    out
}

fn assert_package_bounds(package: &PluginPackage) {
    assert!(!package.id.is_empty());
    assert!(!package.name.is_empty());
    assert!(!package.version.is_empty());
    assert!(package.settings.len() <= MAX_SETTINGS_PER_PLUGIN);
    assert!(package.commands.len() <= MAX_COMMANDS_PER_PLUGIN);
    assert!(package.scopes.len() <= MAX_SCOPES_PER_PLUGIN);
    assert!(package.pages.len() <= MAX_PAGES_PER_PLUGIN);
    assert!(package.tray_items.len() <= MAX_TRAY_ITEMS_PER_PLUGIN);
    assert!(package.context_actions.len() <= MAX_CONTEXT_ACTIONS_PER_PLUGIN);
    for command in &package.commands {
        assert!(command.secondary_actions.len() <= MAX_SECONDARY_ACTIONS_PER_COMMAND);
    }
    for page in &package.pages {
        assert!(page.items.len() <= MAX_PAGE_ITEMS);
        assert!(page.actions.len() <= MAX_PAGE_ACTIONS);
    }
}

fn assert_bundle_bounds(bundle: &ParsedPluginBundle) {
    assert_package_bounds(&bundle.package);
    if bundle.is_archive {
        assert!(bundle.raw_manifest.len() <= MAX_MANIFEST_BYTES);
        if let Some(icon) = &bundle.icon_png {
            assert!(icon.len() <= MAX_ASSET_BYTES);
        }
        if let Some(wasm) = &bundle.package.wasm_bytes {
            assert!(wasm.len() <= MAX_WASM_BYTES);
        }
        if let Some(native) = &bundle.package.native_bytes {
            assert!(native.len() <= MAX_NATIVE_BYTES);
        }
        assert!(bundle.native_targets.len() <= MAX_NATIVE_TARGETS);
    }
}

const TOKENS: &[&str] = &[
    "[plugin]",
    "[permissions]",
    "[theme]",
    "[command.a]",
    "[command.a.action.b]",
    "[page.p]",
    "[page.p.item.i]",
    "[page.p.action.a]",
    "[scope.s]",
    "[setting.k]",
    "[tray.t]",
    "[context_action.c]",
    "[bogus]",
    "[",
    "]",
    "=",
    "\n",
    "\r\n",
    "#",
    "\\n",
    "\\t",
    "\\\\",
    "\\",
    " ",
    "id",
    "name",
    "version",
    "author",
    "description",
    "icon",
    "kind",
    "runtime",
    "query_timeout_ms",
    "host_api",
    "network",
    "filesystem_read",
    "process_spawn",
    "window_control",
    "process_control",
    "system_actions",
    "storage",
    "secrets",
    "clipboard_write",
    "open",
    "notify",
    "base",
    "surface",
    "text",
    "danger",
    "success",
    "warning",
    "row_radius",
    "accent",
    "panel_bg",
    "panel_bg_bottom",
    "sidebar_bg",
    "card_bg",
    "text_primary",
    "text_secondary",
    "border_color",
    "glass_tint",
    "liquid_glass",
    "panel_radius",
    "title",
    "subtitle",
    "keywords",
    "prefix",
    "surfaces",
    "action",
    "value",
    "label",
    "type",
    "options",
    "min",
    "max",
    "default",
    "secret",
    "required",
    "parent",
    "placeholder",
    "pinned",
    "suggest_label",
    "suggest_priority",
    "body",
    "primary",
    "danger",
    "default_enabled",
    "command",
    "targets",
    "platforms",
    "priority",
    "open_url",
    "copy_text",
    "fill_query",
    "open_page",
    "plugin_command",
    "suggest",
    "scoped",
    "inline",
    "declarative",
    "wasm",
    "native",
    "command",
    "theme",
    "hybrid",
    "true",
    "false",
    "1.5",
    "nan",
    "inf",
    "-0",
    "#aabbcc",
    "#ff00ff80",
    "#zzzzzz",
    "com.example.fuzz",
    "com.example.fuzz.pkg",
    "a",
    "..",
    "/",
    "~",
    "host:apps",
    "host:web",
    "file",
    "folder",
    "window",
    "process",
    "system",
    "api.example.com",
    "*.example.com",
    "cmd",
    "C:\\temp",
    "中文",
    "é",
    "\u{feff}",
    "\t",
    "\u{0}",
    "\u{7f}",
    "\u{85}",
    "\"",
    "'",
    ",",
    ".",
    "..",
    "PIPIT-PLUGIN-V5",
    "PIPIT-PLUGIN-V4",
    "PIPIT-PLUGIN-V3",
    "PIPIT-PLUGIN-V2",
    "PIPIT-PLUGIN-V1",
];

fn random_validish_manifest(rng: &mut Rng) -> String {
    let mut out = String::from(
        "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.rand\nname = Rand\nversion = 1.0.0\n",
    );
    const BLOCKS: &[&str] = &[
        "[command.c]\ntitle = C\naction = copy_text\nvalue = v\n",
        "[command.c.action.a]\nlabel = A\naction = copy_text\nvalue = v\n",
        "[scope.s]\nlabel = S\nsurfaces = suggest\nsuggest_label = Q {query}\n",
        "[page.p]\ntitle = P\n[page.p.item.i]\ntitle = I\naction = copy_text\nvalue = v\n",
        "[tray.t]\ntitle = T\naction = copy_text\nvalue = v\n",
        "[theme]\nbase = dark\naccent = #112233\n",
        "[setting.k]\ntype = string\ndefault = x\n",
        "# comment line\n",
    ];
    let mut start = rng.below(BLOCKS.len());
    for _ in 0..rng.below(4) {
        out.push_str(BLOCKS[start]);
        start = (start + 1) % BLOCKS.len();
    }
    if rng.chance(50) {
        out.push_str(TOKENS[rng.below(TOKENS.len())]);
        out.push('\n');
    }
    out
}

fn random_manifest_text(rng: &mut Rng) -> String {
    if rng.chance(35) {
        return random_validish_manifest(rng);
    }
    let mut out = String::new();
    if rng.chance(70) {
        let headers = [
            "PIPIT-PLUGIN-V5",
            "PIPIT-PLUGIN-V4",
            "PIPIT-PLUGIN-V3",
            "PIPIT-PLUGIN-V2",
            "PIPIT-PLUGIN-V1",
            "PIPIT-PLUGIN-V9",
        ];
        out.push_str(headers[rng.below(headers.len())]);
        out.push('\n');
    }
    if rng.chance(20) {
        out.push('\u{feff}');
    }
    let lines = rng.below(24);
    for _ in 0..lines {
        let pieces = 1 + rng.below(8);
        for _ in 0..pieces {
            out.push_str(TOKENS[rng.below(TOKENS.len())]);
        }
        out.push('\n');
    }
    out
}

const VALID_V5_SEED: &str = "\
PIPIT-PLUGIN-V5
[plugin]
id = com.example.fuzzseed
name = Fuzz Seed
version = 1.2.3
author = Tester
description = Seed manifest \\n for fuzzing
icon = spark
kind = hybrid
runtime = wasm
query_timeout_ms = 4000
[permissions]
network = api.example.com, *.cdn.example.com
filesystem_read = ~/.config, C:\\data
process_spawn = codex, git
window_control = list, focus
process_control = list
system_actions = lock, settings
storage = true
secrets = true
clipboard_write = true
open = true
notify = true
[theme]
base = dark
surface = #112233
accent = #44556688
row_radius = 8
liquid_glass = true
panel_radius = 16
[setting.env]
label = Env
type = select
options = prod, staging, dev
default = prod
[setting.token]
type = secret
default = tok
required = true
[setting.count]
type = number
min = 0
max = 10
default = 3
[command.hello]
title = Hello
subtitle = Greets
keywords = hi, hey
prefix = h
action = copy_text
value = hello \\n world
[command.hello.action.copy]
label = Copy
action = copy_text
value = hello
[scope.main]
label = Main
placeholder = Search...
pinned = true
surfaces = suggest, suggest
suggest_label = Ask {query}
suggest_priority = 40
action = fill_query
value = {query}
[page.home]
kind = detail
title = Home
subtitle = Sub
placeholder = Type
body = Body
[page.home.item.one]
title = One
subtitle = First
icon = file
action = open_page
value = home
[page.home.action.refresh]
label = Refresh
primary = true
danger = false
action = fill_query
value = refresh
[tray.quick]
title = Quick
icon = bolt
default_enabled = false
action = plugin_command
value = hello
[context_action.open]
label = Open with Fuzz
command = hello
targets = file, folder
platforms = windows, macos
priority = 10
";

#[test]
fn parse_package_survives_grammar_biased_random_text() {
    let mut rng = Rng::new(0x5EED_0001);
    let mut accepted = 0usize;
    for _ in 0..4000 {
        let text = random_manifest_text(&mut rng);
        match parse_package(&text) {
            Ok(package) => {
                assert_package_bounds(&package);
                accepted += 1;
            }
            Err(err) => assert!(!err.is_empty()),
        }
    }
    // Grammar-biased tokens must occasionally produce a structurally valid
    // manifest; otherwise the generator is not exercising the happy path.
    assert!(accepted > 0, "expected some random manifests to parse");
}

#[test]
fn parse_package_survives_mutated_valid_manifests() {
    let mut rng = Rng::new(0x5EED_0002);
    let seed = VALID_V5_SEED.as_bytes();
    let parsed_seed = parse_package(VALID_V5_SEED).expect("seed manifest must parse");
    assert_package_bounds(&parsed_seed);

    let mut accepted = 0usize;
    for _ in 0..3000 {
        let mutated = mutate(&mut rng, seed);
        let lossy = String::from_utf8_lossy(&mutated);
        if let Ok(package) = parse_package(&lossy) {
            assert_package_bounds(&package);
            accepted += 1;
        }
        if let Ok(bundle) = parse_package_bytes(&mutated) {
            assert_bundle_bounds(&bundle);
        }
    }
    assert!(
        accepted > 0,
        "mutations should sometimes still parse as valid manifests"
    );
}

#[test]
fn parse_package_rejects_oversized_and_invalid_bytes() {
    let oversized = "x".repeat(MAX_PACKAGE_BYTES + 1);
    let err = parse_package(&oversized).expect_err("oversized manifest must be rejected");
    assert!(err.contains("插件包体积超过上限"));
    let err = parse_package_bytes(oversized.as_bytes())
        .expect_err("oversized package bytes must be rejected");
    assert!(err.contains("插件包体积超过上限"));

    let invalid_utf8 = [0xFFu8, 0xFE, 0xFD, 0x00, 0x80];
    assert!(parse_package_bytes(&invalid_utf8).is_err());

    assert!(parse_package("").is_err());
    assert!(parse_package("   \n\t\n").is_err());
    assert!(parse_package("\u{feff}").is_err());
    assert!(parse_package("PIPIT-PLUGIN-V99\n[plugin]\nid = com.example.x\n").is_err());
}

#[test]
fn zip_reader_survives_random_and_mutated_archives() {
    let mut rng = Rng::new(0x5EED_0003);
    let manifest = b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.zip\nname = Z\nversion = 1.0.0\n[command.hello]\ntitle = Hello\naction = copy_text\nvalue = v\n";
    let icon = b"\x89PNG\r\n\x1a\nfake-icon";
    let wasm = b"\0asm\x01\0\0\0payload";
    let seeds = [
        create_stored_zip(&[("manifest.pipit", manifest)]),
        create_stored_zip(&[
            ("manifest.pipit", manifest),
            ("assets/icon.png", icon),
            ("plugin.wasm", wasm),
        ]),
        create_stored_zip(&[
            ("manifest.pipit", manifest),
            ("plugin.exe", b"MZ\0\0"),
            (
                "native/aarch64-apple-darwin/plugin",
                b"\xcf\xfa\xed\xfe\0\0\0\0",
            ),
        ]),
    ];

    for seed in &seeds {
        let extracted = read_package_archive(seed).expect("seed archive must parse");
        assert_archive_bounds(&extracted);
        assert!(parse_package_bytes(seed).is_ok());
    }
    let traversal = create_stored_zip(&[("../evil", b"x"), ("manifest.pipit", manifest)]);
    assert!(read_package_archive(&traversal).is_err());

    // A stored archive whose entries claim Deflate compression: entries point
    // the inflater at arbitrary payload bytes, exercising the decompression
    // error paths under mutation.
    let mut deflate_claimed = create_stored_zip(&[
        ("manifest.pipit", manifest),
        ("assets/icon.png", icon),
        ("plugin.wasm", wasm),
    ]);
    let cd_offset = u32::from_le_bytes(
        deflate_claimed[deflate_claimed.len() - 6..deflate_claimed.len() - 2]
            .try_into()
            .unwrap(),
    ) as usize;
    // First local file header starts at 0; walk central directory records and
    // flip each method field plus the matching local header method fields.
    deflate_claimed[8] = 8;
    deflate_claimed[9] = 0;
    let mut cursor = cd_offset;
    let mut records = 0usize;
    while cursor + 46 <= deflate_claimed.len() {
        if deflate_claimed[cursor..cursor + 4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        records += 1;
        deflate_claimed[cursor + 10] = 8;
        deflate_claimed[cursor + 11] = 0;
        let name_len = u16::from_le_bytes(
            deflate_claimed[cursor + 28..cursor + 30]
                .try_into()
                .unwrap(),
        ) as usize;
        let extra_len = u16::from_le_bytes(
            deflate_claimed[cursor + 30..cursor + 32]
                .try_into()
                .unwrap(),
        ) as usize;
        let comment_len = u16::from_le_bytes(
            deflate_claimed[cursor + 32..cursor + 34]
                .try_into()
                .unwrap(),
        ) as usize;
        let local_offset = u32::from_le_bytes(
            deflate_claimed[cursor + 42..cursor + 46]
                .try_into()
                .unwrap(),
        ) as usize;
        if local_offset + 10 < deflate_claimed.len() {
            deflate_claimed[local_offset + 8] = 8;
            deflate_claimed[local_offset + 9] = 0;
        }
        cursor += 46 + name_len + extra_len + comment_len;
    }
    assert_eq!(
        records, 3,
        "all central directory records must be rewritten"
    );
    assert!(read_package_archive(&deflate_claimed).is_err());
    for _ in 0..500 {
        let mutated = mutate(&mut rng, &deflate_claimed);
        let _ = read_package_archive(&mutated);
    }

    for _ in 0..4000 {
        let bytes = random_bytes(&mut rng, 512);
        if let Ok(extracted) = read_package_archive(&bytes) {
            assert_archive_bounds(&extracted);
        }
        let _ = parse_package_bytes(&bytes);

        let mut prefixed = b"PK\x03\x04".to_vec();
        prefixed.extend_from_slice(&random_bytes(&mut rng, 512));
        if let Ok(extracted) = read_package_archive(&prefixed) {
            assert_archive_bounds(&extracted);
        }
        let _ = parse_package_bytes(&prefixed);
    }

    let mut mutated_ok = 0usize;
    for _ in 0..4000 {
        let seed = &seeds[rng.below(seeds.len())];
        let mutated = mutate(&mut rng, seed);
        if let Ok(extracted) = read_package_archive(&mutated) {
            assert_archive_bounds(&extracted);
            mutated_ok += 1;
        }
        if let Ok(bundle) = parse_package_bytes(&mutated) {
            assert_bundle_bounds(&bundle);
        }
    }
    assert!(mutated_ok > 0, "mutated seeds should sometimes still parse");

    let oversized = {
        let mut v = vec![b'P', b'K', 3, 4];
        v.resize(MAX_ARCHIVE_BYTES + 1, 0);
        v
    };
    let err = read_package_archive(&oversized).expect_err("oversized archive must be rejected");
    assert!(err.contains("体积超过上限"));
}

fn assert_archive_bounds(extracted: &pipit_protocol::archive::ExtractedArchive) {
    assert!(extracted.manifest_text.len() <= MAX_MANIFEST_BYTES);
    if let Some(icon) = &extracted.icon_png {
        assert!(icon.len() <= MAX_ASSET_BYTES);
    }
    if let Some(wasm) = &extracted.wasm_bytes {
        assert!(wasm.len() <= MAX_WASM_BYTES);
    }
    assert!(extracted.native_executables.len() <= MAX_NATIVE_TARGETS);
    let mut total = extracted.manifest_text.len();
    total += extracted.icon_png.as_ref().map_or(0, Vec::len);
    total += extracted.wasm_bytes.as_ref().map_or(0, Vec::len);
    for native in &extracted.native_executables {
        assert!(native.bytes.len() <= MAX_NATIVE_BYTES);
        total += native.bytes.len();
    }
    assert!(total <= MAX_TOTAL_UNCOMPRESSED);
}

fn sample_requests() -> Vec<WorkerRequest> {
    vec![
        WorkerRequest::Init {
            plugin_id: "com.example.fuzz".into(),
            wasm_bytes: b"\0asm\x01\0\0\0".to_vec(),
            permissions: PluginPermissions {
                network: vec!["api.example.com".into()],
                storage: true,
                open: true,
                filesystem_read: vec!["~/.config".into()],
                process_spawn: vec!["codex".into()],
                window_control: vec!["list".into()],
                process_control: vec!["list".into()],
                system_actions: vec!["lock".into()],
                ..PluginPermissions::default()
            },
            settings: vec![("env".into(), "prod".into())],
        },
        WorkerRequest::InitNative {
            plugin_id: "com.example.native".into(),
            permissions: PluginPermissions::default(),
            settings: vec![("mode".into(), "list".into())],
        },
        WorkerRequest::Query {
            generation: 42,
            scope_id: "main".into(),
            query: "rust".into(),
            limit: 20,
        },
        WorkerRequest::Execute {
            generation: 43,
            command_id: "hello".into(),
            argument: "world".into(),
        },
        WorkerRequest::HostResult {
            call_id: 7,
            result: HostCapabilityResult::OkValue(Some("ok".into())),
        },
        WorkerRequest::HostResult {
            call_id: 8,
            result: HostCapabilityResult::FileList(vec![FileEntryInfo {
                path: "C:\\sessions\\one.jsonl".into(),
                is_directory: false,
                size: 42,
                modified_unix_ms: 1_700_000_000_000,
            }]),
        },
        WorkerRequest::HostResult {
            call_id: 9,
            result: HostCapabilityResult::HttpResponse {
                status: 200,
                body: b"ok".to_vec(),
            },
        },
        WorkerRequest::HostResult {
            call_id: 10,
            result: HostCapabilityResult::Denied("nope".into()),
        },
        WorkerRequest::Shutdown,
    ]
}

fn sample_responses() -> Vec<WorkerResponse> {
    vec![
        WorkerResponse::Ready,
        WorkerResponse::QueryResult {
            generation: 5,
            items: vec![DynamicPluginItem {
                id: "item-1".into(),
                title: "Item".into(),
                subtitle: "Sub".into(),
                icon_kind: "file".into(),
                action_kind: "copy_text".into(),
                action_value: "value".into(),
                action_argument: String::new(),
                secondary_actions: Vec::new(),
                detail: None,
            }],
        },
        WorkerResponse::ExecuteResult {
            generation: 6,
            outcome: DynamicActionOutcome {
                status: "ok".into(),
                copy_text: Some("copied".into()),
                open_url: None,
                notify_title: None,
                notify_body: None,
            },
        },
        WorkerResponse::HostCall {
            call_id: 7,
            call: HostCapabilityCall::ResolveHome,
        },
        WorkerResponse::HostCall {
            call_id: 8,
            call: HostCapabilityCall::Notify {
                title: "T".into(),
                body: "B".into(),
            },
        },
        WorkerResponse::Error {
            generation: 9,
            code: "E_FUZZ".into(),
            message: "boom".into(),
        },
    ]
}

fn exercise_request_frame(bytes: &[u8]) {
    if let Ok(decoded) = WorkerRequest::decode(bytes) {
        if let WorkerRequest::Init { settings, .. } = &decoded {
            assert!(settings.len() <= 64);
        }
        let version = u16::from_le_bytes([bytes[0], bytes[1]]);
        let reencoded = decoded
            .encode_for(version)
            .expect("decoded request must re-encode");
        assert!(WorkerRequest::decode(&reencoded).is_ok());
    }
}

fn exercise_response_frame(bytes: &[u8]) {
    if let Ok(decoded) = WorkerResponse::decode(bytes) {
        if let WorkerResponse::QueryResult { items, .. } = &decoded {
            assert!(items.len() <= MAX_LIST_ITEMS);
        }
        let version = u16::from_le_bytes([bytes[0], bytes[1]]);
        let reencoded = decoded
            .encode_for(version)
            .expect("decoded response must re-encode");
        assert!(WorkerResponse::decode(&reencoded).is_ok());
    }
}

#[test]
fn worker_request_decode_survives_random_and_mutated_frames() {
    let mut rng = Rng::new(0x5EED_0004);
    let versions = [RPC_PROTOCOL_VERSION_V3, RPC_PROTOCOL_VERSION_V4];
    let seeds = sample_requests();

    for &version in &versions {
        let encoded: Vec<Vec<u8>> = seeds
            .iter()
            .map(|request| request.encode_for(version).expect("seed request encodes"))
            .collect();
        for frame in &encoded {
            let decoded = WorkerRequest::decode(frame).expect("seed request decodes");
            assert_eq!(
                &decoded,
                &seeds[encoded.iter().position(|f| f == frame).unwrap()]
            );
        }

        for _ in 0..3000 {
            // Random bytes with and without a valid version header.
            let mut body = random_bytes(&mut rng, 96);
            let mut framed = version.to_le_bytes().to_vec();
            framed.append(&mut body);
            exercise_request_frame(&framed);
            exercise_request_frame(&random_bytes(&mut rng, 64));

            // Mutations of valid frames.
            let seed = &encoded[rng.below(encoded.len())];
            let mutated = mutate(&mut rng, seed);
            exercise_request_frame(&mutated);
        }

        // Exhaustive one-byte bodies under a valid header.
        for tag in 0..=u8::MAX {
            let mut frame = version.to_le_bytes().to_vec();
            frame.push(tag);
            exercise_request_frame(&frame);
        }
    }
}

#[test]
fn worker_response_decode_survives_random_and_mutated_frames() {
    let mut rng = Rng::new(0x5EED_0005);
    let versions = [RPC_PROTOCOL_VERSION_V3, RPC_PROTOCOL_VERSION_V4];
    let seeds = sample_responses();

    for &version in &versions {
        let encoded: Vec<Vec<u8>> = seeds
            .iter()
            .map(|response| response.encode_for(version).expect("seed response encodes"))
            .collect();
        for frame in &encoded {
            let decoded = WorkerResponse::decode(frame).expect("seed response decodes");
            let index = encoded.iter().position(|f| f == frame).unwrap();
            assert_eq!(&decoded, &seeds[index]);
        }

        for _ in 0..3000 {
            let mut body = random_bytes(&mut rng, 128);
            let mut framed = version.to_le_bytes().to_vec();
            framed.append(&mut body);
            exercise_response_frame(&framed);
            exercise_response_frame(&random_bytes(&mut rng, 80));

            let seed = &encoded[rng.below(encoded.len())];
            let mutated = mutate(&mut rng, seed);
            exercise_response_frame(&mutated);
        }

        for tag in 0..=u8::MAX {
            let mut frame = version.to_le_bytes().to_vec();
            frame.push(tag);
            exercise_response_frame(&frame);
        }
    }
}

#[test]
fn rpc_decode_rejects_unsupported_versions_and_frame_noise() {
    for version in [0u16, 1, 2, 5, 0xFFFF] {
        let frame = version.to_le_bytes();
        assert!(WorkerRequest::decode(&frame).is_err());
        assert!(WorkerResponse::decode(&frame).is_err());
        let mut with_payload = frame.to_vec();
        with_payload.extend_from_slice(&[1, 2, 3, 4]);
        assert!(WorkerRequest::decode(&with_payload).is_err());
        assert!(WorkerResponse::decode(&with_payload).is_err());
    }
    // Empty and truncated headers never panic.
    assert!(WorkerRequest::decode(&[]).is_err());
    assert!(WorkerResponse::decode(&[]).is_err());
    assert!(WorkerRequest::decode(&[3]).is_err());
    assert!(WorkerResponse::decode(&[4]).is_err());

    // A ZIP-looking buffer is not mistaken for anything else.
    let zip_like = create_stored_zip(&[("manifest.pipit", b"x")]);
    assert!(is_zip_archive(&zip_like));
    assert!(parse_package_bytes(&zip_like).is_err());
}
