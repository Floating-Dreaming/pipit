#![forbid(unsafe_code)]

//! Target-selected host services.
//!
//! Application and UI code depend on this crate instead of a concrete
//! operating-system adapter. Unsupported operations are explicit errors or
//! capability states, never silently successful empty results.

pub use pipit_platform_api::{AppPaths, Capability, CapabilityStatus, home_dir, paths};

#[cfg(windows)]
pub use pipit_platform_windows::*;

#[cfg(target_os = "macos")]
pub use pipit_platform_macos::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
compile_error!("Pipit has no host platform adapter for this operating system");

/// Returns the current user-visible availability of a host capability.
pub fn capability_status(capability: Capability) -> CapabilityStatus {
    #[cfg(windows)]
    {
        let _ = capability;
        CapabilityStatus::Available
    }

    #[cfg(target_os = "macos")]
    match capability {
        Capability::WindowManagement if !window_access() => {
            CapabilityStatus::RequiresPermission("Accessibility")
        }
        Capability::SingleInstance => {
            CapabilityStatus::Unavailable("macOS single-instance activation is not implemented")
        }
        Capability::SystemActions => CapabilityStatus::Unavailable(
            "only part of the macOS system-action catalog is implemented",
        ),
        _ => CapabilityStatus::Available,
    }

    #[cfg(target_os = "linux")]
    {
        let _ = capability;
        CapabilityStatus::Unavailable("the Linux desktop adapter is not implemented yet")
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = capability;
        CapabilityStatus::Unavailable("this operating system is not supported")
    }
}

#[cfg(test)]
mod tests {
    use super::{Capability, CapabilityStatus, capability_status};

    #[test]
    fn global_hotkey_status_matches_the_selected_platform_adapter() {
        assert_eq!(
            capability_status(Capability::GlobalHotkey).is_available(),
            cfg!(any(windows, target_os = "macos"))
        );
        if cfg!(target_os = "linux") {
            assert!(matches!(
                capability_status(Capability::GlobalHotkey),
                CapabilityStatus::Unavailable(_)
            ));
        }
    }
}
