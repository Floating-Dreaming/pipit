use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest,
    wire::{Reader, encode_action_response as encode_action_payload, push_str},
};

const RPC_PROTOCOL_VERSION: u16 = 3;
const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
const MAX_FILESYSTEM_READ_ROOTS: usize = 24;
static NEXT_CALL_ID: AtomicU64 = AtomicU64::new(1);

fn write_frame(frame: &[u8]) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    let len = u32::try_from(frame.len()).map_err(|_| "RPC frame is too large".to_owned())?;
    stdout
        .write_all(&len.to_le_bytes())
        .and_then(|_| stdout.write_all(frame))
        .and_then(|_| stdout.flush())
        .map_err(|error| format!("write RPC frame: {error}"))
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
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(format!(
            "RPC frame length {len} is outside 1..={MAX_FRAME_BYTES}"
        ));
    }
    let mut frame = vec![0u8; len];
    stdin
        .read_exact(&mut frame)
        .map_err(|error| format!("read RPC frame body: {error}"))?;
    Ok(Some(frame))
}

fn frame_with_version(tag: u8) -> Vec<u8> {
    let mut frame = Vec::with_capacity(32);
    frame.extend_from_slice(&RPC_PROTOCOL_VERSION.to_le_bytes());
    frame.push(tag);
    frame
}

fn parse_frame(frame: &[u8]) -> Result<(u8, Reader<'_>), String> {
    let mut reader = Reader::new(frame);
    let version = reader
        .u16()
        .ok_or_else(|| "truncated RPC version".to_owned())?;
    if version != RPC_PROTOCOL_VERSION {
        return Err(format!(
            "RPC protocol version mismatch: expected {RPC_PROTOCOL_VERSION}, got {version}"
        ));
    }
    let tag = reader
        .u8()
        .ok_or_else(|| "missing RPC message tag".to_owned())?;
    Ok((tag, reader))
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

fn encode_query_items(generation: u64, items: &[QueryItem]) -> Vec<u8> {
    let mut frame = frame_with_version(2);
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

fn encode_action_response(generation: u64, response: ActionResponse) -> Vec<u8> {
    let mut frame = frame_with_version(3);
    frame.extend_from_slice(&generation.to_le_bytes());
    let payload = encode_action_payload(&response);
    frame.extend_from_slice(&payload);
    frame
}

fn send_error(generation: u64, code: &str, message: &str) {
    let mut frame = frame_with_version(5);
    frame.extend_from_slice(&generation.to_le_bytes());
    push_str(&mut frame, code);
    push_str(&mut frame, message);
    let _ = write_frame(&frame);
}

pub fn call_host(request: &[u8]) -> Option<Vec<u8>> {
    let call_id = NEXT_CALL_ID.fetch_add(1, Ordering::Relaxed);
    let mut frame = frame_with_version(4);
    frame.extend_from_slice(&call_id.to_le_bytes());
    frame.extend_from_slice(request);
    write_frame(&frame).ok()?;

    let response = read_frame().ok()??;
    let (tag, mut reader) = parse_frame(&response).ok()?;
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

pub fn serve_native<P>() -> Result<(), String>
where
    P: PipitPlugin + Default,
{
    let mut plugin = P::default();
    loop {
        let Some(frame) = read_frame()? else {
            return Ok(());
        };
        let (tag, mut reader) = parse_frame(&frame)?;
        match tag {
            6 => {
                reader.str().ok_or_else(|| "missing plugin id".to_owned())?;
                skip_permissions(&mut reader)
                    .ok_or_else(|| "invalid permissions in InitNative".to_owned())?;
                skip_settings(&mut reader)
                    .ok_or_else(|| "invalid settings in InitNative".to_owned())?;
                write_frame(&frame_with_version(1))?;
            }
            2 => {
                let Some((generation, request)) = decode_query_request(&mut reader) else {
                    send_error(0, "decode", "invalid Query request");
                    continue;
                };
                let items = plugin.query(request);
                write_frame(&encode_query_items(generation, &items))?;
            }
            3 => {
                let Some((generation, request)) = decode_action_request(&mut reader) else {
                    send_error(0, "decode", "invalid Execute request");
                    continue;
                };
                let response = plugin.execute(request);
                write_frame(&encode_action_response(generation, response))?;
            }
            4 => {
                send_error(0, "unexpected", "unexpected HostResult outside a host call");
            }
            5 => return Ok(()),
            other => {
                send_error(0, "decode", &format!("unknown request tag {other}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
