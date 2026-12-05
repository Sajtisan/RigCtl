#![cfg(target_os = "linux")]

#[path = "../../../test-support/process.rs"]
mod process;

use process::TestChild;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::MetadataExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant, SystemTime},
};
use tempfile::{TempDir, tempdir};

const DEADLINE: Duration = Duration::from_secs(5);
/// Absolute budget for CLI-proven daemon readiness, including every retry.
const READINESS_DEADLINE: Duration = Duration::from_secs(5);
/// Covers the production ten-second incomplete-frame deadline with margin.
const FRAME_CLOSE_DEADLINE: Duration = Duration::from_secs(15);
/// Covers the production five-second blocked-write deadline with margin.
const WRITE_CLOSE_DEADLINE: Duration = Duration::from_secs(8);
/// Equal to the independent IPC frame and startup document limits.
const MESSAGE_LIMIT: usize = 1024 * 1024;
/// Large enough to exceed the Unix socket send buffer while staying below the
/// document and serialized-response limits once envelope overhead is added.
const LARGE_PROFILE_BYTES: usize = 900 * 1024;

const CONFIG_REF_MOUSE: &str = "schema_version = 1\n[mouse]\ndefault_profile = 'gaming'\n";
const MOUSE: &str = "schema_version = 1\ndpi = 800\npolling_rate = 1000\n";

fn environment(command: &mut Command, temp: &TempDir) {
    let root = temp.path();
    command
        .current_dir(root)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env_remove("RUST_LOG");
}

fn start_daemon(temp: &TempDir) -> TestChild {
    start_daemon_with(temp, |_| {})
}

fn start_daemon_with(temp: &TempDir, configure: impl FnOnce(&mut Command)) -> TestChild {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rigctld"));
    environment(&mut command, temp);
    configure(&mut command);
    TestChild::spawn(&mut command)
}

fn cli_path() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_rigctld")).with_file_name("rigctl");
    assert!(
        path.is_file(),
        "missing CLI executable at {}. The Foundation executable suite requires the \
         rigctl sibling built with the same profile and target directory. Run \
         `cargo build -p rigctl --bin rigctl --locked`, then \
         `cargo test -p rigctld --test cli_process --locked`; carry the same \
         `CARGO_TARGET_DIR`/`--target-dir`, `--profile`/`--release`, and native \
         target settings to both commands. Alternatively run \
         `cargo test --workspace --locked`.",
        path.display()
    );
    path
}

fn cli_command(temp: &TempDir, args: &[&str]) -> Command {
    let mut command = Command::new(cli_path());
    environment(&mut command, temp);
    command.args(args);
    command
}

fn query(temp: &TempDir, args: &[&str], timeout: Duration) -> Output {
    TestChild::spawn(&mut cli_command(temp, args)).wait_output_for("CLI status query", timeout)
}

fn socket_path(temp: &TempDir) -> PathBuf {
    temp.path().join("runtime/rigctl/rigctld.sock")
}

fn assert_safe(output: &Output, temp: &TempDir) {
    let private = temp.path().to_str().unwrap();
    for bytes in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(bytes).contains(private));
    }
}

/// One absolute five-second readiness deadline against the actual CLI. Only a
/// genuinely unavailable endpoint is retried; usage, protocol, and operation
/// failures abort immediately. Socket existence is never used as readiness.
fn wait_ready(temp: &TempDir, daemon: &mut TestChild) {
    let deadline = Instant::now() + READINESS_DEADLINE;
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
            assert_valid_status(&output, temp, false);
            return;
        }
        assert_eq!(
            output.status.code(),
            Some(3),
            "daemon readiness failed outside startup unavailability: {output:?}"
        );
        let error: Value = serde_json::from_slice(&output.stderr)
            .unwrap_or_else(|_| panic!("daemon readiness produced non-JSON stderr: {output:?}"));
        assert_eq!(
            error["error"]["code"], "daemon_unavailable",
            "daemon readiness failed outside startup unavailability: {output:?}"
        );
        // Test-only retry for the brief startup window; production never retries.
    }
}

