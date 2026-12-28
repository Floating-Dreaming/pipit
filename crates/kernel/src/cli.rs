use std::path::PathBuf;

pub const HELP: &str = "\
Pipit M0-01 launcher prototype

USAGE:
    pipit [OPTIONS]
    pipit logs export [--out <PATH>]
    pipit plugin <SUBCOMMAND> [ARG]
    pipit update <SUBCOMMAND>

LOGS SUBCOMMANDS:
    logs export [--out <PATH>]
                            Write the local crash and event logs to a single
                            text file (default: ./pipit-logs-<stamp>.txt)

UPDATE SUBCOMMANDS:
    update check            Check GitHub Releases for a newer version
                            (exit codes: 0 up to date, 2 update available, 1 error)
    update install          Download the update bundle, verify, stage and apply it

PLUGIN SUBCOMMANDS:
    plugin validate <PATH>  Validate a .pipitpkg plugin package file
    plugin install <PATH>   Validate and install a .pipitpkg plugin package
    plugin pack <DIR> [--out <PATH>]  Pack a plugin directory into .pipitpkg
    plugin init <DIR> [--wasm]        Scaffold a new plugin directory
    plugin list             List installed plugins (bundled and user)
    plugin smoke <ID> <SCOPE> [--query <TEXT>] [--limit <N>]
                            Run a read-only query against an installed plugin
    plugin enable <ID>      Enable an installed plugin
    plugin disable <ID>     Disable an installed plugin
    plugin uninstall <ID>   Uninstall an installed plugin

OPTIONS:
    --items <N>             Synthetic results for the benchmark/demo list (default: 0)
    --ime-log <PATH>        Write privacy-safe IME commit metadata as CSV
    --auto-close-ms <N>     Hide and exit after N milliseconds
    --hidden                Start minimized to the tray; show with the global hotkey
    --query <TEXT>          Start with TEXT committed in the search field
    --actions               Open the action panel for the first result
    --action-index <N>      Select an action before the verification screenshot
    --benchmark-dir <DIR>   Run the deterministic UI benchmark and write CSV files
    --real-catalog-benchmark
                            Benchmark the real catalog (~20000 apps/files) via the UI hot path
    --catalog-items <N>     App/file entry target for the real catalog benchmark (default: 20000)
    --hidden-idle-ms <N>    Hidden idle observation window after the benchmark query sweep (default: 0)
    --samples <N>           Query updates in the benchmark (default: 100)
    --idle-ms <N>           Visible idle observation window in benchmark (default: 1000)
    -h, --help              Show this help
    -V, --version           Show the version
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    pub items: usize,
    pub ime_log: Option<PathBuf>,
    pub auto_close_ms: Option<u64>,
    pub hidden: bool,
    pub initial_query: Option<String>,
    pub open_actions: bool,
    pub initial_action: Option<usize>,
    pub benchmark_dir: Option<PathBuf>,
    pub real_catalog_benchmark: bool,
    pub catalog_items: Option<usize>,
    pub samples: u32,
    pub idle_ms: u64,
    pub hidden_idle_ms: u64,
}

