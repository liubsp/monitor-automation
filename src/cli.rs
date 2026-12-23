use crate::{
    app::{
        AppError, DdcOperation, MonitorService, MonitorSummary, ProbeInputs, ProbeResult, Problem,
    },
    config::{Config, ConfigError, ConfigStore},
    identity::MonitorId,
    input::{Input, InputName},
    monitor::{DetectedMonitor, NoHandle},
    profile::ProfileRegistry,
};
use clap::{Parser, Subcommand};
use std::{ffi::OsString, fmt::Display, io::Write, str::FromStr};
use unicode_width::UnicodeWidthStr;

/// Reads and switches monitor inputs over DDC/CI.
#[derive(Debug, Parser)]
#[command(name = "monitor-automation", color = clap::ColorChoice::Never)]
pub struct Cli {
    /// Print the stable tab-separated format meant for scripts
    #[arg(long, global = true)]
    pub porcelain: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// List the monitors with their inputs, the current one marked
    List,
    /// Print a monitor's current input
    Get {
        /// The monitor's alias or stable ID
        monitor: String,
    },
    /// Switch a monitor to an input
    Set {
        /// The monitor's alias or stable ID
        monitor: String,
        /// One of the inputs that `list` shows for the monitor
        input: InputName,
    },
    /// Print what a monitor reports, to write a profile from
    Probe {
        /// The monitor's alias or stable ID
        monitor: String,
    },
    /// List, set and remove the monitors' aliases
    Alias {
        #[command(subcommand)]
        command: AliasCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum AliasCommand {
    /// List the aliases with the stable IDs they stand for
    List,
    /// Give a monitor an alias, in place of any it has
    Set {
        /// The monitor's stable ID
        monitor_id: String,
        alias: String,
    },
    /// Remove an alias
    Remove { alias: String },
}

pub fn run<I, S, F, E, Out, ErrOut>(
    args: I,
    config_store: &ConfigStore,
    mut enumerate: F,
    stdout: &mut Out,
    stderr: &mut ErrOut,
) -> i32
where
    I: IntoIterator<Item = S>,
    S: Into<OsString> + Clone,
    F: FnMut() -> Result<Vec<DetectedMonitor>, E>,
    E: Display,
    Out: Write,
    ErrOut: Write,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        // Help arrives as an error too, but isn't one.
        Err(help) if !help.use_stderr() => {
            return match write!(stdout, "{help}") {
                Ok(()) => 0,
                Err(error) => output_error(stderr, &error),
            };
        }
        Err(error) => {
            let _ = write!(stderr, "{error}");
            return 2;
        }
    };
    let mut config = match config_store.load() {
        Ok(config) => config,
        Err(error) => return config_error(stderr, error),
    };

    match cli.command {
        Command::Alias { command } => run_alias(
            command,
            cli.porcelain,
            &mut config,
            config_store,
            stdout,
            stderr,
        ),
        command => {
            let monitors = match enumerate() {
                Ok(monitors) => monitors,
                Err(error) => {
                    let _ = writeln!(stderr, "failed to enumerate monitors: {error}");
                    return 1;
                }
            };
            let (profiles, profiles_error) = ProfileRegistry::load(&config_store.profiles_path());
            if let Some(error) = profiles_error {
                let _ = writeln!(stderr, "warning: {error}; using the built-in profiles");
            }
            let mut service = MonitorService::new(monitors, config, profiles);
            run_monitor(command, cli.porcelain, &mut service, stdout, stderr)
        }
    }
}