fn assert_valid_status(output: &Output, temp: &TempDir, verbose: bool) {
    assert!(output.status.success(), "{output:?}");
    assert_safe(output, temp);
    if !verbose {
        assert!(output.stderr.is_empty(), "{output:?}");
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("requesting daemon status"), "{stderr}");
        assert!(stderr.contains("received daemon status"), "{stderr}");
    }
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let typed: rigctl_ipc::SystemStatus = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(typed.daemon.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(typed.daemon.protocol_version, 1);
    assert!(value["daemon"]["uptime_ms"].as_u64().is_some());
}

fn assert_defaults_status(output: &Output, temp: &TempDir, verbose: bool) {
    assert_valid_status(output, temp, verbose);
    let mut value: Value = serde_json::from_slice(&output.stdout).unwrap();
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

fn signal(child: &TestChild, signal: libc::c_int) {
    // SAFETY: the PID belongs to the live guarded child and the signal has no pointer arguments.
    assert_eq!(
        unsafe { libc::kill(child.child.id() as libc::pid_t, signal) },
        0
    );
}

fn stop(daemon: &mut TestChild, temp: &TempDir, socket: &Path) -> Output {
    signal(daemon, libc::SIGTERM);
    let output = daemon.wait_output("orderly daemon shutdown");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_safe(&output, temp);
    assert!(!socket.exists(), "daemon did not remove its socket");
    output
}

fn assert_absent(temp: &TempDir, names: &[&str]) {
    for name in names {
        assert!(
            !temp.path().join(name).exists(),
            "unexpected {name} root was created"
        );
    }
}

#[test]
fn actual_cli_queries_daemon_and_survives_same_path_restart() {
    let temp = tempdir().unwrap();
    let socket = socket_path(&temp);
    let mut daemon = start_daemon(&temp);
    wait_ready(&temp, &mut daemon);

    for args in [
        &["--json", "status"][..],
        &["status", "--json"],
        &["--verbose", "--json", "status"],
        &["status", "--verbose", "--json"],
    ] {
        let output = query(&temp, args, DEADLINE);
        assert_defaults_status(&output, &temp, args.contains(&"--verbose"));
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
    assert_absent(&temp, &["config", "state", "cache", "data", "home"]);

    stop(&mut daemon, &temp, &socket);
    daemon = start_daemon(&temp);
    wait_ready(&temp, &mut daemon);
    assert_defaults_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);
    assert_absent(&temp, &["config", "state", "cache", "data", "home"]);
    stop(&mut daemon, &temp, &socket);
}

#[derive(Clone, Copy)]
enum Scenario {
    Loaded,
    InvalidGlobal,
    MissingMouse,
    InvalidMouse,
}

impl Scenario {
    fn label(self) -> &'static str {
        match self {
            Self::Loaded => "loaded",
            Self::InvalidGlobal => "invalid global configuration",
            Self::MissingMouse => "missing mouse reference",
            Self::InvalidMouse => "invalid mouse document",
        }
    }

    fn prepare(self, temp: &TempDir) -> Vec<PathBuf> {
        let config_dir = temp.path().join("config/rigctl");
        fs::create_dir_all(&config_dir).unwrap();
        let global = config_dir.join("config.toml");
        let mouse = config_dir.join("profiles/mouse/gaming.toml");
        match self {
            Self::Loaded => {
                fs::create_dir_all(mouse.parent().unwrap()).unwrap();
                fs::write(&global, CONFIG_REF_MOUSE).unwrap();
                fs::write(&mouse, MOUSE).unwrap();
                vec![global, mouse]
            }
            Self::InvalidGlobal => {
                fs::write(&global, "schema_version = 2\n").unwrap();
                vec![global]
            }
            Self::MissingMouse => {
                fs::write(&global, CONFIG_REF_MOUSE).unwrap();
                vec![global]
            }
            Self::InvalidMouse => {
                fs::create_dir_all(mouse.parent().unwrap()).unwrap();
                fs::write(&global, CONFIG_REF_MOUSE).unwrap();
                fs::write(
                    &mouse,
                    "schema_version = 1\ndpi = 'fast'\npolling_rate = 1000\n",
                )
                .unwrap();
                vec![global, mouse]
            }
        }
    }

    fn assert_configuration(self, configuration: &Value) {
        match self {
            Self::Loaded => {
                assert_eq!(configuration["state"], "loaded");
                assert_eq!(configuration["error"], Value::Null);
                assert_eq!(
                    configuration["profile_references"],
                    json!({
                        "mouse": {"name": "gaming", "state": "structurally_valid"},
                        "keyboard": {"name": null, "state": "not_configured"},
                        "audio": {"name": null, "state": "not_configured"}
                    })
                );
            }
            Self::InvalidGlobal => {
                assert_eq!(configuration["state"], "degraded");
                assert_eq!(configuration["error"]["code"], "invalid_value");
                assert_eq!(configuration["profile_references"], Value::Null);
            }
            Self::MissingMouse | Self::InvalidMouse => {
                assert_eq!(configuration["state"], "degraded");
                assert_eq!(configuration["error"]["code"], "invalid_profile");
                assert_eq!(
                    configuration["profile_references"],
                    json!({
                        "mouse": {"name": "gaming", "state": "invalid"},
                        "keyboard": {"name": null, "state": "not_configured"},
                        "audio": {"name": null, "state": "not_configured"}
                    })
                );
            }
        }
    }

    fn human_error(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Loaded => None,
            Self::InvalidGlobal => Some(("config:", "unsupported_schema_version")),
            Self::MissingMouse => Some(("mouse_profile:", "absent")),
            Self::InvalidMouse => Some(("mouse_profile:", "invalid_type")),
        }
    }
}

