//! Login auto-start registration through `~/Library/LaunchAgents`.

use std::path::Path;

pub const MACOS_LAUNCH_AGENT_LABEL: &str = "com.pipit.launcher";

pub fn render_macos_launch_agent_plist(exe_path: &Path) -> String {
    let escaped = xml_escape(&exe_path.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{MACOS_LAUNCH_AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{escaped}</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn plist_path() -> Option<std::path::PathBuf> {
    pipit_platform_api::home_dir().map(|home| {
        home.join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_LAUNCH_AGENT_LABEL}.plist"))
    })
}

pub fn is_auto_start_enabled() -> bool {
    plist_path().is_some_and(|path| path.exists())
}

pub fn set_auto_start_enabled(enabled: bool) -> Result<(), String> {
    let path = plist_path().ok_or_else(|| "unable to locate ~/Library/LaunchAgents".to_owned())?;
    if enabled {
        let executable =
            std::env::current_exe().map_err(|error| format!("unable to locate Pipit: {error}"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create LaunchAgents: {error}"))?;
        }
        std::fs::write(&path, render_macos_launch_agent_plist(&executable))
            .map_err(|error| format!("failed to write LaunchAgent: {error}"))
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("failed to remove LaunchAgent: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_escapes_xml_and_adds_hidden_argument() {
        let plist = render_macos_launch_agent_plist(Path::new("/Applications/A&B <Pipit>.app"));
        assert!(plist.contains("/Applications/A&amp;B &lt;Pipit&gt;.app"));
        assert!(plist.contains("<string>--hidden</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
    }
}