impl Default for Cli {
    fn default() -> Self {
        Self {
            items: 0,
            ime_log: None,
            auto_close_ms: None,
            hidden: false,
            initial_query: None,
            open_actions: false,
            initial_action: None,
            benchmark_dir: None,
            real_catalog_benchmark: false,
            catalog_items: None,
            samples: 100,
            idle_ms: 1_000,
            hidden_idle_ms: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginSubcommand {
    Validate(PathBuf),
    Install(PathBuf),
    Pack {
        dir: PathBuf,
        out: Option<PathBuf>,
    },
    Init {
        dir: PathBuf,
        wasm: bool,
    },
    List,
    Smoke {
        id: String,
        scope: String,
        query: String,
        limit: u16,
    },
    Enable(String),
    Disable(String),
    Uninstall(String),
}

/// `pipit update <SUBCOMMAND>`. `pipit update check` exits with 0 when up to
/// date, 2 when a newer release is available, and 1 on any error; `pipit
/// update install` exits with 0 on success (including already up to date) and
/// 1 on error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSubcommand {
    Check,
    Install,
}

/// `pipit logs <SUBCOMMAND>`. `pipit logs export` exits with 0 on success and
/// 1 on an argument or I/O error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogsSubcommand {
    Export { out: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome {
    Run(Cli),
    Plugin(PluginSubcommand),
    Update(UpdateSubcommand),
    Logs(LogsSubcommand),
    Help,
    Version,
}

pub fn parse<I>(arguments: I) -> Result<ParseOutcome, String>
where
    I: IntoIterator,
    I::Item: Into<String>,
{
    let mut cli = Cli::default();
    let mut arguments = arguments.into_iter().map(Into::into).peekable();

    if arguments.peek().map(String::as_str) == Some("plugin") {
        let _ = arguments.next();
        return parse_plugin_subcommand(&mut arguments).map(ParseOutcome::Plugin);
    }
    if arguments.peek().map(String::as_str) == Some("update") {
        let _ = arguments.next();
        return parse_update_subcommand(&mut arguments).map(ParseOutcome::Update);
    }
    if arguments.peek().map(String::as_str) == Some("logs") {
        let _ = arguments.next();
        return parse_logs_subcommand(&mut arguments).map(ParseOutcome::Logs);
    }

    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "-h" | "--help" => return Ok(ParseOutcome::Help),
            "-V" | "--version" => return Ok(ParseOutcome::Version),
            "--items" => {
                cli.items = take_value(&mut arguments, "--items")?
                    .parse()
                    .map_err(|_| "`--items` requires a non-negative integer".to_owned())?;
            }
            "--ime-log" => {
                cli.ime_log = Some(PathBuf::from(take_value(&mut arguments, "--ime-log")?));
            }
            "--auto-close-ms" => {
                cli.auto_close_ms = Some(
                    take_value(&mut arguments, "--auto-close-ms")?
                        .parse()
                        .map_err(|_| "`--auto-close-ms` requires a positive integer".to_owned())?,
                );
            }
            "--hidden" => cli.hidden = true,
            "--query" => {
                cli.initial_query = Some(take_value(&mut arguments, "--query")?);
            }
            "--actions" => cli.open_actions = true,
            "--action-index" => {
                cli.initial_action = Some(
                    take_value(&mut arguments, "--action-index")?
                        .parse()
                        .map_err(|_| {
                            "`--action-index` requires a non-negative integer".to_owned()
                        })?,
                );
            }
            "--benchmark-dir" => {
                cli.benchmark_dir = Some(PathBuf::from(take_value(
                    &mut arguments,
                    "--benchmark-dir",
                )?));
            }
            "--real-catalog-benchmark" => cli.real_catalog_benchmark = true,
            "--catalog-items" => {
                cli.catalog_items = Some(
                    take_value(&mut arguments, "--catalog-items")?
                        .parse()
                        .map_err(|_| "`--catalog-items` requires a positive integer".to_owned())?,
                );
            }
            "--hidden-idle-ms" => {
                cli.hidden_idle_ms = take_value(&mut arguments, "--hidden-idle-ms")?
                    .parse()
                    .map_err(|_| "`--hidden-idle-ms` requires a non-negative integer".to_owned())?;
            }
            "--samples" => {
                cli.samples = take_value(&mut arguments, "--samples")?
                    .parse()
                    .map_err(|_| "`--samples` requires a positive integer".to_owned())?;
            }
            "--idle-ms" => {
                cli.idle_ms = take_value(&mut arguments, "--idle-ms")?
                    .parse()
                    .map_err(|_| "`--idle-ms` requires a non-negative integer".to_owned())?;
            }
            _ if argument.starts_with('-') => {
                return Err(format!("unknown option: `{argument}`"));
            }
            _ => return Err(format!("unexpected positional argument: `{argument}`")),
        }
    }

    validate(&cli)?;
    Ok(ParseOutcome::Run(cli))
}

fn parse_plugin_subcommand<I>(
    arguments: &mut std::iter::Peekable<I>,
) -> Result<PluginSubcommand, String>
where
    I: Iterator<Item = String>,
{
    let sub = arguments.next().ok_or_else(|| {
        "missing plugin subcommand (expected validate/install/list/enable/disable/uninstall)"
            .to_owned()
    })?;
    let cmd = match sub.as_str() {
        "validate" => {
            let path = arguments
                .next()
                .ok_or_else(|| "`pipit plugin validate` requires a .pipitpkg path".to_owned())?;
            PluginSubcommand::Validate(PathBuf::from(path))
        }
        "install" => {
            let path = arguments
                .next()
                .ok_or_else(|| "`pipit plugin install` requires a .pipitpkg path".to_owned())?;
            PluginSubcommand::Install(PathBuf::from(path))
        }
        "pack" => {
            let dir = arguments
                .next()
                .ok_or_else(|| "`pipit plugin pack` requires a directory path".to_owned())?;
            let mut out = None;
            while let Some(opt) = arguments.next() {
                if opt == "--out" {
                    out = Some(PathBuf::from(take_value(arguments, "--out")?));
                } else {
                    return Err(format!("unexpected argument for `plugin pack`: `{opt}`"));
                }
            }
            return Ok(PluginSubcommand::Pack {
                dir: PathBuf::from(dir),
                out,
            });
        }
        "init" => {
            let dir = arguments
                .next()
                .ok_or_else(|| "`pipit plugin init` requires a directory path".to_owned())?;
            let mut wasm = false;
            for opt in arguments.by_ref() {
                if opt == "--wasm" {
                    wasm = true;
                } else {
                    return Err(format!("unexpected argument for `plugin init`: `{opt}`"));
                }
            }
            return Ok(PluginSubcommand::Init {
                dir: PathBuf::from(dir),
                wasm,
            });
        }
        "list" => PluginSubcommand::List,
        "smoke" => {
            let id = arguments
                .next()
                .ok_or_else(|| "`pipit plugin smoke` requires a plugin ID".to_owned())?;
            let scope = arguments
                .next()
                .ok_or_else(|| "`pipit plugin smoke` requires a scope ID".to_owned())?;
            let mut query = String::new();
            let mut limit = 10u16;
            while let Some(option) = arguments.next() {
                match option.as_str() {
                    "--query" => query = take_value(arguments, "--query")?,
                    "--limit" => {
                        limit = take_value(arguments, "--limit")?
                            .parse()
                            .map_err(|_| "`--limit` requires 1..=50".to_owned())?;
                    }
                    _ => {
                        return Err(format!(
                            "unexpected argument for `plugin smoke`: `{option}`"
                        ));
                    }
                }
            }
            if !(1..=50).contains(&limit) {
                return Err("`--limit` requires 1..=50".to_owned());
            }
            PluginSubcommand::Smoke {
                id,
                scope,
                query,
                limit,
            }
        }
        "enable" => {
            let id = arguments
                .next()
                .ok_or_else(|| "`pipit plugin enable` requires a plugin ID".to_owned())?;
            PluginSubcommand::Enable(id)
        }
        "disable" => {
            let id = arguments
                .next()
                .ok_or_else(|| "`pipit plugin disable` requires a plugin ID".to_owned())?;
            PluginSubcommand::Disable(id)
        }
        "uninstall" => {
            let id = arguments
                .next()
                .ok_or_else(|| "`pipit plugin uninstall` requires a plugin ID".to_owned())?;
            PluginSubcommand::Uninstall(id)
        }
        other => return Err(format!("unknown plugin subcommand: `{other}`")),
    };
    if let Some(extra) = arguments.next() {
        return Err(format!("unexpected extra argument: `{extra}`"));
    }
    Ok(cmd)
}

fn parse_update_subcommand<I>(
    arguments: &mut std::iter::Peekable<I>,
) -> Result<UpdateSubcommand, String>
where
    I: Iterator<Item = String>,
{
    let sub = arguments
        .next()
        .ok_or_else(|| "missing update subcommand (expected check/install)".to_owned())?;
    let cmd = match sub.as_str() {
        "check" => UpdateSubcommand::Check,
        "install" => UpdateSubcommand::Install,
        other => return Err(format!("unknown update subcommand: `{other}`")),
    };
    if let Some(extra) = arguments.next() {
        return Err(format!(
            "unexpected extra argument for `update {sub}`: `{extra}`"
        ));
    }
    Ok(cmd)
}

fn parse_logs_subcommand<I>(
    arguments: &mut std::iter::Peekable<I>,
) -> Result<LogsSubcommand, String>
where
    I: Iterator<Item = String>,
{
    let sub = arguments
        .next()
        .ok_or_else(|| "missing logs subcommand (expected export)".to_owned())?;
    match sub.as_str() {
        "export" => {
            let mut out = None;
            while let Some(argument) = arguments.next() {
                match argument.as_str() {
                    "--out" => {
                        if out.is_some() {
                            return Err("`--out` may only be given once".to_owned());
                        }
                        out = Some(take_value(arguments, "--out")?);
                    }
                    other => return Err(format!("unknown logs export option: `{other}`")),
                }
            }
            Ok(LogsSubcommand::Export { out })
        }
        other => Err(format!(
            "unknown logs subcommand: `{other}` (expected export)"
        )),
    }
}

fn take_value<I>(arguments: &mut std::iter::Peekable<I>, option: &str) -> Result<String, String>
where
    I: Iterator<Item = String>,
{
    arguments
        .next()
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| format!("`{option}` requires a value"))
}