#[derive(Debug, PartialEq)]
struct FileState {
    contents: String,
    inode: u64,
    mode: u32,
    modified: SystemTime,
}

fn state_of(path: &Path) -> FileState {
    let metadata = fs::metadata(path).unwrap();
    FileState {
        contents: fs::read_to_string(path).unwrap(),
        inode: metadata.ino(),
        mode: metadata.mode(),
        modified: metadata.modified().unwrap(),
    }
}

fn tree(root: &Path) -> Vec<String> {
    fn walk(directory: &Path, prefix: &Path, entries: &mut Vec<String>) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = prefix.join(&name);
            entries.push(relative.display().to_string());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &relative, entries);
            }
        }
    }
    let mut entries = Vec::new();
    walk(root, Path::new(""), &mut entries);
    entries.sort();
    entries
}

fn assert_only_runtime_was_added(temp: &TempDir, initial: &[String]) {
    let mut expected = initial.to_vec();
    expected.extend(["runtime", "runtime/rigctl"].map(str::to_owned));
    expected.sort();
    assert_eq!(tree(temp.path()), expected);
}

fn assert_preserved(files: &[PathBuf], before: &[FileState]) {
    for (path, before) in files.iter().zip(before) {
        assert_eq!(&state_of(path), before, "{}", path.display());
    }
}

