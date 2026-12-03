//! Executable-only parsing and orchestration. Configuration and hardware stay
//! in the daemon; the client library owns transport validation and deadlines.
use std::{
    ffi::OsString,
    io::{self, Write},
};

use clap::{Arg, ArgAction, Command, error::ErrorKind};
use rigctl::{
    client::IpcClient,
    output::{CliError, Output},
};
use rigctl_ipc::{
    ConfigurationState, JsonObject, PROTOCOL_VERSION, Request, Response, RigCtlError,
    SubsystemState, SystemStatus, error_codes,
};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Human,
    Json,
}

#[derive(Clone, Copy)]
enum Verbosity {
    Normal,
    Verbose,
}

enum Operation {
    Status,
    Version,
}

struct Invocation {
    operation: Operation,
    format: Format,
    verbosity: Verbosity,
}

enum Parsed {
    Command(Invocation),
    Text(String),
}

struct Report {
    value: Value,
    human: String,
}

pub(super) fn run(
    args: impl IntoIterator<Item = OsString>,
    mut stdout: impl Write,
    mut stderr: impl Write,
) -> u8 {
    let args: Vec<_> = args.into_iter().collect();
    let invocation = match parse(&args) {
        Ok(Parsed::Command(invocation)) => invocation,
        Ok(Parsed::Text(text)) => {
            return stdout
                .write_all(text.as_bytes())
                .and_then(|()| stdout.flush())
                .map(|()| 0)
                .unwrap_or(1);
        }
        Err(error) => {
            return Output::new(stdout, stderr, requested_format(&args) == Format::Json)
                .finish(Err(error), "")
                .unwrap_or(1);
        }
    };
    let result = match invocation.operation {
        Operation::Version => {
            if diagnostic(&mut stderr, invocation.verbosity, "reporting local version").is_err() {
                return 1;
            }
            Ok(Report {
                value: json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "protocol_version": PROTOCOL_VERSION,
                }),
                human: format!("rigctl {}", env!("CARGO_PKG_VERSION")),
            })
        }
        Operation::Status => {
            if diagnostic(
                &mut stderr,
                invocation.verbosity,
                "requesting daemon status",
            )
            .is_err()
            {
                return 1;
            }
            let result = status(invocation.format);
            let message = if result.is_ok() {
                "received daemon status"
            } else {
                "daemon status request failed"
            };
            if diagnostic(&mut stderr, invocation.verbosity, message).is_err() {
                return 1;
            }
            result
        }
    };
    let (result, human) = match result {
        Ok(report) => (Ok(report.value), report.human),
        Err(error) => (Err(error), String::new()),
    };
    Output::new(stdout, stderr, invocation.format == Format::Json)
        .finish(result, &human)
        .unwrap_or(1)
}

fn command() -> Command {
    Command::new("rigctl")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Query the RigCtl user daemon")
        .disable_help_subcommand(true)
        .subcommand_required(true)
        .arg(
            Arg::new("json")
                .long("json")
                .help("Print successful data and errors as JSON")
                .global(true)
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new("verbose")
                .long("verbose")
                .help("Print safe client diagnostics to stderr")
                .global(true)
                .action(ArgAction::SetTrue),
        )
        .subcommand(
            Command::new("status").about("Query daemon, configuration, and subsystem status"),
        )
        .subcommand(Command::new("version").about("Show the local client and protocol version"))
}

fn parse(args: &[OsString]) -> Result<Parsed, CliError> {
    // Reject invalid OS arguments even when a later help flag would otherwise
    // short-circuit parsing. Never stringify arbitrary input into diagnostics.
    if args.iter().any(|arg| arg.to_str().is_none()) {
        return Err(usage());
    }
    let matches = match command()
        .try_get_matches_from(std::iter::once(OsString::from("rigctl")).chain(args.iter().cloned()))
    {
        Ok(matches) => matches,
        Err(error) => {
            return match error.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                    Ok(Parsed::Text(error.to_string()))
                }
                _ => Err(usage()),
            };
        }
    };
    let operation = match matches.subcommand_name() {
        Some("status") => Operation::Status,
        Some("version") => Operation::Version,
        Some(_) | None => return Err(usage()),
    };
    Ok(Parsed::Command(Invocation {
        operation,
        format: if matches.get_flag("json") {
            Format::Json
        } else {
            Format::Human
        },
        verbosity: if matches.get_flag("verbose") {
            Verbosity::Verbose
        } else {
            Verbosity::Normal
        },
    }))
}

fn requested_format(args: &[OsString]) -> Format {
    if args
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json")
    {
        Format::Json
    } else {
        Format::Human
    }
}

fn usage() -> CliError {
    CliError::Usage(RigCtlError::new(
        error_codes::INVALID_REQUEST,
        "Usage: rigctl [--json] [--verbose] <status|version>; use --help for details",
    ))
}

