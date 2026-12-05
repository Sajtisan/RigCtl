# Daemon lifecycle and process tests

[Back to the test guide](./README.md)

These suites cover the issue #4 lifecycle implementation and later serving work.
The daemon accepts bounded IPC requests and dispatches read-only `system.status`.
The rationale for the boundaries is recorded in
[D001–D007](../development/decisions.md#decision-index).

## Application lifecycle

Application cancellation requests asynchronous teardown of owned work while the
runtime remains alive and driven. Public lifecycle and controlled
[resource-ordering tests](../../crates/rigctld/src/ipc/cancellation_tests.rs) cover
client termination before socket cleanup; runtime destruction or a crash cannot
guarantee asynchronous teardown.

The [scoped logging integration tests](../../crates/rigctld/tests/scoped_lifecycle_logging.rs)
check bind and shutdown diagnostics under task-scoped subscribers on current-thread
and multithread runtimes. Logging unit tests additionally cover scoped shutdown
failures, cleanup failures, and subscriber retention after caller cancellation.

**Source:** [app_lifecycle.rs](../../crates/rigctld/tests/app_lifecycle.rs)

```bash
cargo test -p rigctld --test app_lifecycle
```

The lifecycle integration tests call the public `Application` API directly within
a Tokio test runtime. Each test uses `tempfile::tempdir()` and supplies the RigCtl
runtime directory explicitly, so it does not rely on the developer's XDG settings.
`run_until()` accepts a shutdown future, letting tests control when the application
ends without registering real process signals.
The waiting test uses a channel handshake to confirm that the shutdown future has
been polled before asserting that the task remains running.

| Test | Scenario and expected result |
| --- | --- |
| `waits_for_shutdown_without_hardware_and_cleans_up_for_restart` | Start without hardware, confirm the task is waiting, connect an idle client, and trigger shutdown; the task succeeds, the socket disappears, the directory remains, and a second startup can bind the same path |
| `failed_shutdown_future_still_cleans_up` | Inject a shutdown error; return that error while still removing the socket |
| `dropping_application_cleans_up` | Drop the application without running it; best-effort cleanup removes its socket |
| `cancelling_running_application_cleans_up` | Abort a task waiting on a never-completing shutdown future; the task reports cancellation and the socket is removed |
| `occupied_socket_is_preserved_and_original_listener_still_works` | Start a second application at an active socket path; startup fails and the first listener still permits a connection |
| `occupied_regular_file_is_preserved` | Put a normal file at the socket path; startup fails without changing the file contents |
| `cleanup_succeeds_if_socket_was_already_removed` | Remove the pathname before shutdown; cleanup treats its absence as success |
| `cleanup_preserves_replacement_file` | Move the original socket and replace its pathname with a regular file; shutdown preserves the replacement |
| `cleanup_preserves_replacement_socket` | Move the original socket and start a replacement listener at its old path; shutting down the original preserves the replacement's connectivity |
| `cleanup_preserves_replacement_symlink` | Move the socket and place a symlink at the old path; shutdown preserves both the symlink and its target |
| `explicit_cleanup_failure_is_reported` | Move the runtime directory and replace its old name with a regular file; cleanup returns contextual failure and preserves the blocking file |
| `invalid_runtime_directory_fails_startup` | Use a regular file as the runtime-directory path; startup returns contextual failure without altering its contents |

### Why the filesystem scenarios are arranged this way

Replacement tests rename the original socket rather than immediately deleting it.
This retains its original filesystem inode and avoids relying on whether the
filesystem immediately reuses an inode for a new object. The tests can then check
the ownership guard's behavior against a distinct replacement.

The explicit-failure test blocks access to the original socket path by turning its
parent path into a regular file. It produces a deterministic cleanup error without
depending on permission checks that a privileged process could bypass.

### Limits

- The idle-client lifecycle scenario does not establish a status response; see
  [bounded production serving](./ipc.md#bounded-production-serving-f02).
- Lifecycle tests demonstrate startup with no implemented hardware hooks. They do
  not demonstrate recovery from an unavailable real backend or initialization
  failures inside future configuration/state/subsystem implementations.
- Cleanup tests cover controlled pathname replacement. They do not prove an atomic
  ownership check and unlink under concurrent filesystem mutation.
- SIGKILL, process crashes, and stale-socket recovery are not covered. They cannot
  be inferred from tests of ordinary resource drops or Tokio task cancellation.
- Signal-registration failure and the socket-permission-setting failure path have
  no dedicated injected-failure tests. Combined shutdown and cleanup failure
  precedence is covered by the [logging suite](./logging.md).

## Executable behavior

**Source:** [daemon_process.rs](../../crates/rigctld/tests/daemon_process.rs)

```bash
cargo test -p rigctld --test daemon_process
```

These thirteen tests launch the actual daemon binary using Cargo's
`CARGO_BIN_EXE_rigctld` path. They do not require a separately installed executable.
The test helper captures stdout/stderr and gives the child temporary XDG runtime,
configuration, and state paths. Startup readiness is observed by waiting for the
socket pathname while checking that the child remains alive.

| Test | Scenario and expected result |
| --- | --- |
| `sigint_shuts_down_cleanly` | Send SIGINT after socket creation; the daemon exits successfully, removes the socket, retains its runtime directory, emits INFO lifecycle diagnostics on stderr and no stdout, and creates no configuration or state directory |
| `sigterm_shuts_down_cleanly` | Verify the same behavior using SIGTERM, the shutdown signal used by the initial user service |
| `missing_runtime_environment_exits_with_failure` | Remove `XDG_RUNTIME_DIR` from the child environment; exit status is `1`, stdout is empty, and stderr identifies the missing variable |
| `filtering_never_suppresses_the_returned_startup_error` | RUST_LOG=off still preserves final startup error on stderr and exit 1 |
| `invalid_filter_warns_without_exposing_its_value_or_changing_lifecycle` | Fixed warning and INFO fallback; successful shutdown/socket cleanup and no secret echo |
| `rust_log_selects_implementation_diagnostics_without_stdout_output` | Global/targeted verbosity selects actual DEBUG diagnostics; stdout remains empty |
| `socket_startup_does_not_require_config_or_state_bases` | Valid runtime with no HOME, relative config base and empty state base; binds, answers `system.status` with explicit degraded configuration and `null` references rather than a fabricated state, creates no config/state directories, and shuts down successfully |
| `occupied_socket_path_exits_with_failure_without_deleting_file` | Prepopulate the socket pathname with a regular file; exit status is `1`, stdout is empty, stderr identifies IPC startup failure, and the file contents are preserved |

### Synchronization and cleanup

The process helper uses five-second deadlines for readiness and exit waits, with
ten-millisecond sleeps between checks. It sends signals through the external
`kill` utility using only the child PID. Its drop guard attempts to kill and reap
the child even if the test fails, so a failed assertion does not normally leave a
daemon process behind.

Readiness here means that the socket has been created; it does not promise request
service readiness. Output is captured in anonymous temporary files by the helper shared with the
isolated logging child test. It is read after process exit, including early-exit
and timeout reports; pipe capacity cannot block the child. Normal diagnostics are finite lifecycle events plus optional bootstrap warnings;
these tests are not stress tests of large diagnostic streams. See the
[logging tests](./logging.md) for filtering and delivery policy coverage.

### Limits

These tests verify the executable directly, not a systemd unit, installation flow,
or journald integration; see the separate [service verification](./systemd.md).
They do not verify root refusal, a systemd restart policy,
or behavior after fatal signals. No test requires root privileges. The startup
failure scenarios verify exit code `1`; CLI-specific codes and JSON rendering
remain outside these suites and are covered by the
[initial CLI inventory](./ipc.md#issue-27-initial-cli), including a separate
real executable-to-executable exchange.

## Startup process evidence (issue #28)

**Source:** [startup_process.rs](../../crates/rigctld/tests/startup_process.rs)

```bash
cargo test -p rigctld --test startup_process
```

These three tests launch the actual daemon binary in a test-owned environment,
so configuration files can be prepared before startup, inspected between runs,
and the same environment can be restarted in place. They prove the F04
contracts that only a real process can: snapshot immutability across edits,
file preservation across repeated queries and a clean restart, and that the
deferred keyboard/audio namespaces are never opened. Both process suites share
the environment builder, readiness wait and termination sequence through
[`tests/support/daemon.rs`](../../crates/rigctld/tests/support/daemon.rs).

| Test | Scenario and expected result |
| --- | --- |
| `repeated_status_and_clean_restart_preserve_existing_files` | A valid document with all three references loads as `loaded` with `structurally_valid`/`deferred` references; repeated queries return the identical configuration object; after a stop and an in-place restart the state is still `loaded`; contents, inode, mode and modification time of every pre-existing file are unchanged, and the whole temporary tree gains only the daemon's own runtime directory |
| `startup_snapshot_survives_edits_and_restart_observes_them` | Editing the global document after startup cannot mutate the published snapshot; the same queries keep returning the original object; after a restart the edit is observed as `degraded` with `invalid_profile` and the new mouse reference marked `invalid`, and the degraded daemon remains fully queryable |
| `deferred_namespaces_are_never_opened_by_the_daemon` | inotify `IN_ACCESS`/`IN_OPEN` watches on the keyboard and audio profile directories report no events across queries and a restart while the status stays `loaded`; the deliberately malformed documents remain in place |

The loader-level classification (absence, degraded documents, size boundaries,
nonregular entries, injected failures) is covered in
[Configuration: startup loading](./config.md#startup-loading-issue-28), and the
structured startup events in [Logging](./logging.md).

### Limits

These tests prove observable process behavior: one snapshot per process,
restart-observes-edits, and no reads in deferred namespaces. They do not trace
every syscall, do not simulate power loss or hostile concurrent directory
replacement, and use no hardware. The inotify watches cover the deferred
namespaces only; the global document and the referenced mouse profile are
legitimately opened once per startup.

## Full-executable completion evidence (issue #29)

**Source:** [cli_process.rs](../../crates/rigctld/tests/cli_process.rs)

```bash
cargo build -p rigctl --bin rigctl --locked
cargo test -p rigctld --test cli_process --locked
```

This suite drives both actual executables and raw peers. Unlike the daemon-only
process helper above, its readiness is a successful validated `rigctl status
--json` within one absolute five-second deadline; socket existence and sleeps are
never treated as readiness. It covers loaded/degraded startup environments with
file preservation, local and endpoint exit categories, raw protocol failures,
production frame/write deadline expiry, and SIGINT/SIGTERM shutdown while idle,
partial and blocked clients are live. See the
[F05 executable evidence](./ipc.md#issue-29-executable-evidence) for the scenario
table and the [completion evidence](../plans/foundation/completion-evidence.md)
for recorded results.

### Limits

The raw peers are bounded and owned; the suite is native-Linux-only and requires
the sibling CLI built with the same profile/target directory. The 300-second idle
deadline remains covered with paused time rather than a real wait. Service-manager
and login/logout behavior remain outside this suite.
