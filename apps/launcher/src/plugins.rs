#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinPluginId {
    Apps,
    Files,
    Calculator,
    Units,
    Transforms,
    WebSearch,
    Clipboard,
    Windows,
    Processes,
    System,
    SystemSettingsWindows,
    SystemSettingsMacos,
}

impl BuiltinPluginId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apps => "builtin.apps",
            Self::Files => "builtin.files",
            Self::Calculator => "builtin.calculator",
            Self::Units => "builtin.units",
            Self::Transforms => "builtin.transforms",
            Self::WebSearch => "builtin.web",
            Self::Clipboard => "builtin.clipboard",
            Self::Windows => "builtin.windows",
            Self::Processes => "builtin.processes",
            Self::System => "builtin.system",
            Self::SystemSettingsWindows => "builtin.system_settings.windows",
            Self::SystemSettingsMacos => "builtin.system_settings.macos",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id.trim() {
            "builtin.apps" => Some(Self::Apps),
            "builtin.files" => Some(Self::Files),
            "builtin.calculator" => Some(Self::Calculator),
            "builtin.units" => Some(Self::Units),
            "builtin.transforms" => Some(Self::Transforms),
            "builtin.web" => Some(Self::WebSearch),
            "builtin.clipboard" => Some(Self::Clipboard),
            "builtin.windows" => Some(Self::Windows),
            "builtin.processes" => Some(Self::Processes),
            "builtin.system" => Some(Self::System),
            "builtin.system_settings.windows" => Some(Self::SystemSettingsWindows),
            "builtin.system_settings.macos" => Some(Self::SystemSettingsMacos),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginDescriptor {
    pub id: BuiltinPluginId,
    pub name: &'static str,
    pub description: &'static str,
    pub runtime_label: &'static str,
    pub keywords_label: &'static str,
    pub default_enabled: bool,
    pub icon_kind: &'static str,
    pub icon_text: &'static str,
    pub accent: u8,
}

const BUILTIN_PLUGINS: [PluginDescriptor; 10] = [
    PluginDescriptor {
        id: BuiltinPluginId::Apps,
        name: "应用搜索",
        description: "搜索并启动已安装应用与常用内置工具",
        runtime_label: "内置原生",
        keywords_label: "应用名 · 拼音首字母",
        default_enabled: true,
        icon_kind: "app",
        icon_text: "应",
        accent: 0,
    },
    PluginDescriptor {
        id: BuiltinPluginId::Files,
        name: "文件搜索",
        description: "搜索常用目录与自定义项目目录中的文件",
        runtime_label: "内置原生",
        keywords_label: "文件名 · 扩展名",
        default_enabled: true,
        icon_kind: "file",
        icon_text: "文",
        accent: 1,
    },
    PluginDescriptor {
        id: BuiltinPluginId::Calculator,
        name: "即时计算器",
        description: "本地四则运算、括号、百分比、幂和函数求值",
        runtime_label: "内置热路径",
        keywords_label: "= · 1+2*3 · sqrt(9)",
        default_enabled: true,
        icon_kind: "calc",
        icon_text: "=",
        accent: 2,
    },
    PluginDescriptor {
        id: BuiltinPluginId::Units,
        name: "单位换算",
        description: "长度、质量、温度、数据、速度、时间、体积与离线汇率换算",
        runtime_label: "内置热路径",
        keywords_label: "10 km to mi · 20C 转 华氏",
        default_enabled: true,
        icon_kind: "currency",
        icon_text: "汇",
        accent: 3,
    },
    PluginDescriptor {
        id: BuiltinPluginId::Transforms,
        name: "开发转换工具",
        description: "Base64、URL 编解码、JSON、文本 Diff、时间戳、UUID、颜色与二维码",
        runtime_label: "内置热路径",
        keywords_label: "b64 · url · uuid · ts",
        default_enabled: true,
        icon_kind: "code",
        icon_text: "开",
        accent: 4,
    },
    PluginDescriptor {
        id: BuiltinPluginId::WebSearch,
        name: "网页搜索与快捷链接",
        description: "前缀搜索 Google/Bing/GitHub/Wiki 与个人快捷链接",
        runtime_label: "声明式",
        keywords_label: "g · b · gh · yt · w · link",
        default_enabled: true,
        icon_kind: "web",
        icon_text: "网",
        accent: 0,
    },
    PluginDescriptor {
        id: BuiltinPluginId::Clipboard,
        name: "剪贴板历史",
        description: "默认关闭；事件驱动记录文本并忽略敏感格式，可配置二级页面入口",
        runtime_label: "原生监听",
        keywords_label: "clip · 剪贴板",
        default_enabled: false,
        icon_kind: "clipboard",
        icon_text: "剪",
        accent: 4,
    },
    PluginDescriptor {
        id: BuiltinPluginId::Windows,
        name: "窗口切换与布局",
        description: "切换已打开窗口、最大化、分屏与居中",
        runtime_label: "内置原生",
        keywords_label: "win · maximize · left",
        default_enabled: true,
        icon_kind: "window",
        icon_text: "窗",
        accent: 5,
    },
    PluginDescriptor {
        id: BuiltinPluginId::Processes,
        name: "进程管理",
        description: "搜索运行中进程，经确认后安全结束",
        runtime_label: "内置原生",
        keywords_label: "kill · process",
        default_enabled: true,
        icon_kind: "process",
        icon_text: "进",
        accent: 1,
    },
    PluginDescriptor {
        id: BuiltinPluginId::System,
        name: "系统与电源动作",
        description: "锁屏、回收站、睡眠、重启、关机与注销",
        runtime_label: "内置原生",
        keywords_label: "锁屏 · 回收站 · 电源",
        default_enabled: true,
        icon_kind: "system",
        icon_text: "系",
        accent: 2,
    },
];

/// Built-in plugins for the current build: the shared registry plus the one
/// system settings plugin injected for the target operating system.
pub fn builtin_plugins() -> Vec<PluginDescriptor> {
    let mut plugins = BUILTIN_PLUGINS.to_vec();
    if let Some(spec) = pipit_system_settings::active()
        && let Some(id) = BuiltinPluginId::parse(spec.id)
    {
        plugins.push(PluginDescriptor {
            id,
            name: spec.name,
            description: spec.description,
            runtime_label: spec.runtime_label,
            keywords_label: spec.keywords_label,
            default_enabled: spec.default_enabled,
            icon_kind: "settings",
            icon_text: "设",
            accent: 1,
        });
    }
    plugins
}

#[cfg(test)]
mod tests {
    use super::{BuiltinPluginId, builtin_plugins};

    #[test]
    fn plugin_ids_round_trip_and_clipboard_defaults_off() {
        let plugins = builtin_plugins();
        assert_eq!(
            plugins.len(),
            10 + usize::from(pipit_system_settings::active().is_some())
        );
        for descriptor in &plugins {
            assert_eq!(
                BuiltinPluginId::parse(descriptor.id.as_str()),
                Some(descriptor.id)
            );
            if descriptor.id == BuiltinPluginId::Clipboard {
                assert!(!descriptor.default_enabled);
            } else {
                assert!(descriptor.default_enabled);
            }
        }
        let has_windows = plugins
            .iter()
            .any(|descriptor| descriptor.id == BuiltinPluginId::SystemSettingsWindows);
        let has_macos = plugins
            .iter()
            .any(|descriptor| descriptor.id == BuiltinPluginId::SystemSettingsMacos);
        assert_eq!(has_windows, cfg!(target_os = "windows"));
        assert_eq!(has_macos, cfg!(target_os = "macos"));
    }
}