fn diagnostic(
    stderr: &mut impl Write,
    verbosity: Verbosity,
    message: &'static str,
) -> io::Result<()> {
    match verbosity {
        Verbosity::Normal => Ok(()),
        Verbosity::Verbose => {
            writeln!(stderr, "rigctl: {message}")?;
            stderr.flush()
        }
    }
}

fn status(format: Format) -> Result<Report, CliError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| {
            CliError::Operation(RigCtlError::new(
                error_codes::INTERNAL_ERROR,
                "Unable to initialize CLI runtime",
            ))
        })?;
    let response = runtime
        .block_on(IpcClient::transact_default(&Request::new(
            1,
            "system.status",
            JsonObject::new(),
        )))
        .map_err(CliError::from)?;
    match response {
        Response::Success(response) => status_report(response.result, format),
        Response::Error(response) => Err(response.error.into()),
    }
}

fn status_report(result: JsonObject, format: Format) -> Result<Report, CliError> {
    if format == Format::Json {
        return Ok(Report {
            value: Value::Object(result),
            human: String::new(),
        });
    }
    // The transport validates the status contract. The typed view is used only
    // for presentation; JSON returns the original object, including additive keys.
    let status: SystemStatus =
        serde_json::from_value(Value::Object(result.clone())).map_err(|_| {
            CliError::Operation(RigCtlError::new(
                error_codes::INVALID_REQUEST,
                "Invalid daemon status data",
            ))
        })?;
    let configuration = match status.configuration.state {
        ConfigurationState::NotLoaded => "not_loaded",
        ConfigurationState::Defaults => "defaults",
        ConfigurationState::Loaded => "loaded",
        ConfigurationState::Degraded => "degraded",
        ConfigurationState::Unknown(_) => "unknown",
    };
    let mut human = format!(
        "Daemon: {}\nProtocol: {}\nUptime: {} ms\nConfiguration: {}",
        human_text(&status.daemon.version),
        status.daemon.protocol_version,
        status.daemon.uptime_ms,
        configuration,
    );
    if let Some(error) = status.configuration.error {
        human.push_str(&format!(
            "\n  Error: {} ({})",
            human_text(&error.message),
            human_text(&error.code)
        ));
    }
    for (name, state) in [
        ("Mouse", status.subsystems.mouse.state),
        ("Keyboard", status.subsystems.keyboard.state),
        ("Audio EQ", status.subsystems.audio_eq.state),
        ("Crusher ANC 2", status.subsystems.crusher_anc2.state),
    ] {
        let state = match state {
            SubsystemState::NotImplemented => "not_implemented",
            SubsystemState::DisabledPendingResearch => "disabled_pending_research",
            SubsystemState::Unknown(_) => "unknown",
        };
        human.push_str(&format!("\n{name}: {state}"));
    }
    Ok(Report {
        value: Value::Object(result),
        human,
    })
}

fn human_text(value: &str) -> String {
    let mut text = String::new();
    for character in value.chars() {
        if character.is_control() {
            text.extend(character.escape_default());
        } else {
            text.push(character);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_args(args: &[&str]) -> (u8, Vec<u8>, Vec<u8>) {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run(args.iter().map(OsString::from), &mut stdout, &mut stderr);
        (code, stdout, stderr)
    }

    #[test]
    fn parser_definition_is_consistent() {
        command().debug_assert();
    }

    #[test]
    fn local_version_flags_and_usage_are_separate() {
        for args in [
            vec!["version", "--json"],
            vec!["--json", "version"],
            vec!["--verbose", "version", "--json"],
        ] {
            let (code, stdout, _) = run_args(&args);
            assert_eq!(code, 0);
            assert_eq!(
                serde_json::from_slice::<Value>(&stdout).unwrap(),
                json!({"version":env!("CARGO_PKG_VERSION"),"protocol_version":PROTOCOL_VERSION}),
            );
        }
        for args in [vec![], vec!["--json"], vec!["--json", "not-a-command"]] {
            let (code, stdout, stderr) = run_args(&args);
            assert_eq!(code, 2);
            assert!(stdout.is_empty());
            assert!(!stderr.is_empty());
        }
    }

    #[test]
    fn help_and_version_are_text_even_in_json_mode() {
        for args in [
            vec!["--json", "--help"],
            vec!["version", "--help", "--json"],
            vec!["--json", "--version"],
        ] {
            let (code, stdout, stderr) = run_args(&args);
            assert_eq!(code, 0);
            assert!(stderr.is_empty());
            assert!(serde_json::from_slice::<Value>(&stdout).is_err());
        }
    }

    #[test]
    fn output_failures_include_help_and_verbose_diagnostics() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        assert_eq!(run(["--help"].map(OsString::from), Broken, Vec::new()), 1);
        assert_eq!(
            run(
                ["--verbose", "version"].map(OsString::from),
                Vec::new(),
                Broken,
            ),
            1
        );
    }

    #[test]
    fn human_peer_text_cannot_inject_terminal_controls() {
        assert_eq!(human_text("version\n\u{1b}[31m"), r"version\n\u{1b}[31m");
        assert_eq!(human_text("Música"), "Música");
    }
}
