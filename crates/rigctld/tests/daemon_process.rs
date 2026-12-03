#[path = "support/daemon.rs"]
mod daemon;
use daemon::TestChild;

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Command, Output},
    thread,
    time::Duration,
};

use tempfile::{TempDir, tempdir};

const DEADLINE: Duration = Duration::from_secs(5);

struct Daemon {
    child: TestChild,
    temp: TempDir,
}

fn connect(daemon: &Daemon) -> BufReader<UnixStream> {
    let stream = UnixStream::connect(daemon.socket()).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    stream.set_write_timeout(Some(DEADLINE)).unwrap();
    BufReader::new(stream)
}

fn request(id: u64, method: &str, params: serde_json::Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(&serde_json::json!({
        "version":1, "type":"request", "id":id, "method":method, "params":params
    }))
    .unwrap();
    bytes.push(b'\n');
    bytes
}

fn response(client: &mut BufReader<UnixStream>) -> serde_json::Value {
    let mut line = String::new();
    assert!(client.read_line(&mut line).unwrap() > 0, "missing response");
    serde_json::from_str(&line).unwrap()
}

#[test]
fn executable_serves_status_recovers_errors_and_keeps_private_input_out_of_logs() {
    let mut daemon = Daemon::start_with_environment(true, false, |command| {
        command.env("RUST_LOG", "debug");
    });
    daemon.wait_ready();
    let mut client = connect(&daemon);
    for (params, method, expected) in [
        (
            serde_json::json!({"SECRET-PARAM":42}),
            "system.status",
            "invalid_request",
        ),
        (serde_json::json!(null), "system.status", "invalid_request"),
        (serde_json::json!({}), "SECRET-METHOD", "invalid_request"),
    ] {
        client
            .get_mut()
            .write_all(&request(7, method, params))
            .unwrap();
        let reply = response(&mut client);
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["error"]["code"], expected);
    }
    client.get_mut().write_all(b"{\"version\":2,\"type\":\"request\",\"id\":7,\"method\":\"system.status\",\"params\":{}}\n").unwrap();
    let reply = response(&mut client);
    assert_eq!(reply["version"], 1);
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["error"]["code"], "protocol_mismatch");
    assert_eq!(
        reply["error"]["details"]["supported_versions"],
        serde_json::json!([1])
    );
    client
        .get_mut()
        .write_all(&request(7, "system.status", serde_json::json!({})))
        .unwrap();
    let first = response(&mut client);
    let status: rigctl_ipc::SystemStatus = serde_json::from_value(first["result"].clone()).unwrap();
    assert_eq!(status.daemon.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(status.daemon.protocol_version, 1);
    // The isolated environment has no configuration, so startup reports the
    // genuine absence as in-memory defaults with absent references.
    assert_eq!(
        status.configuration.state,
        rigctl_ipc::ConfigurationState::Defaults
    );
    assert!(status.configuration.error.is_none());
    let references = status.configuration.profile_references.unwrap();
    for reference in [&references.mouse, &references.keyboard, &references.audio] {
        assert!(reference.name.is_none());
        assert_eq!(
            reference.state,
            rigctl_ipc::ProfileReferenceState::NotConfigured
        );
    }
    for id in 0..4 {
        client
            .get_mut()
            .write_all(&request(id, "system.status", serde_json::json!({})))
            .unwrap();
    }
    let mut ids = std::collections::HashSet::new();
    for _ in 0..4 {
        let reply = response(&mut client);
        assert!(ids.insert(reply["id"].as_u64().unwrap()));
        assert!(
            reply["result"]["daemon"]["uptime_ms"].as_u64().unwrap() >= status.daemon.uptime_ms
        );
    }
    assert_eq!(ids, std::collections::HashSet::from([0, 1, 2, 3]));
    // No configuration/state roots were created by repeated real status calls.
    assert!(!daemon.temp.path().join("config").exists());
    assert!(!daemon.temp.path().join("state").exists());
    daemon.send_signal("-TERM");
    let output = daemon.wait_exit();
    assert!(output.status.success(), "{output:?}");
    assert_lifecycle_diagnostics(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("SECRET"));
    assert!(!stderr.contains(daemon.temp.path().to_str().unwrap()));
    assert!(output.stdout.is_empty());
    assert!(!daemon.socket().exists());
}

