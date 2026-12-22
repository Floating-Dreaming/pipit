//! Native notification delivery through the macOS user session.

pub fn show_notification(title: &str, body: &str) -> Result<(), String> {
    let escaped_title = title.replace('\\', "\\\\").replace('"', "\\\"");
    let escaped_body = body.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("display notification \"{escaped_body}\" with title \"{escaped_title}\"");
    std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .spawn()
        .map_err(|error| format!("failed to launch osascript: {error}"))?;
    Ok(())
}
