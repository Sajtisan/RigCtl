//! CLI presentation and process policy, separate from IPC data contracts.
use std::io::{self, Write};

use rigctl_ipc::{RigCtlError, error_codes};
use serde_json::{Value, json};

#[derive(Debug)]
pub enum CliError {
    Usage(RigCtlError),
    Operation(RigCtlError),
}

impl CliError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Operation(error) if error.code == error_codes::DAEMON_UNAVAILABLE => 3,
            Self::Operation(_) => 1,
        }
    }

    pub fn error(&self) -> &RigCtlError {
        match self {
            Self::Usage(error) | Self::Operation(error) => error,
        }
    }
}

impl From<RigCtlError> for CliError {
    fn from(error: RigCtlError) -> Self {
        Self::Operation(error)
    }
}

impl From<crate::client::IpcClientError> for CliError {
    fn from(error: crate::client::IpcClientError) -> Self {
        Self::Operation(RigCtlError::from(&error))
    }
}

pub struct Output<O, E> {
    stdout: O,
    stderr: E,
    json: bool,
}

impl<O: Write, E: Write> Output<O, E> {
    pub fn new(stdout: O, stderr: E, json: bool) -> Self {
        Self {
            stdout,
            stderr,
            json,
        }
    }

    /// Pass through the daemon's public error unchanged in JSON mode.
    /// An output failure is an operation failure, never successful completion.
    pub fn finish(&mut self, result: Result<Value, CliError>, human: &str) -> io::Result<u8> {
        match result {
            Ok(value) => {
                if self.json {
                    writeln!(self.stdout, "{value}")?;
                } else {
                    writeln!(self.stdout, "{human}")?;
                }
                self.stdout.flush()?;
                Ok(0)
            }
            Err(error) => {
                if self.json {
                    writeln!(self.stderr, "{}", json!({ "error": error.error() }))?;
                } else {
                    writeln!(self.stderr, "Error: {}", error.error().message)?;
                }
                self.stderr.flush()?;
                Ok(error.exit_code())
            }
        }
    }
}