#[test]
fn actual_cli_reports_loaded_and_degraded_snapshots_without_writes() {
    for scenario in [
        Scenario::Loaded,
        Scenario::InvalidGlobal,
        Scenario::MissingMouse,
        Scenario::InvalidMouse,
    ] {
        let label = scenario.label();
        let temp = tempdir().unwrap();
        let files = scenario.prepare(&temp);
        let before: Vec<_> = files.iter().map(|path| state_of(path)).collect();
        let initial_tree = tree(temp.path());
        let socket = socket_path(&temp);

        let mut daemon = start_daemon(&temp);
        wait_ready(&temp, &mut daemon);

        let human = query(&temp, &["status"], DEADLINE);
        assert!(human.status.success(), "{label}: {human:?}");
        assert!(human.stderr.is_empty(), "{label}: {human:?}");
        assert_safe(&human, &temp);
        let text = std::str::from_utf8(&human.stdout).unwrap();
        match scenario.human_error() {
            None => {
                assert!(text.contains("Configuration: loaded"), "{label}: {text}");
                assert!(!text.contains("Error:"), "{label}: {text}");
            }
            Some((document, reason)) => {
                assert!(text.contains("Configuration: degraded"), "{label}: {text}");
                assert!(text.contains("Error: "), "{label}: {text}");
                assert!(text.contains(document), "{label}: {text}");
                assert!(text.contains(reason), "{label}: {text}");
            }
        }

        let json_output = query(&temp, &["status", "--json"], DEADLINE);
        assert!(json_output.status.success(), "{label}: {json_output:?}");
        assert!(json_output.stderr.is_empty(), "{label}: {json_output:?}");
        assert_safe(&json_output, &temp);
        let value: Value = serde_json::from_slice(&json_output.stdout).unwrap();
        scenario.assert_configuration(&value["configuration"]);
        // A successful JSON status is the result object, never an envelope.
        for envelope in ["version", "type", "status", "result"] {
            assert!(
                value.get(envelope).is_none(),
                "{label}: unexpected envelope key {envelope}"
            );
        }

        let verbose = query(&temp, &["--verbose", "--json", "status"], DEADLINE);
        assert!(verbose.status.success(), "{label}: {verbose:?}");
        assert_safe(&verbose, &temp);
        let verbose_value: Value = serde_json::from_slice(&verbose.stdout).unwrap();
        scenario.assert_configuration(&verbose_value["configuration"]);
        let stderr = String::from_utf8_lossy(&verbose.stderr);
        assert!(
            stderr.contains("requesting daemon status"),
            "{label}: {stderr}"
        );
        assert!(
            stderr.contains("received daemon status"),
            "{label}: {stderr}"
        );

        assert_preserved(&files, &before);
        assert_absent(&temp, &["state", "cache", "data", "home"]);
        if matches!(scenario, Scenario::InvalidGlobal | Scenario::MissingMouse) {
            assert!(
                !temp.path().join("config/rigctl/profiles").exists(),
                "{label}: a missing profile tree was created"
            );
        }

        stop(&mut daemon, &temp, &socket);
        assert_only_runtime_was_added(&temp, &initial_tree);
        // A clean restart on the same runtime path observes the same snapshot.
        daemon = start_daemon(&temp);
        wait_ready(&temp, &mut daemon);
        let restarted = query(&temp, &["status", "--json"], DEADLINE);
        assert!(restarted.status.success(), "{label}: {restarted:?}");
        let value: Value = serde_json::from_slice(&restarted.stdout).unwrap();
        scenario.assert_configuration(&value["configuration"]);
        assert_preserved(&files, &before);
        assert_absent(&temp, &["state", "cache", "data", "home"]);
        stop(&mut daemon, &temp, &socket);
    }
}