#[test]
fn malformed_and_exact_size_frames_are_isolated_from_other_clients() {
    let mut daemon = Daemon::start(true, false);
    daemon.wait_ready();
    let mut good = connect(&daemon);
    for payload in [
        b"not JSON\n".to_vec(),
        b"{\"version\":1,\"type\":\"request\",\"id\":-1,\"method\":\"system.status\",\"params\":{}}\n".to_vec(),
        b"{\"version\":1,\"type\":\"request\",\"id\":1,\"id\":1,\"method\":\"system.status\",\"params\":{}}\n".to_vec(),
        b"{\"version\":1,\"type\":\"request\",\"method\":\"system.status\",\"params\":{}}\n".to_vec(),
        vec![b'x'; 1024 * 1024 + 1],
    ] {
        let mut bad = connect(&daemon);
        // Oversize rejection may close while the sender is still writing.
        let _ = bad.get_mut().write_all(&payload);
        let mut byte = [0];
        match bad.read(&mut byte) {
            Ok(0) => {}
            Err(error) if matches!(error.kind(), std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe) => {}
            other => panic!("offending stream did not close: {other:?}"),
        }
        good.get_mut().write_all(&request(0, "system.status", serde_json::json!({}))).unwrap();
        assert_eq!(response(&mut good)["status"], "ok");
    }
    let mut boundary = request(u64::MAX, "system.status", serde_json::json!({}));
    boundary.pop();
    boundary.resize(1024 * 1024, b' ');
    boundary.push(b'\n');
    good.get_mut().write_all(&boundary).unwrap();
    assert_eq!(response(&mut good)["id"], u64::MAX);
    daemon.send_signal("-TERM");
    assert!(daemon.wait_exit().status.success());
}

#[test]
fn oversized_frame_reports_controlled_diagnostic_and_preserves_other_clients() {
    let mut daemon = Daemon::start_with_environment(true, false, |command| {
        command.env("RUST_LOG", "debug");
    });
    daemon.wait_ready();
    let mut good = connect(&daemon);
    let mut bad = connect(&daemon);
    let mut payload = b"{\"PRIVATE-ARBITRARY-KEY\":\"PRIVATE-PAYLOAD-FRAGMENT".to_vec();
    payload.resize(1024 * 1024 + 1, b'x');
    // The server may close the connection while the oversized frame is being sent.
    let _ = bad.get_mut().write_all(&payload);
    match bad.read(&mut [0]) {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe
            ) => {}
        other => panic!("offending stream did not close: {other:?}"),
    }
    good.get_mut()
        .write_all(&request(42, "system.status", serde_json::json!({})))
        .unwrap();
    let reply = response(&mut good);
    assert_eq!(reply["id"], 42);
    assert_eq!(reply["status"], "ok");

    daemon.send_signal("-TERM");
    let output = daemon.wait_exit();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(!daemon.socket().exists());
    assert_lifecycle_diagnostics(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    for private in [
        "PRIVATE-ARBITRARY-KEY",
        "PRIVATE-PAYLOAD-FRAGMENT",
        daemon.temp.path().to_str().unwrap(),
        "os error",
    ] {
        assert!(
            !stderr.contains(private),
            "unexpected {private:?}: {stderr}"
        );
    }
    assert!(
        stderr.contains("operation=\"oversized_frame\""),
        "missing controlled oversized-frame diagnostic: {stderr}"
    );
}

