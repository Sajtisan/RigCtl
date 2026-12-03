#![cfg(target_os = "linux")]

#[path = "../../../test-support/process.rs"]
mod process;

use process::TestChild;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempdir};

const DEADLINE: Duration = Duration::from_secs(5);

fn environment(command: &mut Command, temp: &TempDir) {
    command
        .env("HOME", temp.path().join("home"))
        .env("XDG_CONFIG_HOME", temp.path().join("config"))
        .env("XDG_STATE_HOME", temp.path().join("state"))
        .env("XDG_RUNTIME_DIR", temp.path().join("runtime"))
        .env_remove("RUST_LOG");
}

fn start_daemon(temp: &TempDir) -> TestChild {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rigctld"));
    environment(&mut command, temp);
    TestChild::spawn(&mut command)
}

fn cli_path() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_rigctld")).with_file_name("rigctl");
    assert!(
        path.is_file(),
        "missing CLI executable at {}. For this focused test, first run \
         `cargo build -p rigctl --bin rigctl --locked` using the same profile \
         and target directory, then `cargo test -p rigctld --test cli_process --locked`.",
        path.display()
    );
    path
}

fn query(temp: &TempDir, args: &[&str], timeout: Duration) -> Output {
    let mut command = Command::new(cli_path());
    environment(&mut command, temp);
    command.args(args);
    TestChild::spawn(&mut command).wait_output_for("CLI status query", timeout)
}

fn wait_ready(temp: &TempDir, daemon: &mut TestChild) {
    let deadline = Instant::now() + DEADLINE;
    loop {
        assert!(
            daemon.child.try_wait().unwrap().is_none(),
            "daemon exited before status readiness: {:?}",
            daemon.wait_output("daemon startup")
        );
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "daemon status readiness timed out");
        let output = query(temp, &["status", "--json"], remaining);
        if output.status.success() {
            assert_status(&output, temp, false);
            return;
        }
        // This retry is only for test readiness, not CLI production behavior.
    }
}

fn assert_safe(output: &Output, temp: &TempDir) {
    let private = temp.path().to_str().unwrap();
    for bytes in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(bytes).contains(private));
    }
}

fn assert_status(output: &Output, temp: &TempDir, verbose: bool) {
    assert!(output.status.success(), "{output:?}");
    assert_safe(output, temp);
    if !verbose {
        assert!(output.stderr.is_empty(), "{output:?}");
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("requesting daemon status"), "{stderr}");
        assert!(stderr.contains("received daemon status"), "{stderr}");
    }
    let mut value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let typed: rigctl_ipc::SystemStatus = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(typed.daemon.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(typed.daemon.protocol_version, 1);
    assert!(value["daemon"]["uptime_ms"].as_u64().is_some());
    value["daemon"]["uptime_ms"] = json!(0);
    assert_eq!(
        value,
        json!({
            "daemon": {"version": env!("CARGO_PKG_VERSION"), "protocol_version": 1, "uptime_ms": 0},
            "configuration": {
                "state": "defaults", "error": null,
                "profile_references": {
                    "mouse": {"name": null, "state": "not_configured"},
                    "keyboard": {"name": null, "state": "not_configured"},
                    "audio": {"name": null, "state": "not_configured"}
                }
            },
            "subsystems": {
                "mouse": {"state": "not_implemented"},
                "keyboard": {"state": "disabled_pending_research"},
                "audio_eq": {"state": "not_implemented"},
                "crusher_anc2": {"state": "disabled_pending_research"}
            }
        })
    );
}

fn stop(daemon: &mut TestChild, temp: &TempDir, socket: &Path) {
    // SAFETY: the PID belongs to the live guarded child and SIGTERM has no pointer arguments.
    assert_eq!(
        unsafe { libc::kill(daemon.child.id() as libc::pid_t, libc::SIGTERM) },
        0
    );
    let output = daemon.wait_output("orderly daemon shutdown");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_safe(&output, temp);
    assert!(!socket.exists(), "daemon did not remove its socket");
}

#[test]
fn actual_cli_queries_daemon_and_survives_same_path_restart() {
    let temp = tempdir().unwrap();
    let socket = temp.path().join("runtime/rigctl/rigctld.sock");
    let mut daemon = start_daemon(&temp);
    wait_ready(&temp, &mut daemon);

    for args in [
        &["--json", "status"][..],
        &["status", "--json"],
        &["--verbose", "--json", "status"],
        &["status", "--verbose", "--json"],
    ] {
        let output = query(&temp, args, DEADLINE);
        assert_status(&output, &temp, args.contains(&"--verbose"));
    }
    let human = query(&temp, &["status"], DEADLINE);
    assert!(human.status.success(), "{human:?}");
    assert!(human.stderr.is_empty());
    assert_safe(&human, &temp);
    let text = std::str::from_utf8(&human.stdout).unwrap();
    for expected in [
        "Daemon:",
        "Protocol: 1",
        "Uptime:",
        "Configuration: defaults",
        "Mouse: not_implemented",
        "Keyboard: disabled_pending_research",
        "Audio EQ: not_implemented",
        "Crusher ANC 2: disabled_pending_research",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in {text:?}");
    }
    for name in ["config", "state"] {
        assert!(!temp.path().join(name).exists());
    }

    stop(&mut daemon, &temp, &socket);
    daemon = start_daemon(&temp);
    wait_ready(&temp, &mut daemon);
    assert_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);
    for name in ["config", "state"] {
        assert!(!temp.path().join(name).exists());
    }
    stop(&mut daemon, &temp, &socket);
}