#[test]
fn actual_cli_local_commands_and_endpoint_errors_have_stable_exit_categories() {
    let temp = tempdir().unwrap();

    let version = query(&temp, &["version"], DEADLINE);
    assert!(version.status.success(), "{version:?}");
    assert!(version.stderr.is_empty());
    assert_eq!(
        std::str::from_utf8(&version.stdout).unwrap(),
        format!("rigctl {}\n", env!("CARGO_PKG_VERSION"))
    );

    let version_json = query(&temp, &["version", "--json"], DEADLINE);
    assert!(version_json.status.success(), "{version_json:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&version_json.stdout).unwrap(),
        json!({"version": env!("CARGO_PKG_VERSION"), "protocol_version": 1})
    );

    for args in [
        &["--version"][..],
        &["--help"],
        &["--json", "--help"],
        &["status", "--help"],
        &["version", "--help"],
    ] {
        let output = query(&temp, args, DEADLINE);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
        assert!(serde_json::from_slice::<Value>(&output.stdout).is_err());
        assert!(String::from_utf8_lossy(&output.stdout).contains("rigctl"));
    }
    let help = query(&temp, &["--help"], DEADLINE);
    let help = std::str::from_utf8(&help.stdout).unwrap();
    assert!(help.contains("Usage:"));
    assert!(help.contains("status"));
    assert!(help.contains("version"));

    let unknown = query(&temp, &["not-a-command", "--json"], DEADLINE);
    assert_eq!(unknown.status.code(), Some(2), "{unknown:?}");
    assert!(unknown.stdout.is_empty(), "{unknown:?}");
    assert_safe(&unknown, &temp);
    let error: Value = serde_json::from_slice(&unknown.stderr).unwrap();
    assert_eq!(error["error"]["code"], "invalid_request");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Usage:")
    );

    // A genuinely absent endpoint yields daemon_unavailable and no creation.
    let missing = query(&temp, &["status", "--json"], DEADLINE);
    assert_eq!(missing.status.code(), Some(3), "{missing:?}");
    assert!(missing.stdout.is_empty());
    assert_safe(&missing, &temp);
    let error: Value = serde_json::from_slice(&missing.stderr).unwrap();
    assert_eq!(error["error"]["code"], "daemon_unavailable");
    assert!(!socket_path(&temp).exists(), "the CLI created an endpoint");

    // A test-owned listener that is already closed refuses connections.
    fs::create_dir_all(temp.path().join("runtime/rigctl")).unwrap();
    let socket = socket_path(&temp);
    drop(UnixListener::bind(&socket).unwrap());
    let identity = fs::symlink_metadata(&socket).unwrap();
    let refused = query(&temp, &["status", "--json"], DEADLINE);
    assert_eq!(refused.status.code(), Some(3), "{refused:?}");
    assert_safe(&refused, &temp);
    let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["error"]["code"], "daemon_unavailable");
    let after = fs::symlink_metadata(&socket).unwrap();
    assert_eq!((identity.dev(), identity.ino()), (after.dev(), after.ino()));

    // A regular file at the runtime base proves a deterministic ENOTDIR path.
    // The public client classifies every non-permission/timeout/disconnect I/O
    // error as transport_error with exit 1.
    let blocker = temp.path().join("blocked-runtime");
    fs::write(&blocker, "keep me").unwrap();
    let mut command = cli_command(&temp, &["status", "--json"]);
    command.env("XDG_RUNTIME_DIR", &blocker);
    let blocked = TestChild::spawn(&mut command).wait_output_for("ENOTDIR status", DEADLINE);
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    assert!(blocked.stdout.is_empty(), "{blocked:?}");
    assert_safe(&blocked, &temp);
    let error: Value = serde_json::from_slice(&blocked.stderr).unwrap();
    assert_eq!(error["error"]["code"], "transport_error");
    assert_eq!(error["error"]["message"], "Daemon communication failed");
    assert_eq!(fs::read_to_string(&blocker).unwrap(), "keep me");

    // Human verbose output keeps diagnostics and the final error on stderr only.
    let mut command = cli_command(&temp, &["--verbose", "status"]);
    command.env("XDG_RUNTIME_DIR", &blocker);
    let human = TestChild::spawn(&mut command).wait_output_for("verbose ENOTDIR", DEADLINE);
    assert_eq!(human.status.code(), Some(1), "{human:?}");
    assert!(human.stdout.is_empty(), "{human:?}");
    assert_safe(&human, &temp);
    let stderr = String::from_utf8_lossy(&human.stderr);
    assert!(
        stderr.contains("rigctl: requesting daemon status"),
        "{stderr}"
    );
    assert!(
        stderr.contains("rigctl: daemon status request failed"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Error: Daemon communication failed"),
        "{stderr}"
    );

    assert_absent(&temp, &["config", "state", "cache", "data", "home"]);
}

struct RawPeer {
    reader: BufReader<UnixStream>,
}

