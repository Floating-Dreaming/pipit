//! Data-driven IDE product table.
//!
//! Every scan, launch, process, window-title, and scope rule in the plugin is
//! derived from the single `PROVIDERS` table below so product knowledge is not
//! duplicated across feature code.

use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdeFamily {
    VSCode,
    JetBrains,
    Zed,
    Sublime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct JetBrainsConfigPrefix {
    /// Configuration directory prefix under the JetBrains settings root.
    pub prefix: &'static str,
    /// Stable product label used in the project source before the version.
    pub source_label: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IdeProvider {
    pub id: &'static str,
    pub label: &'static str,
    pub family: IdeFamily,
    /// VS Code family: `globalStorage/storage.json` product directory names.
    pub vscode_storage_dirs: &'static [&'static str],
    /// VS Code family: window-title app marker segment suffixes.
    pub vscode_title_markers: &'static [&'static [&'static str]],
    /// JetBrains family: known configuration directory prefixes.
    pub jetbrains_prefixes: &'static [JetBrainsConfigPrefix],
    /// Ordered Windows program candidates.
    pub windows_programs: &'static [&'static str],
    /// macOS CLI program candidate (product lowercase name).
    pub macos_program: &'static str,
    /// Lowercase Windows process image names.
    pub windows_processes: &'static [&'static str],
    /// Lowercase macOS application process names.
    pub macos_processes: &'static [&'static str],
}

const VSCODE_PROVIDERS: &[IdeProvider] = &[
    IdeProvider {
        id: "vscode",
        label: "VS Code",
        family: IdeFamily::VSCode,
        vscode_storage_dirs: &["Code"],
        vscode_title_markers: &[&["Visual Studio Code"], &["Code"]],
        jetbrains_prefixes: &[],
        windows_programs: &["code"],
        macos_program: "code",
        windows_processes: &["code.exe"],
        macos_processes: &["visual studio code", "code"],
    },
    IdeProvider {
        id: "vscode-insiders",
        label: "VS Code Insiders",
        family: IdeFamily::VSCode,
        vscode_storage_dirs: &["Code - Insiders"],
        vscode_title_markers: &[&["Visual Studio Code", "Insiders"], &["Code", "Insiders"]],
        jetbrains_prefixes: &[],
        windows_programs: &["code-insiders"],
        macos_program: "code-insiders",
        windows_processes: &["code - insiders.exe"],
        macos_processes: &["visual studio code - insiders", "code - insiders"],
    },
    IdeProvider {
        id: "vscodium",
        label: "VSCodium",
        family: IdeFamily::VSCode,
        vscode_storage_dirs: &["VSCodium"],
        vscode_title_markers: &[&["VSCodium"]],
        jetbrains_prefixes: &[],
        windows_programs: &["codium"],
        macos_program: "codium",
        windows_processes: &["vscodium.exe"],
        macos_processes: &["vscodium"],
    },
];

const INTELLIJ_PREFIXES: &[JetBrainsConfigPrefix] = &[
    JetBrainsConfigPrefix {
        prefix: "IntelliJIdea",
        source_label: "IntelliJ IDEA",
    },
    JetBrainsConfigPrefix {
        prefix: "IdeaIC",
        source_label: "IntelliJ IDEA Community",
    },
];

const PYCHARM_PREFIXES: &[JetBrainsConfigPrefix] = &[
    JetBrainsConfigPrefix {
        prefix: "PyCharmCE",
        source_label: "PyCharm Community",
    },
    JetBrainsConfigPrefix {
        prefix: "PyCharm",
        source_label: "PyCharm",
    },
];

const WEBSTORM_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "WebStorm",
    source_label: "WebStorm",
}];

const GOLAND_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "GoLand",
    source_label: "GoLand",
}];

const CLION_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "CLion",
    source_label: "CLion",
}];

const RIDER_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "Rider",
    source_label: "Rider",
}];

const RUSTROVER_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "RustRover",
    source_label: "RustRover",
}];

const PHPSTORM_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "PhpStorm",
    source_label: "PhpStorm",
}];

const DATAGRIP_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "DataGrip",
    source_label: "DataGrip",
}];

