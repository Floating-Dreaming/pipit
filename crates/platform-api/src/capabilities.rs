/// A user-visible host capability that may vary by operating system,
/// session type, or permission state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Capability {
    GlobalHotkey,
    AppDiscovery,
    IconExtraction,
    ClipboardMonitoring,
    ProtectedClipboardStorage,
    WindowManagement,
    SystemActions,
    FileDialogs,
    Autostart,
    Notifications,
    SingleInstance,
}

/// Whether a capability can currently be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityStatus {
    Available,
    RequiresPermission(&'static str),
    Unavailable(&'static str),
}

impl CapabilityStatus {
    pub const fn is_available(self) -> bool {
        matches!(self, Self::Available)
    }
}
