#[path = "../../../test-support/process.rs"]
mod process;

use rigctl::{
    client::IpcClientError,
    output::{CliError, Output},
};
use rigctl_ipc::{RigCtlError, error_codes::*};
use serde_json::json;
use std::{io, process::Command};

#[test]
fn transport_errors_are_sanitized_and_classified() {
    let cases = [
        (
            IpcClientError::DaemonUnavailable(io::Error::other("SECRET backend")),
            DAEMON_UNAVAILABLE,
        ),
        (IpcClientError::UnexpectedEof, DAEMON_UNAVAILABLE),
        (
            IpcClientError::Io(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "SECRET D-Bus",
            )),
            PERMISSION_DENIED,
        ),
        (
            IpcClientError::Io(io::Error::new(io::ErrorKind::TimedOut, "SECRET HID")),
            TIMEOUT,
        ),
        (
            IpcClientError::Io(io::Error::new(io::ErrorKind::BrokenPipe, "SECRET PipeWire")),
            DAEMON_UNAVAILABLE,
        ),
        (
            IpcClientError::Io(io::Error::other("SECRET Bluetooth")),
            TRANSPORT_ERROR,
        ),
        (IpcClientError::MessageTooLarge, INVALID_REQUEST),
        (
            IpcClientError::UnexpectedMessageType("SECRET Rust".into()),
            INVALID_REQUEST,
        ),
        (
            IpcClientError::Json(serde_json::from_str::<serde_json::Value>("SECRET").unwrap_err()),
            INVALID_REQUEST,
        ),
    ];
    for (source, code) in cases {
        let error = RigCtlError::from(&source);
        assert_eq!(error.code, code);
        assert!(error.details.is_none());
        assert!(!serde_json::to_string(&error).unwrap().contains("SECRET"));
    }
}

#[test]
fn human_and_json_errors_go_only_to_stderr() {
    let error = RigCtlError::with_details(
        UNSUPPORTED_VALUE,
        "Unsupported polling rate",
        json!({"supported":[125,500,1000]})
            .as_object()
            .unwrap()
            .clone(),
    );
    for json_output in [false, true] {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = Output::new(&mut stdout, &mut stderr, json_output)
            .finish(Err(error.clone().into()), "unused")
            .unwrap();
        assert_eq!(code, 1);
        assert!(stdout.is_empty());
        if json_output {
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&stderr).unwrap(),
                json!({"error":error})
            );
        } else {
            assert_eq!(stderr, b"Error: Unsupported polling rate\n");
        }
    }
}

#[test]
fn successful_output_goes_only_to_stdout() {
    for json_output in [false, true] {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        assert_eq!(
            Output::new(&mut stdout, &mut stderr, json_output)
                .finish(Ok(json!({"dpi":800})), "800 DPI")
                .unwrap(),
            0
        );
        assert!(stderr.is_empty());
        assert_eq!(
            stdout,
            if json_output {
                b"{\"dpi\":800}\n".as_slice()
            } else {
                b"800 DPI\n".as_slice()
            }
        );
    }
}

#[test]
fn exit_codes_distinguish_usage_from_operation_failures() {
    for code in [
        DEVICE_NOT_FOUND,
        BACKEND_UNAVAILABLE,
        UNSUPPORTED_OPERATION,
        UNSUPPORTED_VALUE,
        INVALID_VALUE,
        INVALID_PROFILE,
        PERMISSION_DENIED,
        TRANSPORT_ERROR,
        TIMEOUT,
        VERIFICATION_FAILED,
        CONFLICT,
        PROTOCOL_MISMATCH,
        INVALID_REQUEST,
        INTERNAL_ERROR,
        "future_code",
    ] {
        assert_eq!(
            CliError::Operation(RigCtlError::new(code, "Failure")).exit_code(),
            1
        );
    }
    assert_eq!(
        CliError::Operation(RigCtlError::new(DAEMON_UNAVAILABLE, "Unavailable")).exit_code(),
        3
    );
    assert_eq!(
        CliError::Usage(RigCtlError::new(INVALID_REQUEST, "Usage")).exit_code(),
        2
    );
}

#[test]
fn unavailable_transport_renders_with_exit_three() {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let error = IpcClientError::DaemonUnavailable(io::Error::other("SECRET"));
    assert_eq!(
        Output::new(&mut stdout, &mut stderr, true)
            .finish(Err(error.into()), "unused")
            .unwrap(),
        3
    );
    assert!(stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&stderr).unwrap(),
        json!({"error":{"code":DAEMON_UNAVAILABLE,"message":"RigCtl daemon is unavailable"}})
    );
}

#[test]
fn output_write_and_flush_failures_are_reported() {
    struct Broken;
    impl io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    assert!(
        Output::new(Broken, Vec::new(), true)
            .finish(Ok(json!({})), "ok")
            .is_err()
    );
    assert!(
        Output::new(Vec::new(), Broken, true)
            .finish(Err(RigCtlError::new(TIMEOUT, "Timed out").into()), "unused")
            .is_err()
    );
    struct FlushFailure;
    impl io::Write for FlushFailure {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    assert!(
        Output::new(FlushFailure, Vec::new(), false)
            .finish(Ok(json!({})), "ok")
            .is_err()
    );
}

#[test]
fn executable_success_and_usage_keep_streams_separate() {
    for args in [
        vec![],
        vec!["--json"],
        vec!["unknown"],
        vec!["unknown", "--json"],
        vec!["--json", "unknown"],
        vec!["--json", "--json"],
    ] {
        let directory = tempfile::tempdir().expect("create isolated CLI environment");
        let mut command = Command::new(env!("CARGO_BIN_EXE_rigctl"));
        command
            .args(&args)
            .env("HOME", directory.path().join("home"))
            .env("XDG_CONFIG_HOME", directory.path().join("config"))
            .env("XDG_STATE_HOME", directory.path().join("state"))
            .env("XDG_RUNTIME_DIR", directory.path().join("runtime"));
        let output =
            process::TestChild::spawn(&mut command).wait_output("CLI success/usage streams");
        let success = args.is_empty() || args == ["--json"];
        assert_eq!(output.status.code(), Some(if success { 0 } else { 2 }));
        if success {
            assert!(output.stderr.is_empty());
            if args.is_empty() {
                assert_eq!(output.stdout, b"rigctl\n");
            } else {
                assert_eq!(
                    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
                    json!({"name":"rigctl"})
                );
            }
        } else {
            assert!(output.stdout.is_empty());
            if args.contains(&"--json") {
                let value: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
                assert_eq!(value["error"]["code"], INVALID_REQUEST);
            } else {
                assert!(
                    String::from_utf8(output.stderr)
                        .unwrap()
                        .starts_with("Error: Usage:")
                );
            }
        }
    }
}