impl RawPeer {
    fn connect(socket: &Path) -> Self {
        let stream = UnixStream::connect(socket).expect("connect raw peer");
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        stream.set_write_timeout(Some(DEADLINE)).unwrap();
        Self {
            reader: BufReader::new(stream),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        // The server may close a rejected connection while this write is in flight.
        if let Err(error) = self.reader.get_mut().write_all(bytes) {
            assert!(
                matches!(
                    error.kind(),
                    std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::NotConnected
                ),
                "raw peer write failed: {error}"
            );
        }
    }

    fn request(&mut self, id: u64) {
        self.send(
            format!(
                "{{\"version\":1,\"type\":\"request\",\"id\":{id},\"method\":\"system.status\",\"params\":{{}}}}\n"
            )
            .as_bytes(),
        );
    }

    fn line(&mut self) -> Value {
        let mut line = String::new();
        assert!(
            self.reader.read_line(&mut line).unwrap() > 0,
            "missing response"
        );
        serde_json::from_str(&line).unwrap()
    }

    fn expect_closed(&mut self) {
        let mut byte = [0];
        match self.reader.read(&mut byte) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe
                ) => {}
            Ok(count) => panic!("offending peer received {count} bytes before closure"),
            Err(error) => panic!("offending peer did not close: {error}"),
        }
    }

    fn expect_eof_within(&mut self, timeout: Duration) {
        self.reader
            .get_ref()
            .set_read_timeout(Some(timeout))
            .unwrap();
        let mut byte = [0];
        match self.reader.read(&mut byte) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe
                ) => {}
            Ok(count) => panic!("peer received {count} bytes instead of closing"),
            Err(error) => panic!("peer did not close within {timeout:?}: {error}"),
        }
    }

    fn read_prefix(&mut self) -> u8 {
        let mut byte = [0];
        self.reader.read_exact(&mut byte).expect("response prefix");
        byte[0]
    }

    fn drain_to_end(&mut self) -> Vec<u8> {
        self.reader
            .get_ref()
            .set_read_timeout(Some(DEADLINE))
            .unwrap();
        let mut bytes = Vec::new();
        self.reader
            .read_to_end(&mut bytes)
            .expect("drain closed peer");
        bytes
    }

    fn assert_eof(&mut self) {
        self.reader
            .get_ref()
            .set_read_timeout(Some(DEADLINE))
            .unwrap();
        let mut byte = [0];
        assert_eq!(self.reader.read(&mut byte).unwrap(), 0);
    }

    fn wait_for_shutdown(&self, deadline: Duration) {
        let descriptor = self.reader.get_ref().as_raw_fd();
        let started = Instant::now();
        loop {
            let remaining = deadline
                .checked_sub(started.elapsed())
                .unwrap_or_else(|| panic!("peer did not shut down within {deadline:?}"));
            let millis = i32::try_from(remaining.as_millis()).unwrap_or(i32::MAX);
            let mut poll = libc::pollfd {
                fd: descriptor,
                events: libc::POLLRDHUP,
                revents: 0,
            };
            // SAFETY: one valid pollfd is passed for the duration of the call;
            // the descriptor remains owned by the peer.
            let result = unsafe { libc::poll(&mut poll, 1, millis) };
            if result < 0 {
                let error = std::io::Error::last_os_error();
                assert_eq!(
                    error.kind(),
                    std::io::ErrorKind::Interrupted,
                    "poll peer shutdown: {error}"
                );
                continue;
            }
            if poll.revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)
                != 0
            {
                return;
            }
        }
    }
}

