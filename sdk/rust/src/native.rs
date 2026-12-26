use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};

use crate::{
    ActionRequest, ActionResponse, MAX_QUERY_ITEMS, MAX_RPC_FRAME_BYTES, PipitPlugin, QueryItem,
    QueryRequest,
    wire::{Reader, encode_action_response as encode_action_payload, push_str},
};

const RPC_PROTOCOL_VERSION_V3: u16 = 3;
const RPC_PROTOCOL_VERSION_V4: u16 = 4;
const MAX_ERROR_CODE_BYTES: usize = 64;
const MAX_ERROR_MESSAGE_BYTES: usize = 1024;
const MAX_FILESYSTEM_READ_ROOTS: usize = 24;
static NEXT_CALL_ID: AtomicU64 = AtomicU64::new(1);
static NEGOTIATED_VERSION: AtomicU16 = AtomicU16::new(RPC_PROTOCOL_VERSION_V3);

fn write_frame_to<W: Write>(writer: &mut W, frame: &[u8]) -> Result<(), String> {
    if frame.len() > MAX_RPC_FRAME_BYTES {
        return Err(format!(
            "RPC frame length {} is outside 1..={MAX_RPC_FRAME_BYTES}",
            frame.len()
        ));
    }
    let len = u32::try_from(frame.len()).map_err(|_| "RPC frame is too large".to_owned())?;
    writer
        .write_all(&len.to_le_bytes())
        .and_then(|_| writer.write_all(frame))
        .and_then(|_| writer.flush())
        .map_err(|error| format!("write RPC frame: {error}"))
}

fn write_frame(frame: &[u8]) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    write_frame_to(&mut stdout, frame)
}

fn read_frame() -> Result<Option<Vec<u8>>, String> {
    let mut stdin = io::stdin().lock();
    let mut len = [0u8; 4];
    match stdin.read_exact(&mut len) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(format!("read RPC frame length: {error}")),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len == 0 || len > MAX_RPC_FRAME_BYTES {
        return Err(format!(
            "RPC frame length {len} is outside 1..={MAX_RPC_FRAME_BYTES}"
        ));
    }
    let mut frame = vec![0u8; len];
    stdin
        .read_exact(&mut frame)
        .map_err(|error| format!("read RPC frame body: {error}"))?;
    Ok(Some(frame))
}

fn frame_with_version(version: u16, tag: u8) -> Vec<u8> {
    let mut frame = Vec::with_capacity(32);
    frame.extend_from_slice(&version.to_le_bytes());
    frame.push(tag);
    frame
}

fn parse_frame(frame: &[u8]) -> Result<(u16, u8, Reader<'_>), String> {
    let mut reader = Reader::new(frame);
    let version = reader
        .u16()
        .ok_or_else(|| "truncated RPC version".to_owned())?;
    if version != RPC_PROTOCOL_VERSION_V3 && version != RPC_PROTOCOL_VERSION_V4 {
        return Err(format!(
            "RPC protocol version mismatch: expected {RPC_PROTOCOL_VERSION_V3} or {RPC_PROTOCOL_VERSION_V4}, got {version}"
        ));
    }
    let tag = reader
        .u8()
        .ok_or_else(|| "missing RPC message tag".to_owned())?;
    Ok((version, tag, reader))
}

fn skip_permissions(reader: &mut Reader<'_>) -> Option<()> {
    let domains = usize::from(reader.u16()?);
    if domains > 64 {
        return None;
    }
    for _ in 0..domains {
        reader.str()?;
    }
    for _ in 0..5 {
        reader.u8()?;
    }
    let filesystem_roots = usize::from(reader.u16()?);
    if filesystem_roots > MAX_FILESYSTEM_READ_ROOTS {
        return None;
    }
    for _ in 0..filesystem_roots {
        reader.str()?;
    }
    let programs = usize::from(reader.u16()?);
    if programs > 32 {
        return None;
    }
    for _ in 0..programs {
        reader.str()?;
    }
    for _ in 0..3 {
        let count = usize::from(reader.u16()?);
        if count > 16 {
            return None;
        }
        for _ in 0..count {
            reader.str()?;
        }
    }
    Some(())
}

fn skip_settings(reader: &mut Reader<'_>) -> Option<()> {
    let count = usize::from(reader.u16()?);
    if count > 64 {
        return None;
    }
    for _ in 0..count {
        reader.str()?;
        reader.str()?;
    }
    Some(())
}

