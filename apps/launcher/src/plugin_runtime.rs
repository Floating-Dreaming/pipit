//! Centralized plugin runtime lifecycle manager.
//!
//! Owns:
//! - Lazy out-of-process WASM worker supervisor (`PluginSupervisor`)
//! - Enabled-only decoded ZIP `assets/icon.png` raster cache (`48×48` RGBA)
//! - Enabled-only secret-key existence cache (avoiding repeated DPAPI reads)
//! - Host capability broker adapters (WinHTTP + non-blocking notifications + clipboard)

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use pipit_capability_broker::{CapabilityBroker, HostActionSink, HttpTransport};
use pipit_platform_windows::{icons, send_http_request, show_notification};
use pipit_plugin_supervisor::{PluginSupervisor, SupervisorConfig};
use pipit_protocol::{
    rpc::{DynamicActionOutcome, DynamicPluginItem},
    view::IconImage,
};

use crate::plugin_packages::{self, InstalledPlugin, PluginSettingsCache};

struct WinHttpTransport;

impl HttpTransport for WinHttpTransport {
    fn send(
        &mut self,
        method: &str,
        url: &str,
        body: &[u8],
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        send_http_request(method, url, body, timeout_ms, max_bytes)
    }
}

struct HostSink;

impl HostActionSink for HostSink {
    fn notify(&mut self, title: &str, body: &str) -> Result<(), String> {
        show_notification(title, body)
    }

    fn copy_text(&mut self, text: &str) -> Result<(), String> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| format!("无法访问系统剪贴板: {e}"))?;
        clipboard
            .set_text(text.to_owned())
            .map_err(|e| format!("写入剪贴板失败: {e}"))
    }
}

pub struct PluginRuntimeManager {
    supervisor: PluginSupervisor,
    pub decoded_icons: HashMap<String, IconImage>,
    pub secret_keys: HashMap<String, HashSet<String>>,
    storage_dir: PathBuf,
}

impl PluginRuntimeManager {
    pub fn new() -> Self {
        let storage_dir = std::env::var_os("LOCALAPPDATA")
            .map(|base| PathBuf::from(base).join("Pipit").join("plugin-data"))
            .unwrap_or_else(|| std::env::temp_dir().join("pipit-plugin-data"));
        Self {
            supervisor: PluginSupervisor::new(SupervisorConfig::default()),
            decoded_icons: HashMap::new(),
            secret_keys: HashMap::new(),
            storage_dir,
        }
    }

    /// Synchronizes live caches and immediately unloads workers/icons for
    /// disabled or uninstalled plugins.
    pub fn reload(&mut self, installed: &[InstalledPlugin]) {
        let enabled_ids: HashSet<&str> = installed
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.package.id.as_str())
            .collect();

        // Drop icons and secret keys for disabled or removed plugins.
        self.decoded_icons
            .retain(|id, _| enabled_ids.contains(id.as_str()));
        self.secret_keys
            .retain(|id, _| enabled_ids.contains(id.as_str()));

        // Terminate any active WASM worker whose plugin was disabled or uninstalled.
        let to_unload: Vec<String> = installed
            .iter()
            .filter(|p| !p.enabled)
            .map(|p| p.package.id.clone())
            .collect();
        for id in to_unload {
            self.supervisor.unload_plugin(&id);
        }

        // Decode ZIP `assets/icon.png` only for enabled plugins.
        for plugin in installed {
            if !plugin.enabled {
                continue;
            }
            let id = &plugin.package.id;
            if let Some(png_bytes) = &plugin.package.icon_png
                && !self.decoded_icons.contains_key(id)
                && let Ok(raster) = icons::decode_and_normalize_png(png_bytes)
            {
                self.decoded_icons.insert(
                    id.clone(),
                    IconImage {
                        width: raster.width,
                        height: raster.height,
                        rgba: Arc::from(raster.rgba),
                    },
                );
            }
            self.secret_keys
                .insert(id.clone(), plugin_packages::load_plugin_secret_keys(id));
        }
    }

    pub fn refresh_secret_keys(&mut self, plugin_id: &str) {
        self.secret_keys.insert(
            plugin_id.to_owned(),
            plugin_packages::load_plugin_secret_keys(plugin_id),
        );
    }

    pub fn unload_plugin(&mut self, plugin_id: &str, purge_storage: bool) {
        self.supervisor.unload_plugin(plugin_id);
        self.decoded_icons.remove(plugin_id);
        self.secret_keys.remove(plugin_id);
        if purge_storage {
            pipit_capability_broker::purge_plugin_storage(&self.storage_dir, plugin_id);
        }
    }

    pub fn unload_all(&mut self) {
        self.supervisor.unload_all();
    }

    pub fn reap_idle(&mut self) -> usize {
        self.supervisor.reap_idle()
    }

    pub fn active_worker_count(&self) -> usize {
        self.supervisor.active_worker_count()
    }

    pub fn icon_for(&self, plugin_id: &str) -> Option<IconImage> {
        self.decoded_icons.get(plugin_id).cloned()
    }

    pub fn execute_wasm_command(
        &mut self,
        plugin: &InstalledPlugin,
        settings_cache: &PluginSettingsCache,
        command_id: &str,
        argument: &str,
    ) -> Result<DynamicActionOutcome, String> {
        let wasm = plugin
            .package
            .wasm_bytes
            .as_deref()
            .ok_or_else(|| "插件缺少有效的 plugin.wasm 模块".to_owned())?;
        let settings_map = settings_cache
            .get(&plugin.package.id)
            .cloned()
            .unwrap_or_default();
        let settings_vec: Vec<(String, String)> = settings_map
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut broker = CapabilityBroker::new(
            plugin.package.id.clone(),
            plugin.package.permissions.clone(),
            settings_map,
            self.storage_dir.clone(),
            WinHttpTransport,
            HostSink,
        );
        let generation = self.supervisor.next_generation(&plugin.package.id);
        self.supervisor.execute(
            &plugin.package.id,
            wasm,
            &plugin.package.permissions,
            &settings_vec,
            generation,
            command_id,
            argument,
            &mut broker,
        )
    }

    #[allow(dead_code)]
    pub fn query_wasm_scope(
        &mut self,
        plugin: &InstalledPlugin,
        settings_cache: &PluginSettingsCache,
        scope_id: &str,
        query: &str,
        limit: u16,
    ) -> Result<Vec<DynamicPluginItem>, String> {
        let wasm = plugin
            .package
            .wasm_bytes
            .as_deref()
            .ok_or_else(|| "插件缺少有效的 plugin.wasm 模块".to_owned())?;
        let settings_map = settings_cache
            .get(&plugin.package.id)
            .cloned()
            .unwrap_or_default();
        let settings_vec: Vec<(String, String)> = settings_map
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut broker = CapabilityBroker::new(
            plugin.package.id.clone(),
            plugin.package.permissions.clone(),
            settings_map,
            self.storage_dir.clone(),
            WinHttpTransport,
            HostSink,
        );
        let generation = self.supervisor.next_generation(&plugin.package.id);
        self.supervisor.query(
            &plugin.package.id,
            wasm,
            &plugin.package.permissions,
            &settings_vec,
            generation,
            scope_id,
            query,
            limit,
            &mut broker,
        )
    }
}