#[test]
fn actual_daemon_protocol_failures_leave_real_cli_status_usable() {
    let temp = tempdir().unwrap();
    let socket = socket_path(&temp);
    let mut daemon = start_daemon_with(&temp, |command| {
        command.env("RUST_LOG", "debug");
    });
    wait_ready(&temp, &mut daemon);

    // A recoverable ID yields a correlated v1 mismatch, then the stream is reused.
    let mut peer = RawPeer::connect(&socket);
    peer.send(
        b"{\"version\":2,\"type\":\"request\",\"id\":7,\"method\":\"system.status\",\"params\":{}}\n",
    );
    let reply = peer.line();
    assert_eq!(reply["version"], 1);
    assert_eq!(reply["type"], "response");
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["status"], "error");
    assert_eq!(reply["error"]["code"], "protocol_mismatch");
    assert_eq!(reply["error"]["details"]["supported_versions"], json!([1]));
    peer.request(8);
    assert_eq!(peer.line()["status"], "ok");

    for (label, payload) in [
        (
            "negative id",
            b"{\"version\":1,\"type\":\"request\",\"id\":-1,\"method\":\"system.status\",\"params\":{}}\n"
                .to_vec(),
        ),
        (
            "out-of-range id",
            b"{\"version\":1,\"type\":\"request\",\"id\":18446744073709551616,\"method\":\"system.status\",\"params\":{}}\n"
                .to_vec(),
        ),
        (
            "missing id",
            b"{\"version\":1,\"type\":\"request\",\"method\":\"system.status\",\"params\":{}}\n"
                .to_vec(),
        ),
        (
            "duplicate root id",
            b"{\"version\":1,\"type\":\"request\",\"id\":1,\"id\":2,\"method\":\"system.status\",\"params\":{}}\n"
                .to_vec(),
        ),
        (
            "malformed json",
            b"{\"PRIVATE-SENTINEL\":\n".to_vec(),
        ),
        (
            "invalid utf-8",
            b"{\"version\":1,\"type\":\"request\",\"id\":1,\"method\":\"system.status\",\"params\":{},\"x\":\"PRIVATE-SENTINEL\xff\"}\n"
                .to_vec(),
        ),
    ] {
        let mut offending = RawPeer::connect(&socket);
        offending.send(&payload);
        offending.expect_closed();
        let status = query(&temp, &["status", "--json"], DEADLINE);
        assert_valid_status(&status, &temp, false);
        assert_eq!(
            daemon.child.try_wait().unwrap(),
            None,
            "daemon exited after {label}"
        );
    }

    // Invalid status params are correlated and the same stream stays usable.
    let mut peer = RawPeer::connect(&socket);
    peer.send(
        b"{\"version\":1,\"type\":\"request\",\"id\":9,\"method\":\"system.status\",\"params\":{\"PRIVATE-SENTINEL\":1}}\n",
    );
    let reply = peer.line();
    assert_eq!(reply["id"], 9);
    assert_eq!(reply["error"]["code"], "invalid_request");
    peer.request(10);
    assert_eq!(peer.line()["status"], "ok");

    let output = stop(&mut daemon, &temp, &socket);
    for bytes in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(bytes);
        assert!(
            !text.contains("PRIVATE-SENTINEL"),
            "sentinel leaked: {text}"
        );
        assert!(!text.contains(temp.path().to_str().unwrap()));
        assert!(!text.contains("os error"));
    }
}

fn prepare_large_audio(temp: &TempDir) -> String {
    let config_dir = temp.path().join("config/rigctl");
    fs::create_dir_all(&config_dir).unwrap();
    let name = "a".repeat(LARGE_PROFILE_BYTES);
    let document = format!("schema_version = 1\n[audio]\ndefault_profile = '{name}'\n");
    assert!(
        document.len() < MESSAGE_LIMIT,
        "fixture document exceeds the startup limit"
    );
    fs::write(config_dir.join("config.toml"), document).unwrap();
    name
}