#[test]
fn concurrent_persistent_clients_and_signal_shutdown_allow_restart() {
    for signal in ["-INT", "-TERM"] {
        let mut daemon = Daemon::start(true, false);
        daemon.wait_ready();
        thread::scope(|scope| {
            for _ in 0..8 {
                let daemon = &daemon;
                scope.spawn(move || {
                    let mut client = connect(daemon);
                    for id in 0..8 {
                        client
                            .get_mut()
                            .write_all(&request(id, "system.status", serde_json::json!({})))
                            .unwrap();
                        assert_eq!(response(&mut client)["id"], id);
                    }
                });
            }
        });
        let _idle = connect(&daemon);
        let mut partial = connect(&daemon);
        partial
            .get_mut()
            .write_all(b"{\"SECRET-INCOMPLETE")
            .unwrap();
        daemon.send_signal(signal);
        let output = daemon.wait_exit();
        assert!(output.status.success(), "{output:?}");
        assert!(!daemon.socket().exists());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("SECRET"));
        // Same runtime path, not merely a new temporary directory.
        let mut command = Command::new(env!("CARGO_BIN_EXE_rigctld"));
        command
            .env("XDG_RUNTIME_DIR", daemon.temp.path().join("runtime"))
            .env("XDG_CONFIG_HOME", daemon.temp.path().join("config"))
            .env("XDG_STATE_HOME", daemon.temp.path().join("state"))
            .env_remove("RUST_LOG");
        daemon.child = TestChild::spawn(&mut command);
        daemon.wait_ready();
        let mut client = connect(&daemon);
        client
            .get_mut()
            .write_all(&request(1, "system.status", serde_json::json!({})))
            .unwrap();
        assert_eq!(response(&mut client)["status"], "ok");
        daemon.send_signal(signal);
        assert!(daemon.wait_exit().status.success());
        assert!(!daemon.socket().exists());
    }
}

#[test]
fn production_sixteen_connection_limit_rejects_seventeenth_and_releases_slot() {
    let mut daemon = Daemon::start(true, false);
    daemon.wait_ready();
    let mut clients = Vec::new();
    for id in 0..16 {
        let mut client = connect(&daemon);
        client
            .get_mut()
            .write_all(&request(id, "system.status", serde_json::json!({})))
            .unwrap();
        assert_eq!(response(&mut client)["id"], id);
        clients.push(client);
    }
    let mut excess = connect(&daemon);
    assert_eq!(excess.read(&mut [0]).unwrap(), 0);
    let mut released = clients.pop().unwrap();
    released
        .get_mut()
        .shutdown(std::net::Shutdown::Write)
        .unwrap();
    assert_eq!(released.read(&mut [0]).unwrap(), 0);
    let mut later = connect(&daemon);
    later
        .get_mut()
        .write_all(&request(42, "system.status", serde_json::json!({})))
        .unwrap();
    assert_eq!(response(&mut later)["id"], 42);
    daemon.send_signal("-TERM");
    let output = daemon.wait_exit();
    assert!(output.status.success(), "{output:?}");
    assert!(!daemon.socket().exists());
}

impl Daemon {
    fn start(runtime_set: bool, occupied: bool) -> Self {
        Self::start_with_environment(runtime_set, occupied, |_| {})
    }

    fn start_with_environment(
        runtime_set: bool,
        occupied: bool,
        configure: impl FnOnce(&mut Command),
    ) -> Self {
        let temp = tempdir().unwrap();
        if occupied {
            let socket = daemon::socket_path(temp.path());
            fs::create_dir_all(socket.parent().unwrap()).unwrap();
            fs::write(socket, "keep me").unwrap();
        }
        let mut command = daemon::command(temp.path());
        if !runtime_set {
            command.env_remove("XDG_RUNTIME_DIR");
        }
        configure(&mut command);
        Self {
            child: TestChild::spawn(&mut command),
            temp,
        }
    }

    fn socket(&self) -> PathBuf {
        daemon::socket_path(self.temp.path())
    }

    fn wait_ready(&mut self) {
        let socket = self.socket();
        daemon::wait_ready(&mut self.child, &socket);
    }

    fn wait_exit(&mut self) -> Output {
        self.child.wait_output("daemon exit")
    }

    fn send_signal(&self, signal: &str) {
        let mut command = Command::new("kill");
        command.arg(signal).arg(self.child.child.id().to_string());
        let output = TestChild::spawn(&mut command).wait_output("signal owned daemon child");
        assert!(
            output.status.success(),
            "failed to signal daemon: {output:?}"
        );
    }
}

fn assert_lifecycle_diagnostics(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Daemon starting"), "{output:?}");
    assert!(stderr.contains("IPC listener bound"), "{output:?}");
    assert!(stderr.contains("Daemon stopped"), "{output:?}");
    assert!(!stderr.contains("ERROR"), "{output:?}");
}

