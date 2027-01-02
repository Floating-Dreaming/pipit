use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

const APP_NAME: &str = "Pipit";
const LINUX_APP_NAME: &str = "pipit";

/// Writable directories owned by Pipit on the current operating system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
}

impl AppPaths {
    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.conf")
    }

    pub fn quicklinks_file(&self) -> PathBuf {
        self.config.join("quicklinks.tsv")
    }

    pub fn folders_file(&self) -> PathBuf {
        self.config.join("folders.txt")
    }

    pub fn frecency_file(&self) -> PathBuf {
        self.data.join("frecency.tsv")
    }

    pub fn search_history_file(&self) -> PathBuf {
        self.data.join("search-history.tsv")
    }

    pub fn clipboard_store_file(&self) -> PathBuf {
        self.data.join("clipboard.dat")
    }

    /// Session-scoped staged clipboard images (`<sequence>.png`).
    pub fn clipboard_images_dir(&self) -> PathBuf {
        self.data.join("clipboard-images")
    }

    pub fn installed_plugins_dir(&self) -> PathBuf {
        self.data.join("installed-plugins")
    }

    pub fn plugin_data_dir(&self) -> PathBuf {
        self.data.join("plugin-data")
    }

    pub fn plugin_workers_dir(&self) -> PathBuf {
        self.data.join("plugin-workers")
    }

    /// Bounded text log directory (`crash.log`, `last-run.txt`). Kept apart
    /// from the OS crash-dump directory.
    pub fn logs_dir(&self) -> PathBuf {
        self.data.join("logs")
    }

    pub fn icon_cache_dir(&self, schema: &str) -> PathBuf {
        self.cache.join("icons").join(schema)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOs {
    Windows,
    MacOs,
    Linux,
}

impl HostOs {
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Resolves the fixed directory of first-party plugin packages shipped beside
/// the running executable. Only executable-derived locations are accepted.
pub fn bundled_plugin_packages_dir(os: HostOs, executable: &Path) -> Option<PathBuf> {
    executable.file_name()?;
    match os {
        HostOs::Windows => Some(executable.parent()?.join("plugin-packages")),
        HostOs::MacOs => {
            let macos = executable.parent()?;
            if macos.file_name()?.to_str()? != "MacOS" {
                return None;
            }
            let contents = macos.parent()?;
            if contents.file_name()?.to_str()? != "Contents" {
                return None;
            }
            let app = contents.parent()?;
            let app_name = app.file_name()?.to_str()?;
            if app_name.len() <= 4 || !app_name.to_ascii_lowercase().ends_with(".app") {
                return None;
            }
            Some(contents.join("Resources").join("plugin-packages"))
        }
        HostOs::Linux => Some(executable.parent()?.join("plugin-packages")),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathEnvironment {
    pub home: Option<OsString>,
    pub local_app_data: Option<OsString>,
    pub xdg_config_home: Option<OsString>,
    pub xdg_data_home: Option<OsString>,
    pub xdg_cache_home: Option<OsString>,
}

impl PathEnvironment {
    pub fn current() -> Self {
        let home = if cfg!(windows) {
            std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        } else {
            std::env::var_os("HOME")
        };
        Self {
            home,
            local_app_data: std::env::var_os("LOCALAPPDATA"),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME"),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
            xdg_cache_home: std::env::var_os("XDG_CACHE_HOME"),
        }
    }
}

/// Returns the current user's home/profile directory.
pub fn home_dir() -> Option<PathBuf> {
    absolute(PathEnvironment::current().home.as_deref())
}

/// Resolve paths without touching the process environment.
///
/// Relative environment paths are ignored, following the XDG base-directory
/// rule and preventing data from being written relative to the current
/// working directory.
pub fn resolve(os: HostOs, env: &PathEnvironment) -> Option<AppPaths> {
    match os {
        HostOs::Windows => windows_paths(env.local_app_data.as_deref()),
        HostOs::MacOs => macos_paths(env.home.as_deref()),
        HostOs::Linux => linux_paths(env),
    }
}

/// Resolve paths for the operating system this binary was built for.
pub fn current() -> Option<AppPaths> {
    let os = if cfg!(windows) {
        HostOs::Windows
    } else if cfg!(target_os = "macos") {
        HostOs::MacOs
    } else if cfg!(target_os = "linux") {
        HostOs::Linux
    } else {
        return None;
    };
    resolve(os, &PathEnvironment::current())
}

fn windows_paths(local_app_data: Option<&std::ffi::OsStr>) -> Option<AppPaths> {
    let root = absolute(local_app_data)?.join(APP_NAME);
    Some(AppPaths {
        config: root.clone(),
        data: root.clone(),
        cache: root,
    })
}

fn macos_paths(home: Option<&std::ffi::OsStr>) -> Option<AppPaths> {
    let home = absolute(home)?;
    Some(AppPaths {
        config: home
            .join("Library")
            .join("Application Support")
            .join(APP_NAME),
        data: home
            .join("Library")
            .join("Application Support")
            .join(APP_NAME),
        cache: home.join("Library").join("Caches").join(APP_NAME),
    })
}

fn linux_paths(env: &PathEnvironment) -> Option<AppPaths> {
    let home = absolute(env.home.as_deref());
    let config = absolute(env.xdg_config_home.as_deref())
        .or_else(|| home.as_ref().map(|path| path.join(".config")))?
        .join(LINUX_APP_NAME);
    let data = absolute(env.xdg_data_home.as_deref())
        .or_else(|| home.as_ref().map(|path| path.join(".local").join("share")))?
        .join(LINUX_APP_NAME);
    let cache = absolute(env.xdg_cache_home.as_deref())
        .or_else(|| home.as_ref().map(|path| path.join(".cache")))?
        .join(LINUX_APP_NAME);
    Some(AppPaths {
        config,
        data,
        cache,
    })
}

fn absolute(value: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let path = PathBuf::from(value?);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::{HostOs, PathEnvironment, bundled_plugin_packages_dir, resolve};
    use std::path::Path;

    #[test]
    fn bundled_plugins_are_resolved_only_from_the_host_executable_layout() {
        // Backslashes are path separators only under Windows `Path` semantics.
        #[cfg(windows)]
        assert_eq!(
            bundled_plugin_packages_dir(
                HostOs::Windows,
                Path::new(r"C:\Users\demo\AppData\Local\Programs\Pipit\pipit.exe")
            ),
            Some(std::path::PathBuf::from(
                r"C:\Users\demo\AppData\Local\Programs\Pipit\plugin-packages"
            ))
        );
        assert_eq!(
            bundled_plugin_packages_dir(
                HostOs::MacOs,
                Path::new("/Applications/Pipit.app/Contents/MacOS/pipit")
            ),
            Some(std::path::PathBuf::from(
                "/Applications/Pipit.app/Contents/Resources/plugin-packages"
            ))
        );
        assert_eq!(
            bundled_plugin_packages_dir(HostOs::MacOs, Path::new("dist/pipit")),
            None
        );
        assert_eq!(
            bundled_plugin_packages_dir(
                HostOs::MacOs,
                Path::new("/Applications/Other.app/Contents/MacOS/pipit")
            ),
            Some(std::path::PathBuf::from(
                "/Applications/Other.app/Contents/Resources/plugin-packages"
            ))
        );
        assert_eq!(
            bundled_plugin_packages_dir(HostOs::MacOs, Path::new("/tmp/Pipit.app/Contents/pipit")),
            None
        );
        assert_eq!(
            bundled_plugin_packages_dir(
                HostOs::MacOs,
                Path::new("/tmp/Pipit/Contents/MacOS/pipit")
            ),
            None
        );
        assert_eq!(
            bundled_plugin_packages_dir(HostOs::Linux, Path::new("/usr/bin/pipit")),
            Some(std::path::PathBuf::from("/usr/bin/plugin-packages"))
        );
        assert_eq!(
            bundled_plugin_packages_dir(HostOs::Linux, Path::new("/tmp/pipit-dev/pipit")),
            Some(std::path::PathBuf::from("/tmp/pipit-dev/plugin-packages"))
        );
    }

    #[cfg(target_os = "macos")]
    fn environment(home: &str) -> PathEnvironment {
        PathEnvironment {
            home: Some(std::ffi::OsString::from(home)),
            ..PathEnvironment::default()
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_keeps_local_app_data_as_the_single_root() {
        let env = PathEnvironment {
            local_app_data: Some(std::ffi::OsString::from(r"C:\Users\demo\AppData\Local")),
            ..PathEnvironment::default()
        };
        let paths = resolve(HostOs::Windows, &env).unwrap();
        assert_eq!(paths.config_dir(), paths.data_dir());
        assert_eq!(paths.data_dir(), paths.cache_dir());
        assert_eq!(
            paths.settings_file(),
            paths.data_dir().join("settings.conf")
        );
        assert_eq!(paths.logs_dir(), paths.data_dir().join("logs"));
        assert_eq!(
            paths.icon_cache_dir("v2"),
            paths.cache_dir().join("icons").join("v2")
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_separates_application_support_and_caches() {
        use std::path::Path;

        let paths = resolve(HostOs::MacOs, &environment("/Users/demo")).unwrap();
        assert_eq!(
            paths.config_dir(),
            Path::new("/Users/demo/Library/Application Support/Pipit")
        );
        assert_eq!(
            paths.cache_dir(),
            Path::new("/Users/demo/Library/Caches/Pipit")
        );
        assert_eq!(paths.config_dir(), paths.data_dir());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_uses_xdg_overrides_and_ignores_relative_values() {
        use std::{ffi::OsString, path::Path};

        let env = PathEnvironment {
            home: Some(OsString::from("/home/demo")),
            xdg_config_home: Some(OsString::from("relative/config")),
            xdg_data_home: Some(OsString::from("/data/demo")),
            xdg_cache_home: Some(OsString::from("/cache/demo")),
            ..PathEnvironment::default()
        };
        let paths = resolve(HostOs::Linux, &env).unwrap();
        assert_eq!(paths.config_dir(), Path::new("/home/demo/.config/pipit"));
        assert_eq!(paths.data_dir(), Path::new("/data/demo/pipit"));
        assert_eq!(paths.cache_dir(), Path::new("/cache/demo/pipit"));
    }

    #[cfg(windows)]
    #[test]
    fn invalid_roots_do_not_fall_back_to_the_working_directory() {
        let env = PathEnvironment {
            local_app_data: Some(std::ffi::OsString::from("relative")),
            ..PathEnvironment::default()
        };
        assert!(resolve(HostOs::Windows, &env).is_none());
    }
}