fn run_alias<Out: Write, ErrOut: Write>(
    command: AliasCommand,
    porcelain: bool,
    config: &mut Config,
    store: &ConfigStore,
    stdout: &mut Out,
    stderr: &mut ErrOut,
) -> i32 {
    match command {
        AliasCommand::List => {
            let mut aliases = config
                .monitors
                .iter()
                .filter_map(|(monitor_id, monitor)| {
                    monitor.alias.as_deref().map(|alias| (alias, monitor_id))
                })
                .collect::<Vec<_>>();
            aliases.sort_unstable_by_key(|(alias, _)| *alias);
            let written = if porcelain {
                aliases
                    .iter()
                    .try_for_each(|(alias, monitor_id)| writeln!(stdout, "{alias}\t{monitor_id}"))
            } else if aliases.is_empty() {
                writeln!(stdout, "No aliases.")
            } else {
                let rows = aliases
                    .iter()
                    .map(|(alias, monitor_id)| vec![(*alias).to_owned(), monitor_id.to_string()]);
                write_table(stdout, ["ALIAS", "MONITOR ID"], rows)
            };
            match written {
                Ok(()) => 0,
                Err(error) => output_error(stderr, &error),
            }
        }
        AliasCommand::Set { monitor_id, alias } => {
            let monitor_id = match MonitorId::from_str(&monitor_id) {
                Ok(monitor_id) => monitor_id,
                Err(error) => {
                    let _ = writeln!(stderr, "{error}");
                    return 2;
                }
            };
            if let Err(error) = config.set_alias(monitor_id, &alias, &[]) {
                let _ = writeln!(stderr, "{error}");
                return 2;
            }
            save_config(store, config, stderr)
        }
        AliasCommand::Remove { alias } => {
            if config.remove_alias(&alias).is_none() {
                let _ = writeln!(stderr, "unknown alias '{alias}'");
                return 2;
            }
            save_config(store, config, stderr)
        }
    }
}

fn run_monitor<Out: Write, ErrOut: Write>(
    command: Command,
    porcelain: bool,
    service: &mut MonitorService,
    stdout: &mut Out,
    stderr: &mut ErrOut,
) -> i32 {
    let text = match command {
        Command::List => {
            let written = if porcelain {
                print_porcelain_list(service, stdout, stderr)
            } else {
                print_list(service, stdout)
            };
            return match written {
                Ok(()) => 0,
                Err(error) => output_error(stderr, &error),
            };
        }
        Command::Get { monitor } => service.get_input(&monitor).map(|reading| {
            let id = &reading.monitor_id;
            let input = reading.input.name();
            if porcelain {
                format!("{id}\tinput={input}\traw=0x{:04x}", reading.raw_value)
            } else {
                format!("{}: {input}", display_name(service, id))
            }
        }),
        Command::Set { monitor, input } => service
            .set_input(&monitor, &input)
            .and_then(|()| service.resolve(&monitor))
            .map(|id| {
                if porcelain {
                    format!("{monitor}\tinput={input}")
                } else {
                    format!("{}: switched to {input}", display_name(service, &id))
                }
            }),
        Command::Probe { monitor } => match service.probe(&monitor) {
            Ok(probe) => return print_probe(&probe, porcelain, stdout, stderr),
            Err(error) => Err(error),
        },
        Command::Alias { .. } => unreachable!("alias commands are handled before enumeration"),
    };

    match text {
        Ok(text) => match writeln!(stdout, "{text}") {
            Ok(()) => 0,
            Err(error) => output_error(stderr, &error),
        },
        Err(error) => {
            let _ = writeln!(stderr, "{error}");
            app_error_code(&error)
        }
    }
}

/// One line per monitor for scripts, with why a monitor's inputs couldn't be
/// read on stderr as well.
fn print_porcelain_list<Out: Write, ErrOut: Write>(
    service: &mut MonitorService,
    stdout: &mut Out,
    stderr: &mut ErrOut,
) -> std::io::Result<()> {
    for monitor in service.list() {
        let label = monitor.alias.as_deref().unwrap_or(monitor.id.as_str());
        let inputs = match &monitor.input_error {
            Some(error) => {
                let problem = Problem::ddc(DdcOperation::ReadCapabilities, error);
                let _ = writeln!(stderr, "{label}: {problem}");
                format!("error:{}", problem.message)
            }
            None => input_names(&monitor.inputs, ","),
        };
        let ddc = match &monitor.no_ddc {
            None => "available".to_owned(),
            Some(NoHandle::NotInUse) => "not-in-use".to_owned(),
            Some(NoHandle::Mirrored) => "duplicated".to_owned(),
            Some(NoHandle::Ambiguous) => "ambiguous".to_owned(),
            Some(NoHandle::Unavailable(error)) => one_line(&format!("error:{error}")),
        };
        writeln!(
            stdout,
            "{label}\tmodel={}\tinputs={inputs}\tddc={ddc}\tconnection={}",
            one_line(monitor.model()),
            connection_name(
                monitor.target_name.as_deref(),
                monitor.source_name.as_deref(),
            )
        )?;
    }
    Ok(())
}