fn assert_clean_signal_shutdown(signal: &str) {
    let mut daemon = Daemon::start(true, false);
    daemon.wait_ready();
    daemon.send_signal(signal);
    let output = daemon.wait_exit();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_lifecycle_diagnostics(&output);
    assert!(!daemon.socket().exists());
    assert!(daemon.temp.path().join("runtime/rigctl").is_dir());
    assert!(!daemon.temp.path().join("config").exists());
    assert!(!daemon.temp.path().join("state").exists());
}

#[test]
fn sigint_shuts_down_cleanly() {
    assert_clean_signal_shutdown("-INT");
}

#[test]
fn sigterm_shuts_down_cleanly() {
    assert_clean_signal_shutdown("-TERM");
}

#[test]
fn missing_runtime_environment_exits_with_failure() {
    let mut daemon = Daemon::start(false, false);
    let output = daemon.wait_exit();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("XDG_RUNTIME_DIR"));
    assert!(stderr.contains("internal_error"));
    assert!(!stderr.contains("os error"));
}

#[test]
fn occupied_socket_path_exits_with_failure_without_deleting_file() {
    let mut daemon = Daemon::start(true, true);
    let output = daemon.wait_exit();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("starting IPC server"));
    assert!(stderr.contains("conflict"));
    assert!(!stderr.contains("os error"));
    assert_eq!(fs::read_to_string(daemon.socket()).unwrap(), "keep me");
}

#[test]
fn socket_startup_does_not_require_config_or_state_bases() {
    let mut daemon = Daemon::start_with_environment(true, false, |command| {
        command
            .env_remove("HOME")
            .env("XDG_CONFIG_HOME", "relative/config")
            .env("XDG_STATE_HOME", "");
    });
    daemon.wait_ready();
    // With no usable configuration base the daemon stays queryable and
    // reports explicit degradation instead of a fabricated state.
    let mut client = connect(&daemon);
    client
        .get_mut()
        .write_all(&request(7, "system.status", serde_json::json!({})))
        .unwrap();
    let status = response(&mut client);
    assert_eq!(status["result"]["configuration"]["state"], "degraded");
    assert_eq!(
        status["result"]["configuration"]["error"]["code"],
        "internal_error"
    );
    assert!(status["result"]["configuration"]["profile_references"].is_null());
    assert!(!daemon.temp.path().join("config").exists());
    assert!(!daemon.temp.path().join("state").exists());
    daemon.send_signal("-TERM");
    let output = daemon.wait_exit();
    assert!(output.status.success(), "{output:?}");
    assert_lifecycle_diagnostics(&output);
    assert!(output.stdout.is_empty());
    assert!(!daemon.socket().exists());
}

#[test]
fn filtering_never_suppresses_the_returned_startup_error() {
    let mut daemon = Daemon::start_with_environment(false, false, |command| {
        command.env("RUST_LOG", "off");
    });
    let output = daemon.wait_exit();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("rigctld: starting IPC server (check XDG_RUNTIME_DIR and runtime path) failed (internal_error)"));
    assert!(!stderr.contains("Daemon starting"));
}

#[test]
fn invalid_filter_warns_without_exposing_its_value_or_changing_lifecycle() {
    let mut daemon = Daemon::start_with_environment(true, false, |command| {
        command.env("RUST_LOG", "SECRET=invalid-level");
    });
    daemon.wait_ready();
    daemon.send_signal("-TERM");
    let output = daemon.wait_exit();
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid RUST_LOG; using INFO"));
    assert!(stderr.contains("Daemon stopped"));
    assert!(!stderr.contains("SECRET"));
    assert!(!daemon.socket().exists());
}

#[test]
fn rust_log_selects_implementation_diagnostics_without_stdout_output() {
    for (filter, verbose) in [
        ("info", false),
        ("debug", true),
        ("info,rigctld::app=trace", true),
    ] {
        let mut daemon = Daemon::start_with_environment(true, false, |command| {
            command.env("RUST_LOG", filter);
        });
        daemon.wait_ready();
        daemon.send_signal("-TERM");
        let output = daemon.wait_exit();
        assert!(output.status.success());
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.contains("startup stages remain placeholders"),
            verbose,
            "{stderr}"
        );
        assert_eq!(
            stderr.contains("Shutdown signal received"),
            verbose,
            "{stderr}"
        );
        assert!(stderr.contains("Daemon stopped"));
        assert!(!daemon.socket().exists());
    }
}