#[test]
fn actual_daemon_stalled_clients_expire_without_blocking_real_cli() {
    let temp = tempdir().unwrap();
    let name = prepare_large_audio(&temp);
    let socket = socket_path(&temp);
    let mut daemon = start_daemon_with(&temp, |command| {
        command.env("RUST_LOG", "debug");
    });
    wait_ready(&temp, &mut daemon);

    // A partial frame is closed by the production ten-second frame deadline.
    let mut partial = RawPeer::connect(&socket);
    partial.send(b"{\"version\":1,\"type\":\"request\"");
    assert_valid_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);
    let started = Instant::now();
    partial.expect_eof_within(FRAME_CLOSE_DEADLINE);
    assert!(started.elapsed() <= FRAME_CLOSE_DEADLINE);
    assert_valid_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);

    // The serialized status result remains below the 1 MiB response limit.
    let mut probe = RawPeer::connect(&socket);
    probe.request(50);
    let mut line = String::new();
    probe
        .reader
        .read_line(&mut line)
        .expect("large status line");
    let message = line.trim_end_matches('\n');
    assert!(message.contains(name.as_str()));
    assert!(
        message.len() < MESSAGE_LIMIT,
        "serialized response exceeded the 1 MiB limit"
    );
    drop(probe);

    // A non-reading peer leaves the response incomplete; the production write
    // deadline then closes the connection. Linux poll observes that shutdown
    // without draining the response.
    let mut blocked = RawPeer::connect(&socket);
    blocked.request(1);
    assert_eq!(blocked.read_prefix(), b'{');
    assert_valid_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);
    blocked.wait_for_shutdown(WRITE_CLOSE_DEADLINE);
    let drained = blocked.drain_to_end();
    assert!(
        !drained.ends_with(b"\n"),
        "the stalled response completed instead of timing out"
    );
    assert!(
        drained.len() < name.len(),
        "backpressure was not established: drained {} of {} profile bytes",
        drained.len(),
        name.len()
    );
    assert_valid_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);

    let output = stop(&mut daemon, &temp, &socket);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("operation=\"incomplete_frame_timeout\""),
        "missing incomplete-frame diagnostic: {stderr}"
    );
    assert!(
        stderr.contains("operation=\"write_failed\""),
        "missing write-failure diagnostic: {stderr}"
    );
    assert!(!stderr.contains(temp.path().to_str().unwrap()));
}

#[test]
fn actual_daemon_signals_close_idle_partial_and_blocked_clients_before_restart() {
    for (label, signal_number) in [("SIGINT", libc::SIGINT), ("SIGTERM", libc::SIGTERM)] {
        let temp = tempdir().unwrap();
        let name = prepare_large_audio(&temp);
        let config = temp.path().join("config/rigctl/config.toml");
        let before = state_of(&config);
        let socket = socket_path(&temp);
        let mut daemon = start_daemon(&temp);
        wait_ready(&temp, &mut daemon);

        // An idle persistent client established by a successful prior exchange.
        let mut idle = RawPeer::connect(&socket);
        idle.request(1);
        assert_eq!(idle.line()["status"], "ok");

        // A partial input client that never completes its frame.
        let mut partial = RawPeer::connect(&socket);
        partial.send(b"{\"version\":1,\"type\":\"req");

        // A non-reading client whose large output cannot complete.
        let mut blocked = RawPeer::connect(&socket);
        blocked.request(2);
        assert_eq!(blocked.read_prefix(), b'{');
        assert_valid_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);

        signal(&daemon, signal_number);
        let output = daemon.wait_output("signal shutdown with live clients");
        assert!(output.status.success(), "{label}: {output:?}");
        assert!(output.stdout.is_empty(), "{label}: {output:?}");
        assert_safe(&output, &temp);
        assert!(!socket.exists(), "{label}: socket was not removed");
        assert!(
            temp.path().join("runtime/rigctl").is_dir(),
            "{label}: runtime directory was not retained"
        );

        // Retained peers must observe closure under their own bounded deadlines.
        assert!(idle.drain_to_end().is_empty(), "{label}: idle peer data");
        assert!(
            partial.drain_to_end().is_empty(),
            "{label}: partial peer received data"
        );
        let drained = blocked.drain_to_end();
        assert!(
            !drained.ends_with(b"\n"),
            "{label}: blocked response completed instead of closing"
        );
        assert!(
            drained.len() < name.len(),
            "{label}: blocked response was not truncated"
        );
        assert!(drained.len() < MESSAGE_LIMIT);
        idle.assert_eof();
        partial.assert_eof();
        blocked.assert_eof();

        // Same paths, actual CLI-proven readiness, and preserved user files.
        daemon = start_daemon(&temp);
        wait_ready(&temp, &mut daemon);
        assert_valid_status(&query(&temp, &["status", "--json"], DEADLINE), &temp, false);
        assert_eq!(state_of(&config), before, "{label}: config changed");
        assert_absent(&temp, &["state", "cache", "data", "home"]);
        stop(&mut daemon, &temp, &socket);
    }
}