/// Prints everything a profile entry needs, so a user can write one after
/// switching to an unnamed input. A read that failed is marked in its field,
/// with the error on stderr, and the identity is printed all the same.
fn print_probe<Out: Write, ErrOut: Write>(
    probe: &ProbeResult,
    porcelain: bool,
    stdout: &mut Out,
    stderr: &mut ErrOut,
) -> i32 {
    let identity = &probe.identity;
    let separator = if porcelain { "," } else { ", " };
    let mut problems = Vec::new();
    let mut failed = |problem: &Problem| {
        problems.push(problem.clone());
        if porcelain {
            format!("error:{}", problem.message)
        } else {
            problem.message.clone()
        }
    };
    let mut fields = vec![
        ("monitor", probe.monitor_id.to_string()),
        ("manufacturer", one_line(&identity.manufacturer_id)),
        ("product", format!("0x{:04X}", identity.product_code)),
        (
            "model",
            identity
                .model_name
                .as_deref()
                .map_or("-".to_owned(), one_line),
        ),
        (
            "connection",
            connection_name(
                probe.connection.target_name.as_deref(),
                probe.connection.source_name.as_deref(),
            )
            .to_owned(),
        ),
    ];
    let inputs = probe
        .capabilities
        .as_ref()
        .ok()
        .map(|capabilities| match &capabilities.inputs {
            ProbeInputs::Listed(inputs) => (
                inputs
                    .iter()
                    .map(|input| format!("0x{:02X}", input.value()))
                    .collect::<Vec<_>>()
                    .join(separator),
                input_names(inputs, separator),
            ),
            ProbeInputs::NotReported => ("-".to_owned(), "-".to_owned()),
            ProbeInputs::Unreadable => ("unreadable".to_owned(), "unreadable".to_owned()),
        });
    if let Some((reported, _)) = &inputs {
        fields.push(("reported", reported.clone()));
    }
    match (&probe.input_source, probe.current_value()) {
        (Ok(source), Some(current)) => fields.extend([
            ("current", format!("0x{current:02X}")),
            ("input-source", format!("0x{:04x}", source.current)),
            ("maximum", format!("0x{:04x}", source.maximum)),
        ]),
        (Err(problem), _) => fields.push(("current", failed(problem))),
        (Ok(_), None) => unreachable!("a read input source has a current value"),
    }
    if let Some((_, names)) = &inputs {
        fields.push(("inputs", names.clone()));
    }
    fields.push((
        "capabilities",
        match &probe.capabilities {
            Ok(capabilities) => one_line(&capabilities.text),
            Err(problem) => failed(problem),
        },
    ));
    let written = if porcelain {
        // The stable ID comes first, without a key.
        let line = fields
            .iter()
            .enumerate()
            .map(|(index, (key, value))| {
                if index == 0 {
                    value.clone()
                } else {
                    format!("{key}={value}")
                }
            })
            .collect::<Vec<_>>()
            .join("\t");
        writeln!(stdout, "{line}")
    } else {
        let width = fields.iter().map(|(key, _)| key.len()).max().unwrap_or(0) + 1;
        fields
            .iter()
            .try_for_each(|(key, value)| writeln!(stdout, "{:<width$} {value}", format!("{key}:")))
    };
    if let Err(error) = written {
        return output_error(stderr, &error);
    }
    // A monitor without DDC/CI fails both reads for the same reason.
    problems.dedup();
    for problem in &problems {
        let _ = writeln!(stderr, "monitor {}: {problem}", probe.monitor_id);
    }
    i32::from(!problems.is_empty())
}

/// The connection type, or else the display source's name.
fn connection_name<'a>(target_name: Option<&'a str>, source_name: Option<&'a str>) -> &'a str {
    target_name.or(source_name).unwrap_or("-")
}

/// The inputs' config names joined by `separator`, or `-` when there are none.
fn input_names(inputs: &[Input], separator: &str) -> String {
    if inputs.is_empty() {
        return "-".to_owned();
    }
    inputs
        .iter()
        .map(|input| input.name().to_string())
        .collect::<Vec<_>>()
        .join(separator)
}

fn one_line(text: &str) -> String {
    text.replace(['\r', '\n', '\t'], " ")
}