const RUBYMINE_PREFIXES: &[JetBrainsConfigPrefix] = &[JetBrainsConfigPrefix {
    prefix: "RubyMine",
    source_label: "RubyMine",
}];

const JETBRAINS_PROVIDERS: &[IdeProvider] = &[
    IdeProvider {
        id: "idea",
        label: "IntelliJ IDEA",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: INTELLIJ_PREFIXES,
        windows_programs: &["idea", "idea64"],
        macos_program: "idea",
        windows_processes: &["idea.exe", "idea64.exe"],
        macos_processes: &["intellij idea"],
    },
    IdeProvider {
        id: "pycharm",
        label: "PyCharm",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: PYCHARM_PREFIXES,
        windows_programs: &["pycharm", "pycharm64"],
        macos_program: "pycharm",
        windows_processes: &["pycharm.exe", "pycharm64.exe"],
        macos_processes: &["pycharm"],
    },
    IdeProvider {
        id: "webstorm",
        label: "WebStorm",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: WEBSTORM_PREFIXES,
        windows_programs: &["webstorm", "webstorm64"],
        macos_program: "webstorm",
        windows_processes: &["webstorm.exe", "webstorm64.exe"],
        macos_processes: &["webstorm"],
    },
    IdeProvider {
        id: "goland",
        label: "GoLand",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: GOLAND_PREFIXES,
        windows_programs: &["goland", "goland64"],
        macos_program: "goland",
        windows_processes: &["goland.exe", "goland64.exe"],
        macos_processes: &["goland"],
    },
    IdeProvider {
        id: "clion",
        label: "CLion",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: CLION_PREFIXES,
        windows_programs: &["clion", "clion64"],
        macos_program: "clion",
        windows_processes: &["clion.exe", "clion64.exe"],
        macos_processes: &["clion"],
    },
    IdeProvider {
        id: "rider",
        label: "Rider",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: RIDER_PREFIXES,
        windows_programs: &["rider", "rider64"],
        macos_program: "rider",
        windows_processes: &["rider.exe", "rider64.exe"],
        macos_processes: &["rider"],
    },
    IdeProvider {
        id: "rustrover",
        label: "RustRover",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: RUSTROVER_PREFIXES,
        windows_programs: &["rustrover", "rustrover64"],
        macos_program: "rustrover",
        windows_processes: &["rustrover.exe", "rustrover64.exe"],
        macos_processes: &["rustrover"],
    },
    IdeProvider {
        id: "phpstorm",
        label: "PhpStorm",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: PHPSTORM_PREFIXES,
        windows_programs: &["phpstorm", "phpstorm64"],
        macos_program: "phpstorm",
        windows_processes: &["phpstorm.exe", "phpstorm64.exe"],
        macos_processes: &["phpstorm"],
    },
    IdeProvider {
        id: "datagrip",
        label: "DataGrip",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: DATAGRIP_PREFIXES,
        windows_programs: &["datagrip", "datagrip64"],
        macos_program: "datagrip",
        windows_processes: &["datagrip.exe", "datagrip64.exe"],
        macos_processes: &["datagrip"],
    },
    IdeProvider {
        id: "rubymine",
        label: "RubyMine",
        family: IdeFamily::JetBrains,
        vscode_storage_dirs: &[],
        vscode_title_markers: &[],
        jetbrains_prefixes: RUBYMINE_PREFIXES,
        windows_programs: &["rubymine", "rubymine64"],
        macos_program: "rubymine",
        windows_processes: &["rubymine.exe", "rubymine64.exe"],
        macos_processes: &["rubymine"],
    },
];

const ZED_PROVIDERS: &[IdeProvider] = &[IdeProvider {
    id: "zed",
    label: "Zed",
    family: IdeFamily::Zed,
    vscode_storage_dirs: &[],
    vscode_title_markers: &[],
    jetbrains_prefixes: &[],
    windows_programs: &["zed"],
    macos_program: "zed",
    windows_processes: &["zed.exe"],
    macos_processes: &["zed"],
}];