fn encode_query_result_v3(generation: u64, items: &[QueryItem]) -> Vec<u8> {
    let mut frame = frame_with_version(RPC_PROTOCOL_VERSION_V3, 2);
    frame.extend_from_slice(&generation.to_le_bytes());
    let count = items.len().min(u16::MAX as usize);
    frame.extend_from_slice(&(count as u16).to_le_bytes());
    for item in &items[..count] {
        push_str(&mut frame, &item.id);
        push_str(&mut frame, &item.title);
        push_str(&mut frame, &item.subtitle);
        push_str(&mut frame, &item.icon_kind);
        push_str(&mut frame, &item.action_kind);
        push_str(&mut frame, &item.action_value);
        push_str(&mut frame, &item.action_argument);
    }
    frame
}

fn encode_query_result_frame(
    version: u16,
    generation: u64,
    items: &[QueryItem],
) -> Result<Vec<u8>, String> {
    if items.len() > MAX_QUERY_ITEMS {
        return Err(format!(
            "QueryResult items {} exceeds {MAX_QUERY_ITEMS}",
            items.len()
        ));
    }
    let frame = match version {
        RPC_PROTOCOL_VERSION_V3 => encode_query_result_v3(generation, items),
        RPC_PROTOCOL_VERSION_V4 => {
            crate::validate_query_items(items)
                .map_err(|err| format!("invalid v4 QueryResult: {err}"))?;
            let mut frame = frame_with_version(RPC_PROTOCOL_VERSION_V4, 2);
            frame.extend_from_slice(&generation.to_le_bytes());
            frame.extend_from_slice(&crate::wire::encode_query_items(items));
            frame
        }
        other => return Err(format!("unsupported RPC protocol version {other}")),
    };
    if frame.len() > MAX_RPC_FRAME_BYTES {
        return Err(format!(
            "RPC frame is {} bytes, exceeding maximum {MAX_RPC_FRAME_BYTES} bytes (512 KiB)",
            frame.len()
        ));
    }
    Ok(frame)
}

fn encode_action_response(version: u16, generation: u64, response: ActionResponse) -> Vec<u8> {
    let mut frame = frame_with_version(version, 3);
    frame.extend_from_slice(&generation.to_le_bytes());
    let payload = encode_action_payload(&response);
    frame.extend_from_slice(&payload);
    frame
}

fn truncate_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn error_frame(version: u16, generation: u64, code: &str, message: &str) -> Vec<u8> {
    let mut frame = frame_with_version(version, 5);
    frame.extend_from_slice(&generation.to_le_bytes());
    push_str(&mut frame, truncate_utf8(code, MAX_ERROR_CODE_BYTES));
    push_str(&mut frame, truncate_utf8(message, MAX_ERROR_MESSAGE_BYTES));
    frame
}

pub fn call_host(request: &[u8]) -> Option<Vec<u8>> {
    let call_id = NEXT_CALL_ID.fetch_add(1, Ordering::Relaxed);
    let version = NEGOTIATED_VERSION.load(Ordering::Relaxed);
    let mut frame = frame_with_version(version, 4);
    frame.extend_from_slice(&call_id.to_le_bytes());
    frame.extend_from_slice(request);
    write_frame(&frame).ok()?;

    let response = read_frame().ok()??;
    let (_, tag, mut reader) = parse_frame(&response).ok()?;
    if tag != 4 {
        return None;
    }
    let returned_call_id = reader.u64()?;
    if returned_call_id != call_id {
        return None;
    }
    Some(response[reader.position()..].to_vec())
}

fn decode_query_request(reader: &mut Reader<'_>) -> Option<(u64, QueryRequest)> {
    let generation = reader.u64()?;
    let request = QueryRequest {
        scope_id: reader.str()?,
        query: reader.str()?,
        limit: reader.u16()?,
    };
    Some((generation, request))
}

fn decode_action_request(reader: &mut Reader<'_>) -> Option<(u64, ActionRequest)> {
    let generation = reader.u64()?;
    let request = ActionRequest {
        command_id: reader.str()?,
        argument: reader.str()?,
    };
    Some((generation, request))
}