/// The alias, or else the stable ID.
fn display_name<'a>(service: &'a MonitorService, monitor_id: &'a MonitorId) -> &'a str {
    service.alias_for(monitor_id).unwrap_or(monitor_id.as_str())
}

/// The monitors as a table: what `set` accepts for each, with the current
/// input marked, or why it can't switch.
fn print_list<Out: Write>(service: &mut MonitorService, stdout: &mut Out) -> std::io::Result<()> {
    let monitors = service.list();
    if monitors.is_empty() {
        return writeln!(stdout, "No monitors found.");
    }
    let rows = monitors
        .iter()
        .map(|monitor| {
            vec![
                monitor
                    .alias
                    .clone()
                    .unwrap_or_else(|| monitor.id.to_string()),
                one_line(monitor.model()),
                connection_name(
                    monitor.target_name.as_deref(),
                    monitor.source_name.as_deref(),
                )
                .to_owned(),
                inputs_cell(service, monitor),
            ]
        })
        .collect::<Vec<_>>();
    write_table(stdout, ["MONITOR", "MODEL", "CONNECTION", "INPUTS"], rows)
}

fn inputs_cell(service: &mut MonitorService, monitor: &MonitorSummary) -> String {
    let reason = match (&monitor.no_ddc, &monitor.input_error) {
        (Some(NoHandle::NotInUse), _) => Some("not in use by Windows".to_owned()),
        (Some(NoHandle::Mirrored), _) => Some("duplicated by Windows".to_owned()),
        (Some(NoHandle::Ambiguous), _) => {
            Some("Windows can't tell which connection is its own".to_owned())
        }
        (Some(NoHandle::Unavailable(_)), _) => Some("doesn't respond to DDC/CI".to_owned()),
        (None, Some(error)) if error.is_no_response() => {
            Some("doesn't respond to DDC/CI".to_owned())
        }
        (None, Some(error)) => Some(Problem::ddc(DdcOperation::ReadCapabilities, error).message),
        (None, None) if monitor.inputs.is_empty() => Some("no input list".to_owned()),
        (None, None) => None,
    };
    if let Some(reason) = reason {
        return reason;
    }
    // A failed read only leaves the marker out; get and probe say why.
    let current = service
        .get_input(monitor.id.as_str())
        .ok()
        .map(|reading| reading.input);
    monitor
        .inputs
        .iter()
        .map(|input| {
            if current.as_ref() == Some(input) {
                format!("{} (current)", input.name())
            } else {
                input.name().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Writes `header` and `rows` in columns two spaces apart, padded by the
/// width the text takes in a terminal, so wide characters line up.
fn write_table<Out: Write, const COLUMNS: usize>(
    stdout: &mut Out,
    header: [&str; COLUMNS],
    rows: impl IntoIterator<Item = Vec<String>>,
) -> std::io::Result<()> {
    let rows = std::iter::once(header.map(ToOwned::to_owned).to_vec())
        .chain(rows)
        .collect::<Vec<_>>();
    let mut widths = [0; COLUMNS];
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.width());
        }
    }
    for row in &rows {
        let mut line = String::new();
        for (index, cell) in row.iter().enumerate() {
            line.push_str(cell);
            if index + 1 < row.len() {
                line.push_str(&" ".repeat(widths[index] - cell.width() + 2));
            }
        }
        writeln!(stdout, "{line}")?;
    }
    Ok(())
}

fn save_config<ErrOut: Write>(store: &ConfigStore, config: &Config, stderr: &mut ErrOut) -> i32 {
    match store.save(config) {
        Ok(()) => 0,
        Err(error) => config_error(stderr, error),
    }
}

fn config_error<ErrOut: Write>(stderr: &mut ErrOut, error: ConfigError) -> i32 {
    let _ = writeln!(stderr, "{error}");
    1
}

fn output_error<ErrOut: Write>(stderr: &mut ErrOut, error: &std::io::Error) -> i32 {
    let _ = writeln!(stderr, "failed to write command output: {error}");
    1
}

fn app_error_code(error: &AppError) -> i32 {
    match error {
        AppError::UnknownMonitor(_)
        | AppError::AmbiguousMonitor(_)
        | AppError::DisconnectedAlias { .. }
        | AppError::NoInputSwitching { .. }
        | AppError::UnknownInput { .. } => 2,
        AppError::NoDdc { .. } | AppError::Ddc { .. } => 1,
    }
}