const SUBLIME_PROVIDERS: &[IdeProvider] = &[IdeProvider {
    id: "sublime",
    label: "Sublime Text",
    family: IdeFamily::Sublime,
    vscode_storage_dirs: &[],
    vscode_title_markers: &[],
    jetbrains_prefixes: &[],
    windows_programs: &["subl"],
    macos_program: "subl",
    windows_processes: &["sublime_text.exe"],
    macos_processes: &["sublime text"],
}];

pub(crate) fn providers() -> impl Iterator<Item = &'static IdeProvider> {
    VSCODE_PROVIDERS
        .iter()
        .chain(JETBRAINS_PROVIDERS.iter())
        .chain(ZED_PROVIDERS.iter())
        .chain(SUBLIME_PROVIDERS.iter())
}

pub(crate) fn provider_by_id(id: &str) -> Option<&'static IdeProvider> {
    let id = id.trim();
    providers().find(|provider| provider.id == id)
}

impl IdeProvider {
    pub(crate) fn is_vscode(&self) -> bool {
        self.family == IdeFamily::VSCode
    }

    pub(crate) fn is_jetbrains(&self) -> bool {
        self.family == IdeFamily::JetBrains
    }

    pub(crate) fn is_zed(&self) -> bool {
        self.family == IdeFamily::Zed
    }

    pub(crate) fn is_sublime(&self) -> bool {
        self.family == IdeFamily::Sublime
    }

    pub(crate) fn scope_matches(&self, scope_id: &str) -> bool {
        match scope_id {
            "vscode" => self.is_vscode(),
            "idea" => self.id == "idea",
            "jetbrains" => self.is_jetbrains(),
            "zed" => self.is_zed(),
            "sublime" => self.is_sublime(),
            _ => true,
        }
    }

    /// Required product markers for title matching of the newer post-title
    /// families. VS Code and JetBrains keep their family-specific rules.
    pub(crate) fn product_title_markers(&self) -> &'static [&'static str] {
        match self.family {
            IdeFamily::Zed => &["Zed"],
            IdeFamily::Sublime => &["Sublime Text"],
            IdeFamily::VSCode | IdeFamily::JetBrains => &[],
        }
    }

    /// Titles that must never match this provider (for example Zed Preview).
    pub(crate) fn title_exclusions(&self) -> &'static [&'static str] {
        match self.family {
            IdeFamily::Zed => &["Zed Preview", "Zed Dev"],
            IdeFamily::Sublime | IdeFamily::VSCode | IdeFamily::JetBrains => &[],
        }
    }

    /// Ordered program candidates for one platform.
    pub(crate) fn programs_for_platform(&self, windows: bool) -> Vec<&'static str> {
        if windows {
            self.windows_programs.to_vec()
        } else {
            vec![self.macos_program]
        }
    }

    pub(crate) fn process_matches(&self, process_name: &str) -> bool {
        let process = process_name.trim().to_ascii_lowercase();
        if process.is_empty() {
            return false;
        }
        if process.ends_with(".exe") {
            return self.windows_processes.contains(&process.as_str());
        }
        if self.family == IdeFamily::Zed {
            return process == "zed";
        }
        self.macos_processes
            .iter()
            .any(|alias| app_process_matches(&process, alias))
    }

    /// Locates the project segment in a VS Code-family window title using this
    /// provider's own app markers.
    pub(crate) fn vscode_project_segment<'a>(&self, segments: &[&'a str]) -> Option<&'a str> {
        if self.family != IdeFamily::VSCode {
            return None;
        }
        for marker in self.vscode_title_markers {
            if marker.is_empty() || segments.len() <= marker.len() {
                continue;
            }
            let start = segments.len() - marker.len();
            let matched = segments[start..]
                .iter()
                .zip(marker.iter())
                .all(|(segment, expected)| segment.trim().eq_ignore_ascii_case(expected));
            if matched {
                return Some(segments[start - 1]);
            }
        }
        if segments.len() == 1 {
            let segment = segments[0].trim();
            let is_app_marker = self
                .vscode_title_markers
                .iter()
                .flat_map(|marker| marker.iter())
                .any(|marker| segment.eq_ignore_ascii_case(marker));
            if !is_app_marker {
                return Some(segments[0]);
            }
        }
        None
    }
}