fn process_native_frame<P: PipitPlugin>(
    plugin: &mut P,
    frame: &[u8],
    negotiated_version: &mut u16,
) -> Result<Option<Vec<u8>>, String> {
    let (frame_version, tag, mut reader) = parse_frame(frame)?;
    let response = match tag {
        6 => {
            reader.str().ok_or_else(|| "missing plugin id".to_owned())?;
            skip_permissions(&mut reader)
                .ok_or_else(|| "invalid permissions in InitNative".to_owned())?;
            skip_settings(&mut reader)
                .ok_or_else(|| "invalid settings in InitNative".to_owned())?;
            *negotiated_version = frame_version;
            NEGOTIATED_VERSION.store(frame_version, Ordering::Relaxed);
            Some(frame_with_version(frame_version, 1))
        }
        2 => {
            let Some((generation, request)) = decode_query_request(&mut reader) else {
                return Ok(Some(error_frame(
                    *negotiated_version,
                    0,
                    "decode",
                    "invalid Query request",
                )));
            };
            let items = plugin.query(request);
            match encode_query_result_frame(*negotiated_version, generation, &items) {
                Ok(frame) => Some(frame),
                Err(message) => Some(error_frame(
                    *negotiated_version,
                    generation,
                    "encode",
                    &message,
                )),
            }
        }
        3 => {
            let Some((generation, request)) = decode_action_request(&mut reader) else {
                return Ok(Some(error_frame(
                    *negotiated_version,
                    0,
                    "decode",
                    "invalid Execute request",
                )));
            };
            let response = plugin.execute(request);
            Some(encode_action_response(
                *negotiated_version,
                generation,
                response,
            ))
        }
        4 => Some(error_frame(
            *negotiated_version,
            0,
            "unexpected",
            "unexpected HostResult outside a host call",
        )),
        5 => return Ok(None),
        other => Some(error_frame(
            *negotiated_version,
            0,
            "decode",
            &format!("unknown request tag {other}"),
        )),
    };
    Ok(response)
}

