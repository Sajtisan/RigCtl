use rigctl::output::{CliError, Output};
use rigctl_ipc::{RigCtlError, error_codes};
use serde_json::json;
use std::{io, process::ExitCode};

fn main() -> ExitCode {
    // Only the output flag is introduced here; command dispatch is separate work.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let json_output = args.iter().any(|arg| arg == "--json");
    let result = if args.is_empty() || (args.len() == 1 && json_output) {
        Ok(json!({"name": "rigctl"}))
    } else {
        Err(CliError::Usage(RigCtlError::new(
            error_codes::INVALID_REQUEST,
            "Usage: rigctl [--json]; commands are not implemented yet",
        )))
    };
    let code = Output::new(io::stdout().lock(), io::stderr().lock(), json_output)
        .finish(result, "rigctl")
        .unwrap_or(1);
    ExitCode::from(code)
}