/// A macOS process name matches an app alias exactly, or carries a product
/// suffix such as " CE" or " Community Edition". A dash suffix marks a
/// different product ("Visual Studio Code - Insiders") and must not match.
/// Any suffix containing a `Helper` word (for example "PyCharm CE Helper") is
/// a support process, not the IDE window.
fn app_process_matches(process: &str, alias: &str) -> bool {
    if process == alias {
        return true;
    }
    let Some(rest) = process.strip_prefix(alias) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(' ') else {
        return false;
    };
    let suffix = rest.trim_start();
    suffix.chars().next().is_some_and(char::is_alphanumeric)
        && !suffix
            .split(|character: char| !character.is_ascii_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("helper"))
}

/// Matches a JetBrains configuration directory using the longest known product
/// prefix followed by a numeric version suffix.
pub(crate) fn jetbrains_config_match(
    directory: &str,
) -> Option<(&'static IdeProvider, JetBrainsConfigPrefix, &str)> {
    let mut best: Option<(&'static IdeProvider, JetBrainsConfigPrefix, &str)> = None;
    for provider in JETBRAINS_PROVIDERS {
        for prefix in provider.jetbrains_prefixes {
            let Some(version) = directory.strip_prefix(prefix.prefix) else {
                continue;
            };
            if !is_jetbrains_version_suffix(version) {
                continue;
            }
            let longer =
                best.is_none_or(|(_, current, _)| prefix.prefix.len() > current.prefix.len());
            if longer {
                best = Some((provider, *prefix, version));
            }
        }
    }
    best
}

fn is_jetbrains_version_suffix(suffix: &str) -> bool {
    let mut characters = suffix.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_digit()
        && characters.all(|character| character.is_ascii_digit() || character == '.')
}

/// Compares numeric JetBrains version strings segment by segment so that
/// `2025.10` sorts as newer than `2025.2`.
pub(crate) fn compare_jetbrains_versions(left: &str, right: &str) -> Ordering {
    let mut left_segments = left.split('.');
    let mut right_segments = right.split('.');
    loop {
        match (left_segments.next(), right_segments.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(segment)) => {
                if !is_zero_version_segment(segment) {
                    return Ordering::Less;
                }
            }
            (Some(segment), None) => {
                if !is_zero_version_segment(segment) {
                    return Ordering::Greater;
                }
            }
            (Some(left_segment), Some(right_segment)) => {
                let ordering = compare_version_segments(left_segment, right_segment);
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
        }
    }
}

fn compare_version_segments(left: &str, right: &str) -> Ordering {
    let left = left.trim_start_matches('0');
    let right = right.trim_start_matches('0');
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

fn is_zero_version_segment(segment: &str) -> bool {
    segment.bytes().all(|byte| byte == b'0')
}

pub(crate) fn split_title_segments(title: &str) -> Vec<&str> {
    let mut segments = vec![title];
    for separator in [" - ", " – ", " — ", " | "] {
        segments = segments
            .into_iter()
            .flat_map(|segment| segment.split(separator))
            .collect();
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED_PROVIDERS: [(&str, &str); 15] = [
        ("vscode", "VS Code"),
        ("vscode-insiders", "VS Code Insiders"),
        ("vscodium", "VSCodium"),
        ("idea", "IntelliJ IDEA"),
        ("pycharm", "PyCharm"),
        ("webstorm", "WebStorm"),
        ("goland", "GoLand"),
        ("clion", "CLion"),
        ("rider", "Rider"),
        ("rustrover", "RustRover"),
        ("phpstorm", "PhpStorm"),
        ("datagrip", "DataGrip"),
        ("rubymine", "RubyMine"),
        ("zed", "Zed"),
        ("sublime", "Sublime Text"),
    ];

    fn provider(id: &str) -> &'static IdeProvider {
        provider_by_id(id).expect("known provider")
    }

    #[test]
    fn table_contains_the_fifteen_stable_providers() {
        assert_eq!(providers().count(), 15);
        for (id, label) in EXPECTED_PROVIDERS {
            let found = provider(id);
            assert_eq!(found.id, id);
            assert_eq!(found.label, label);
        }
        assert!(provider_by_id("unknown").is_none());
        assert!(provider_by_id("zed-preview").is_none());
        assert!(provider_by_id("  pycharm  ").is_some());
        let mut ids = providers().map(|provider| provider.id).collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 15);
    }

    #[test]
    fn vscode_storage_directories_and_title_markers_are_per_product() {
        assert_eq!(provider("vscode").vscode_storage_dirs, ["Code"]);
        assert_eq!(
            provider("vscode-insiders").vscode_storage_dirs,
            ["Code - Insiders"]
        );
        assert_eq!(provider("vscodium").vscode_storage_dirs, ["VSCodium"]);

        let segment = |id: &str, title: &str| {
            let provider = provider(id);
            provider
                .vscode_project_segment(&split_title_segments(title))
                .map(str::to_owned)
        };

        assert_eq!(
            segment("vscode", "main.rs - pipit - Visual Studio Code").as_deref(),
            Some("pipit")
        );
        assert_eq!(segment("vscode", "pipit - Code").as_deref(), Some("pipit"));
        assert_eq!(
            segment("vscode", "main.rs - pipit - Visual Studio Code - Insiders"),
            None
        );
        assert_eq!(segment("vscode", "main.rs - pipit - VSCodium"), None);

        assert_eq!(
            segment(
                "vscode-insiders",
                "main.rs - pipit - Visual Studio Code - Insiders"
            )
            .as_deref(),
            Some("pipit")
        );
        assert_eq!(
            segment("vscode-insiders", "pipit - Code - Insiders").as_deref(),
            Some("pipit")
        );
        assert_eq!(
            segment("vscode-insiders", "main.rs - pipit - Visual Studio Code"),
            None
        );
        assert_eq!(
            segment("vscode-insiders", "main.rs - pipit - VSCodium"),
            None
        );

        assert_eq!(
            segment("vscodium", "main.rs - pipit - VSCodium").as_deref(),
            Some("pipit")
        );
        assert_eq!(
            segment("vscodium", "main.rs - pipit - Visual Studio Code"),
            None
        );
        assert_eq!(
            segment(
                "vscodium",
                "main.rs - pipit - Visual Studio Code - Insiders"
            ),
            None
        );

        assert_eq!(segment("vscode", "pipit").as_deref(), Some("pipit"));
        assert_eq!(segment("vscode", "Visual Studio Code"), None);
        assert_eq!(
            segment("vscode", "main.rs - pipit - Visual Studio Code").as_deref(),
            Some("pipit")
        );
    }

    #[test]
    fn launch_programs_cover_windows_and_macos_for_all_providers() {
        assert_eq!(provider("vscode").programs_for_platform(true), ["code"]);
        assert_eq!(provider("vscode").programs_for_platform(false), ["code"]);
        assert_eq!(
            provider("vscode-insiders").programs_for_platform(true),
            ["code-insiders"]
        );
        assert_eq!(
            provider("vscode-insiders").programs_for_platform(false),
            ["code-insiders"]
        );
        assert_eq!(provider("vscodium").programs_for_platform(true), ["codium"]);
        assert_eq!(
            provider("vscodium").programs_for_platform(false),
            ["codium"]
        );

        for id in [
            "idea",
            "pycharm",
            "webstorm",
            "goland",
            "clion",
            "rider",
            "rustrover",
            "phpstorm",
            "datagrip",
            "rubymine",
        ] {
            let provider = provider(id);
            assert_eq!(provider.macos_program, id);
            assert_eq!(
                provider.programs_for_platform(true),
                [id, format!("{id}64").as_str()]
            );
            assert_eq!(provider.programs_for_platform(false), [id]);
        }
        assert_eq!(provider("zed").programs_for_platform(true), ["zed"]);
        assert_eq!(provider("zed").programs_for_platform(false), ["zed"]);
        assert_eq!(provider("sublime").programs_for_platform(true), ["subl"]);
        assert_eq!(provider("sublime").programs_for_platform(false), ["subl"]);
    }

    #[test]
    fn process_matching_uses_product_specific_exe_and_app_names() {
        let vscode = provider("vscode");
        assert!(vscode.process_matches("Code.exe"));
        assert!(vscode.process_matches("Visual Studio Code"));
        assert!(vscode.process_matches("Code"));
        assert!(!vscode.process_matches("Code - Insiders.exe"));
        assert!(!vscode.process_matches("Visual Studio Code - Insiders"));
        assert!(!vscode.process_matches("VSCodium.exe"));

        let insiders = provider("vscode-insiders");
        assert!(insiders.process_matches("Code - Insiders.exe"));
        assert!(insiders.process_matches("Visual Studio Code - Insiders"));
        assert!(insiders.process_matches("Code - Insiders"));
        assert!(!insiders.process_matches("Code.exe"));
        assert!(!insiders.process_matches("Visual Studio Code"));
        assert!(!insiders.process_matches("VSCodium.exe"));

        let vscodium = provider("vscodium");
        assert!(vscodium.process_matches("VSCodium.exe"));
        assert!(vscodium.process_matches("VSCodium"));
        assert!(!vscodium.process_matches("Code.exe"));
        assert!(!vscodium.process_matches("Visual Studio Code"));

        for id in [
            "idea",
            "pycharm",
            "webstorm",
            "goland",
            "clion",
            "rider",
            "rustrover",
            "phpstorm",
            "datagrip",
            "rubymine",
        ] {
            let provider = provider(id);
            assert!(provider.process_matches(&format!("{id}.exe")));
            assert!(provider.process_matches(&format!("{id}64.exe")));
            assert!(provider.process_matches(&format!("{id}64.EXE")));
            assert!(provider.process_matches(provider.label));
        }

        assert!(provider("pycharm").process_matches("PyCharm CE"));
        assert!(provider("pycharm").process_matches("PyCharm Community Edition"));
        assert!(provider("idea").process_matches("IntelliJ IDEA CE"));
        assert!(provider("idea").process_matches("IntelliJ IDEA Ultimate"));
        assert!(!provider("pycharm").process_matches("PyCharm Helper"));
        assert!(!provider("pycharm").process_matches("PyCharm CE Helper"));
        assert!(!provider("pycharm").process_matches("PyCharm Community Edition Helper (GPU)"));
        assert!(!provider("idea").process_matches("IntelliJ IDEA CE Helper"));
        assert!(!provider("webstorm").process_matches("WebStorm Helper"));
        assert!(!provider("vscode").process_matches("Visual Studio Code Helper (Renderer)"));
        assert!(!provider("pycharm").process_matches("idea64.exe"));
        assert!(!provider("pycharm").process_matches("IntelliJ IDEA"));
        assert!(!provider("webstorm").process_matches("PyCharm"));
        assert!(!provider("webstorm").process_matches("WebStorm Helper.exe"));
        assert!(!provider("idea").process_matches("Safari"));
        assert!(!provider("idea").process_matches(""));

        let zed = provider("zed");
        assert!(zed.process_matches("zed.exe"));
        assert!(zed.process_matches("Zed"));
        assert!(!zed.process_matches("Zed Preview"));
        assert!(!zed.process_matches("Code.exe"));
        let sublime = provider("sublime");
        assert!(sublime.process_matches("sublime_text.exe"));
        assert!(sublime.process_matches("Sublime Text"));
        assert!(!sublime.process_matches("Sublime Text Helper"));
        assert!(!sublime.process_matches("Code.exe"));
    }

    #[test]
    fn scopes_cover_legacy_ids_root_and_jetbrains() {
        let ids_for = |scope: &str| {
            providers()
                .filter(|provider| provider.scope_matches(scope))
                .map(|provider| provider.id)
                .collect::<Vec<_>>()
        };

        assert_eq!(ids_for("ide-projects").len(), 15);
        assert_eq!(ids_for("vscode"), ["vscode", "vscode-insiders", "vscodium"]);
        assert_eq!(ids_for("idea"), ["idea"]);
        let jetbrains = ids_for("jetbrains");
        assert_eq!(jetbrains.len(), 10);
        assert!(jetbrains.contains(&"pycharm"));
        assert!(jetbrains.contains(&"rubymine"));
        assert!(!jetbrains.contains(&"vscode"));
        assert!(jetbrains.contains(&"idea"));
        assert_eq!(ids_for("zed"), ["zed"]);
        assert_eq!(ids_for("sublime"), ["sublime"]);
    }

    #[test]
    fn jetbrains_config_directories_use_longest_prefix_and_version_suffix() {
        let cases = [
            ("IntelliJIdea2025.3", "idea", "IntelliJ IDEA", "2025.3"),
            ("IdeaIC2025.3", "idea", "IntelliJ IDEA Community", "2025.3"),
            ("PyCharm2025.1", "pycharm", "PyCharm", "2025.1"),
            ("PyCharmCE2025.1", "pycharm", "PyCharm Community", "2025.1"),
            ("WebStorm2025.1", "webstorm", "WebStorm", "2025.1"),
            ("GoLand2025.1", "goland", "GoLand", "2025.1"),
            ("CLion2025.1", "clion", "CLion", "2025.1"),
            ("Rider2025.1", "rider", "Rider", "2025.1"),
            ("RustRover2025.1", "rustrover", "RustRover", "2025.1"),
            ("PhpStorm2025.1", "phpstorm", "PhpStorm", "2025.1"),
            ("DataGrip2025.1", "datagrip", "DataGrip", "2025.1"),
            ("RubyMine2025.1", "rubymine", "RubyMine", "2025.1"),
        ];
        for (directory, id, source_label, version) in cases {
            let (provider, prefix, actual_version) =
                jetbrains_config_match(directory).expect(directory);
            assert_eq!(provider.id, id, "{directory}");
            assert_eq!(prefix.source_label, source_label, "{directory}");
            assert_eq!(actual_version, version, "{directory}");
        }

        assert!(jetbrains_config_match("IntelliJIdea2025.3.1").is_some());
        assert!(jetbrains_config_match("UnknownIDE2025.1").is_none());
        assert!(jetbrains_config_match("IntelliJIdea").is_none());
        assert!(jetbrains_config_match("IntelliJIdeaBeta").is_none());
        assert!(jetbrains_config_match("IntelliJIdea2025.1-beta").is_none());
        assert!(jetbrains_config_match("PyCharm").is_none());
        assert!(jetbrains_config_match("").is_none());
    }

    #[test]
    fn jetbrains_versions_compare_numerically() {
        use Ordering::{Equal, Greater, Less};

        assert_eq!(compare_jetbrains_versions("2025.1", "2024.3"), Greater);
        assert_eq!(compare_jetbrains_versions("2024.3", "2025.1"), Less);
        assert_eq!(compare_jetbrains_versions("2025.10", "2025.2"), Greater);
        assert_eq!(compare_jetbrains_versions("2025.2", "2025.10"), Less);
        assert_eq!(compare_jetbrains_versions("2025.1", "2025.1"), Equal);
        assert_eq!(compare_jetbrains_versions("2025.01", "2025.1"), Equal);
        assert_eq!(compare_jetbrains_versions("2025.1.1", "2025.1"), Greater);
        assert_eq!(compare_jetbrains_versions("2025.1", "2025.1.0"), Equal);
        assert_eq!(compare_jetbrains_versions("2024.3.9", "2024.3.10"), Less);
    }

    #[test]
    fn same_version_across_jetbrains_package_names_keeps_product_identity() {
        let (pycharm, pycharm_prefix, pycharm_version) =
            jetbrains_config_match("PyCharm2025.1").unwrap();
        let (pycharm_ce, pycharm_ce_prefix, pycharm_ce_version) =
            jetbrains_config_match("PyCharmCE2025.1").unwrap();
        assert_eq!(pycharm.id, "pycharm");
        assert_eq!(pycharm_ce.id, "pycharm");
        assert_ne!(pycharm_prefix.source_label, pycharm_ce_prefix.source_label);
        assert_eq!(pycharm_version, pycharm_ce_version);

        let (idea, idea_prefix, idea_version) =
            jetbrains_config_match("IntelliJIdea2025.3").unwrap();
        let (idea_ic, idea_ic_prefix, idea_ic_version) =
            jetbrains_config_match("IdeaIC2025.3").unwrap();
        assert_eq!(idea.id, "idea");
        assert_eq!(idea_ic.id, "idea");
        assert_ne!(idea_prefix.source_label, idea_ic_prefix.source_label);
        assert_eq!(idea_version, idea_ic_version);
    }
}