fn validate(cli: &Cli) -> Result<(), String> {
    if cli.items > 100_000 {
        return Err("`--items` must be no greater than 100000".to_owned());
    }
    if !(1..=10_000).contains(&cli.samples) {
        return Err("`--samples` must be between 1 and 10000".to_owned());
    }
    if cli.idle_ms > 3_600_000 {
        return Err("`--idle-ms` must be no greater than 3600000".to_owned());
    }
    if let Some(target) = cli.catalog_items
        && !(1..=20_000).contains(&target)
    {
        return Err("`--catalog-items` must be between 1 and 20000".to_owned());
    }
    if cli.catalog_items.is_some() && !cli.real_catalog_benchmark {
        return Err("`--catalog-items` requires `--real-catalog-benchmark`".to_owned());
    }
    if cli.hidden_idle_ms > 3_600_000 {
        return Err("`--hidden-idle-ms` must be no greater than 3600000".to_owned());
    }
    if cli.real_catalog_benchmark && cli.benchmark_dir.is_none() {
        return Err("`--real-catalog-benchmark` requires `--benchmark-dir`".to_owned());
    }
    if cli.real_catalog_benchmark && cli.items > 0 {
        return Err("`--real-catalog-benchmark` cannot be combined with `--items`".to_owned());
    }
    if cli.auto_close_ms == Some(0) {
        return Err("`--auto-close-ms` must be positive".to_owned());
    }
    if cli
        .initial_query
        .as_ref()
        .is_some_and(|query| query.chars().count() > 512)
    {
        return Err("`--query` must be no longer than 512 characters".to_owned());
    }
    if cli.initial_action.is_some() && !cli.open_actions {
        return Err("`--action-index` requires `--actions`".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Cli, ParseOutcome, parse};

    #[test]
    fn defaults_are_product_mode_and_benchmarks_can_request_data() {
        assert_eq!(
            parse(Vec::<String>::new()),
            Ok(ParseOutcome::Run(Cli::default()))
        );
        assert_eq!(Cli::default().items, 0);
        assert_eq!(Cli::default().samples, 100);
    }

    #[test]
    fn parses_benchmark_options() {
        let result = parse([
            "--items",
            "0",
            "--benchmark-dir",
            "out",
            "--samples",
            "25",
            "--idle-ms",
            "0",
        ]);

        let ParseOutcome::Run(cli) = result.expect("arguments should parse") else {
            panic!("expected a runnable command");
        };
        assert_eq!(cli.items, 0);
        assert_eq!(
            cli.benchmark_dir.as_deref(),
            Some(std::path::Path::new("out"))
        );
        assert_eq!(cli.samples, 25);
        assert_eq!(cli.idle_ms, 0);
    }

    #[test]
    fn parses_real_catalog_benchmark() {
        let ParseOutcome::Run(cli) = parse(["--real-catalog-benchmark", "--benchmark-dir", "out"])
            .expect("real catalog benchmark flag should parse")
        else {
            panic!("expected a runnable command");
        };
        assert!(cli.real_catalog_benchmark);
        assert!(parse(["--real-catalog-benchmark"]).is_err());
        assert!(
            parse([
                "--real-catalog-benchmark",
                "--benchmark-dir",
                "out",
                "--items",
                "5"
            ])
            .is_err()
        );
    }

    #[test]
    fn parses_catalog_items_and_hidden_idle() {
        let ParseOutcome::Run(cli) = parse([
            "--real-catalog-benchmark",
            "--benchmark-dir",
            "out",
            "--catalog-items",
            "6000",
            "--hidden-idle-ms",
            "10000",
        ])
        .expect("catalog items should parse") else {
            panic!("expected a runnable command");
        };
        assert_eq!(cli.catalog_items, Some(6_000));
        assert_eq!(cli.hidden_idle_ms, 10_000);
        assert_eq!(Cli::default().catalog_items, None);
        assert_eq!(Cli::default().hidden_idle_ms, 0);
        assert!(
            parse([
                "--real-catalog-benchmark",
                "--benchmark-dir",
                "out",
                "--catalog-items",
                "0"
            ])
            .is_err()
        );
        assert!(
            parse([
                "--real-catalog-benchmark",
                "--benchmark-dir",
                "out",
                "--catalog-items",
                "20001"
            ])
            .is_err()
        );
        assert!(parse(["--catalog-items", "6000"]).is_err());
        assert!(parse(["--hidden-idle-ms", "3600001"]).is_err());
    }

    #[test]
    fn parses_hidden_background_start() {
        let ParseOutcome::Run(cli) = parse(["--hidden"]).expect("hidden startup flag should parse")
        else {
            panic!("expected a runnable command");
        };
        assert!(cli.hidden);
    }

    #[test]
    fn rejects_unbounded_or_missing_values() {
        assert!(parse(["--items", "100001"]).is_err());
        assert!(parse(["--samples", "0"]).is_err());
        assert!(parse(["--items"]).is_err());
        assert!(parse(["--benchmark-dir", "--items", "2"]).is_err());
        assert!(parse(["unexpected"]).is_err());
    }

    #[test]
    fn parses_logs_export_with_optional_out() {
        use super::LogsSubcommand;
        assert_eq!(
            parse(["logs", "export"]),
            Ok(ParseOutcome::Logs(LogsSubcommand::Export { out: None }))
        );
        assert_eq!(
            parse(["logs", "export", "--out", "bundle.txt"]),
            Ok(ParseOutcome::Logs(LogsSubcommand::Export {
                out: Some("bundle.txt".to_owned())
            }))
        );
        assert!(parse(["logs"]).is_err());
        assert!(parse(["logs", "import"]).is_err());
        assert!(parse(["logs", "export", "--out"]).is_err());
        assert!(parse(["logs", "export", "--out", "a", "--out", "b"]).is_err());
        assert!(parse(["logs", "export", "--force"]).is_err());
    }

    #[test]
    fn parses_update_subcommands() {
        use super::UpdateSubcommand;
        assert_eq!(
            parse(["update", "check"]),
            Ok(ParseOutcome::Update(UpdateSubcommand::Check))
        );
        assert_eq!(
            parse(["update", "install"]),
            Ok(ParseOutcome::Update(UpdateSubcommand::Install))
        );
        assert!(parse(["update"]).is_err());
        assert!(parse(["update", "check", "extra"]).is_err());
        assert!(parse(["update", "install", "--force"]).is_err());
        assert!(parse(["update", "open-dir"]).is_err());
    }

    #[test]
    fn help_documents_update_commands_and_exit_codes() {
        let help = super::HELP;
        assert!(help.contains("pipit update <SUBCOMMAND>"));
        assert!(help.contains("update check"));
        assert!(help.contains("update install"));
        assert!(help.contains("exit codes: 0 up to date, 2 update available, 1 error"));
    }

    #[test]
    fn parses_plugin_subcommands() {
        use super::PluginSubcommand;
        assert_eq!(
            parse(["plugin", "list"]),
            Ok(ParseOutcome::Plugin(PluginSubcommand::List))
        );
        assert_eq!(
            parse(["plugin", "install", "demo.pipitpkg"]),
            Ok(ParseOutcome::Plugin(PluginSubcommand::Install(
                std::path::PathBuf::from("demo.pipitpkg")
            )))
        );
        assert_eq!(
            parse(["plugin", "validate", "demo.pipitpkg"]),
            Ok(ParseOutcome::Plugin(PluginSubcommand::Validate(
                std::path::PathBuf::from("demo.pipitpkg")
            )))
        );
        assert_eq!(
            parse(["plugin", "enable", "com.example.demo"]),
            Ok(ParseOutcome::Plugin(PluginSubcommand::Enable(
                "com.example.demo".to_owned()
            )))
        );
        assert_eq!(
            parse(["plugin", "disable", "com.example.demo"]),
            Ok(ParseOutcome::Plugin(PluginSubcommand::Disable(
                "com.example.demo".to_owned()
            )))
        );
        assert_eq!(
            parse(["plugin", "uninstall", "com.example.demo"]),
            Ok(ParseOutcome::Plugin(PluginSubcommand::Uninstall(
                "com.example.demo".to_owned()
            )))
        );
        assert!(parse(["plugin"]).is_err());
        assert!(parse(["plugin", "install"]).is_err());
        assert!(parse(["plugin", "list", "extra"]).is_err());
        assert!(parse(["plugin", "open-dir"]).is_err());
    }
}