pub fn serve_native<P>() -> Result<(), String>
where
    P: PipitPlugin + Default,
{
    let mut plugin = P::default();
    let mut negotiated_version = RPC_PROTOCOL_VERSION_V3;
    NEGOTIATED_VERSION.store(negotiated_version, Ordering::Relaxed);
    loop {
        let Some(frame) = read_frame()? else {
            return Ok(());
        };
        match process_native_frame(&mut plugin, &frame, &mut negotiated_version)? {
            Some(response) => write_frame(&response)?,
            None => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{V4_SAMPLE_PAYLOAD, sample_v4_item};
    use crate::{DetailBlock, DynamicActionSpec, DynamicDetail};

    fn permissions_bytes(filesystem_roots: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 5]);
        bytes.extend_from_slice(&(filesystem_roots as u16).to_le_bytes());
        for index in 0..filesystem_roots {
            let path = format!("~/root-{index}.json");
            bytes.extend_from_slice(&(path.len() as u32).to_le_bytes());
            bytes.extend_from_slice(path.as_bytes());
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
        for _ in 0..3 {
            bytes.extend_from_slice(&0u16.to_le_bytes());
        }
        bytes
    }

    fn init_native_frame(version: u16, filesystem_roots: usize) -> Vec<u8> {
        let mut frame = Vec::new();
        frame.extend_from_slice(&version.to_le_bytes());
        frame.push(6);
        push_str(&mut frame, "com.test.native");
        frame.extend_from_slice(&permissions_bytes(filesystem_roots));
        frame.extend_from_slice(&0u16.to_le_bytes());
        frame
    }

    fn query_frame(
        version: u16,
        generation: u64,
        scope_id: &str,
        query: &str,
        limit: u16,
    ) -> Vec<u8> {
        let mut frame = Vec::new();
        frame.extend_from_slice(&version.to_le_bytes());
        frame.push(2);
        frame.extend_from_slice(&generation.to_le_bytes());
        push_str(&mut frame, scope_id);
        push_str(&mut frame, query);
        frame.extend_from_slice(&limit.to_le_bytes());
        frame
    }

    fn execute_frame(version: u16, generation: u64) -> Vec<u8> {
        let mut frame = Vec::new();
        frame.extend_from_slice(&version.to_le_bytes());
        frame.push(3);
        frame.extend_from_slice(&generation.to_le_bytes());
        push_str(&mut frame, "cmd");
        push_str(&mut frame, "arg");
        frame
    }

    fn base_item() -> QueryItem {
        QueryItem {
            id: "b1".into(),
            title: "Base".into(),
            subtitle: String::new(),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: "ok".into(),
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        }
    }

    struct ScriptedPlugin;

    impl PipitPlugin for ScriptedPlugin {
        fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
            match req.query.as_str() {
                "v4" => vec![sample_v4_item()],
                "bad" => vec![QueryItem {
                    secondary_actions: vec![DynamicActionSpec {
                        label: "Bad".into(),
                        action_kind: "bogus".into(),
                        action_value: String::new(),
                        action_argument: String::new(),
                    }],
                    ..base_item()
                }],
                "huge" => (0..8)
                    .map(|index| QueryItem {
                        id: format!("h{index}"),
                        action_value: "a".repeat(crate::MAX_DYNAMIC_ACTION_VALUE_BYTES),
                        ..base_item()
                    })
                    .collect(),
                _ => vec![base_item()],
            }
        }

        fn execute(&mut self, _req: ActionRequest) -> ActionResponse {
            ActionResponse {
                status: "executed".into(),
                ..ActionResponse::default()
            }
        }
    }

    fn decode_error_frame(frame: &[u8]) -> (u16, u64, String, String) {
        assert_eq!(frame[2], 5, "expected an Error frame");
        let version = u16::from_le_bytes([frame[0], frame[1]]);
        let mut reader = Reader::new(&frame[3..]);
        let generation = reader.u64().expect("generation");
        let code = reader.str().expect("error code");
        let message = reader.str().expect("error message");
        (version, generation, code, message)
    }

    #[test]
    fn skip_permissions_accepts_16_17_24_and_rejects_25_filesystem_roots() {
        for count in [16, 17, 24] {
            let bytes = permissions_bytes(count);
            let mut reader = Reader::new(&bytes);
            assert_eq!(skip_permissions(&mut reader), Some(()), "{count}");
            assert_eq!(reader.position(), bytes.len(), "{count}");
        }
        let bytes = permissions_bytes(25);
        let mut reader = Reader::new(&bytes);
        assert_eq!(skip_permissions(&mut reader), None);
    }

    #[test]
    fn parse_frame_accepts_only_v3_and_v4() {
        assert_eq!(parse_frame(&[3, 0, 1]).expect("v3").0, 3);
        assert_eq!(parse_frame(&[4, 0, 1]).expect("v4").0, 4);
        for version in [0u16, 2, 5, 99] {
            let frame = [version as u8, (version >> 8) as u8, 1];
            assert!(parse_frame(&frame).is_err(), "{version}");
        }
    }

    #[test]
    fn v3_init_keeps_legacy_query_layout_and_drops_dynamic_fields() {
        let mut plugin = ScriptedPlugin;
        let mut negotiated = 0u16;
        let ready = process_native_frame(&mut plugin, &init_native_frame(3, 1), &mut negotiated)
            .expect("init")
            .expect("ready");
        assert_eq!(negotiated, 3);
        assert_eq!(ready, vec![3, 0, 1]);

        let out = process_native_frame(
            &mut plugin,
            &query_frame(3, 7, "scope", "v4", 5),
            &mut negotiated,
        )
        .expect("query")
        .expect("response");
        let item = sample_v4_item();
        let mut expected = vec![3, 0, 2];
        expected.extend_from_slice(&7u64.to_le_bytes());
        expected.extend_from_slice(&1u16.to_le_bytes());
        for value in [
            &item.id,
            &item.title,
            &item.subtitle,
            &item.icon_kind,
            &item.action_kind,
            &item.action_value,
            &item.action_argument,
        ] {
            push_str(&mut expected, value);
        }
        assert_eq!(out, expected);

        let execute = process_native_frame(&mut plugin, &execute_frame(3, 8), &mut negotiated)
            .expect("execute")
            .expect("response");
        assert_eq!(&execute[..3], &[3, 0, 3]);
    }

    #[test]
    fn v4_init_replies_with_v4_layout_matching_the_shared_fixture() {
        let mut plugin = ScriptedPlugin;
        let mut negotiated = 0u16;
        let ready = process_native_frame(&mut plugin, &init_native_frame(4, 1), &mut negotiated)
            .expect("init")
            .expect("ready");
        assert_eq!(negotiated, 4);
        assert_eq!(ready, vec![4, 0, 1]);

        let out = process_native_frame(
            &mut plugin,
            &query_frame(4, 7, "scope", "v4", 5),
            &mut negotiated,
        )
        .expect("query")
        .expect("response");
        let mut expected = vec![4, 0, 2];
        expected.extend_from_slice(&7u64.to_le_bytes());
        expected.extend_from_slice(V4_SAMPLE_PAYLOAD);
        assert_eq!(out, expected);

        let execute = process_native_frame(&mut plugin, &execute_frame(4, 8), &mut negotiated)
            .expect("execute")
            .expect("response");
        assert_eq!(&execute[..3], &[4, 0, 3]);
    }

    #[test]
    fn v4_encode_error_sends_error_frame_and_keeps_serving() {
        let mut plugin = ScriptedPlugin;
        let mut negotiated = 0u16;
        process_native_frame(&mut plugin, &init_native_frame(4, 1), &mut negotiated)
            .expect("init")
            .expect("ready");

        let error = process_native_frame(
            &mut plugin,
            &query_frame(4, 11, "scope", "bad", 5),
            &mut negotiated,
        )
        .expect("query")
        .expect("response");
        let (version, generation, code, message) = decode_error_frame(&error);
        assert_eq!(version, 4);
        assert_eq!(generation, 11);
        assert_eq!(code, "encode");
        assert!(
            message.contains("unsupported dynamic action kind"),
            "{message}"
        );

        let ok = process_native_frame(
            &mut plugin,
            &query_frame(4, 12, "scope", "ok", 5),
            &mut negotiated,
        )
        .expect("query")
        .expect("response");
        assert_eq!(&ok[..3], &[4, 0, 2]);
        assert_eq!(negotiated, 4);

        let huge = process_native_frame(
            &mut plugin,
            &query_frame(4, 13, "scope", "huge", 5),
            &mut negotiated,
        )
        .expect("query")
        .expect("response");
        let (version, generation, code, message) = decode_error_frame(&huge);
        assert_eq!(version, 4);
        assert_eq!(generation, 13);
        assert_eq!(code, "encode");
        assert!(message.contains("512 KiB"), "{message}");

        let ok_again = process_native_frame(
            &mut plugin,
            &query_frame(4, 14, "scope", "ok", 5),
            &mut negotiated,
        )
        .expect("query")
        .expect("response");
        assert_eq!(&ok_again[..3], &[4, 0, 2]);
    }

    #[test]
    fn v4_validation_uses_protocol_limits() {
        let item = QueryItem {
            detail: Some(DynamicDetail {
                title: "T".into(),
                subtitle: String::new(),
                blocks: vec![DetailBlock::Paragraph { text: "P".into() }],
                actions: Vec::new(),
            }),
            ..base_item()
        };
        assert!(encode_query_result_frame(4, 1, &[item]).is_ok());

        let mut oversized = base_item();
        oversized.title = "t".repeat(257);
        let err = encode_query_result_frame(4, 1, &[oversized]).unwrap_err();
        assert!(err.contains("exceeding 256"), "{err}");

        let too_many = vec![base_item(); 257];
        let err = encode_query_result_frame(4, 1, &too_many).unwrap_err();
        assert!(err.contains("257"), "{err}");
    }

    #[test]
    fn write_frame_allows_up_to_the_shared_rpc_frame_limit() {
        assert_eq!(MAX_RPC_FRAME_BYTES, 512 * 1024);
        let mut sink = Vec::new();
        let max_frame = vec![0u8; MAX_RPC_FRAME_BYTES];
        write_frame_to(&mut sink, &max_frame).expect("frame at the limit is allowed");
        assert_eq!(sink.len(), 4 + MAX_RPC_FRAME_BYTES);
        assert_eq!(
            u32::from_le_bytes([sink[0], sink[1], sink[2], sink[3]]) as usize,
            MAX_RPC_FRAME_BYTES
        );

        let too_big = vec![0u8; MAX_RPC_FRAME_BYTES + 1];
        assert!(write_frame_to(&mut Vec::new(), &too_big).is_err());
    }

    #[test]
    fn v3_query_results_enforce_item_limit_and_frame_limit() {
        let too_many = vec![base_item(); MAX_QUERY_ITEMS + 1];
        let err = encode_query_result_frame(RPC_PROTOCOL_VERSION_V3, 1, &too_many).unwrap_err();
        assert!(err.contains("exceeds 256"), "{err}");

        let mut oversized = base_item();
        oversized.action_value = "a".repeat(64 * 1024);
        let items = vec![oversized; 8];
        let err = encode_query_result_frame(RPC_PROTOCOL_VERSION_V3, 2, &items).unwrap_err();
        assert!(err.contains("512 KiB"), "{err}");
    }
}
