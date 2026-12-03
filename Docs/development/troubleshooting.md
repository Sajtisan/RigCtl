# RigCtl troubleshooting

## Purpose and current limits

This guide connects an observable symptom to evidence and an appropriate recovery
step. It should prevent repeated debugging work and provide a consistent place to
record fixes as more features become usable.

Today it covers building and running the daemon. Bounded IPC dispatch serves only
read-only `system.status`; hardware backends are not implemented, and the daemon
loads a read-only startup configuration snapshot (F04). An initial
[development user service](./systemd.md) is available.
The initial status/version CLI is implemented and verified in the working tree.
Hardware-command examples elsewhere remain future work. See the
[developer guide](./README.md) for startup and checks.

## Collect basic evidence

Run from the repository root:

```bash
git status --short
git branch --show-current
git log -1 --oneline
rustc --version
cargo --version
printenv XDG_RUNTIME_DIR
```

Record the exact command, its exit status, and stderr. Include whether the problem
occurs in a terminal, test runner, sandbox, or a user service. For a
build or test failure, include the first relevant error rather than only the final
summary. Describe local changes because the commit ID alone does not identify an
uncommitted working tree.

## Current symptoms

### The daemon reports an unusable XDG_RUNTIME_DIR

**Meaning:** Default socket-path resolution has no nonempty absolute runtime base. The daemon exits
with status `1` before a usable listener is created.

**Check:** Inspect `printenv XDG_RUNTIME_DIR` in the same environment that launches
the daemon. A desktop terminal and another launcher may have different environments.

**Recovery:** Run from the normal user session, or use the command-scoped temporary
runtime example in the [developer guide](./README.md#run-the-current-daemon).
The current daemon does not invent a fallback runtime path. Empty and relative
values are unusable too; neither is interpreted relative to the working directory.

### Binding fails with an occupied path or address-in-use error

**Meaning:** Something already exists at
`$XDG_RUNTIME_DIR/rigctl/rigctld.sock`. It may be another instance, a stale socket,
or a different filesystem object. Startup does not delete it automatically.

**Check:** Identify any existing daemon process and inspect the pathname. When
`XDG_RUNTIME_DIR` is set, these commands inspect rather than modify the object:

```bash
pgrep -a -x rigctld
ls -ld -- "$XDG_RUNTIME_DIR/rigctl"
ls -l -- "$XDG_RUNTIME_DIR/rigctl/rigctld.sock"
```

**Recovery:** If it belongs to a live instance, stop that instance normally before
starting another. For investigation, an isolated temporary runtime avoids altering
the existing path. A leftover object should only be removed manually after its
ownership and the absence of a live owner are established; there is no automatic
stale-socket recovery procedure yet.

### Startup or tests fail with PermissionDenied or Operation not permitted

**Meaning:** The failure can come from directory permissions or an execution
environment that prohibits Unix socket operations.

**Check:** Inspect the runtime directory and the command's sandbox restrictions.
The expected RigCtl directory mode is `0700`; the socket mode is `0600`. The normal
automated socket tests also need permission to create temporary Unix sockets.

**Recovery:** Use a directory owned by the current user and an execution
environment that permits the required socket operations. Elevating the entire
daemon is not part of the initial design. For failures confined to tests, see
[test diagnostics](../tests/README.md#diagnosing-failures).

### The daemon is quiet after startup

**Meaning:** INFO records startup/listener binding and orderly shutdown. Idle waiting
has no periodic logs. `RUST_LOG` may also suppress events.

**Check:** Inspect stderr and the active filter. Use `RUST_LOG=info,rigctld::app=debug`
for startup-stage/signal diagnostics. Configuration/state/hardware hooks remain
placeholders; no successful loading/backend events are expected yet.

**Recovery:** No action is needed for a quiet idle daemon. Ctrl+C should remove its
socket. See [logging destinations and filters](./README.md#daemon-logging).

### Logging warns that the journal is unavailable or the filter is invalid

**Meaning:** Logging setup is degraded but startup continues. Unavailable journald
uses stderr; invalid/non-Unicode `RUST_LOG` uses INFO with a fixed warning. Warnings
do not expose supplied filter values or raw source errors.

**Check:** Read stderr. For terminal runs inspect `journalctl -t rigctld`; installed
user services can use `journalctl --user -u rigctld` and `-f`. The repository supplies
the unit; [install it explicitly](./systemd.md#build-and-install) before using unit
selectors. Journal permissions and retention are external to RigCtl.

**Recovery:** Correct `RUST_LOG` or restore the normal session/journal environment.
Do not create a RigCtl log directory. Stderr remains active even with journald,
because the journal layer cannot report later delivery failures. A warning about
an existing subscriber means the library host retains control of logging.

### A client connects but gets no response

**Meaning:** The daemon serves bounded IPC requests but installs only read-only
`system.status`; a connection alone does not establish request readiness.
The CLI status request has bounded deadlines and does not retry or start the daemon.
The daemon publishes its startup configuration snapshot; a degraded snapshot still
answers status, so compare it against the documents on disk. Restart, not
mutation, observes edits.

**Check:** Compare the behavior against the implementation-status section of the
[IPC reference](../design/ipc.md#implementation-status).

**Recovery:** Check that the daemon and CLI use the same `XDG_RUNTIME_DIR`.
Use the component tests for transport validation. Hardware commands remain future work.

### A socket remains after SIGKILL or a crash

**Meaning:** Forced termination can bypass Rust cleanup. Closing the process's
socket descriptor does not necessarily remove the filesystem pathname.

**Check:** Distinguish forced termination from SIGINT/SIGTERM and establish whether
any process still owns the endpoint. A subsequent bind failure does not by itself
prove the old object is safe to delete.

**Recovery:** Follow the occupied-path investigation above. Use SIGINT or SIGTERM
for normal stops. Automatic crash recovery is deferred.

### Shutdown reports a socket cleanup failure

**Meaning:** The listener has been closed, but the owned pathname could not be
inspected or removed. The daemon reports failure with exit status `1`.

**Check:** Inspect the error context and whether a parent directory was moved,
replaced, or became inaccessible. The cleanup code preserves replacement objects
whose filesystem identity does not match the original socket.

**Recovery:** Investigate the specific filesystem error and remaining object before
restarting. Do not assume cleanup failure means the daemon is still running.

### The user service fails to execute or reports active without serving commands

**Check:** Use `systemctl --user cat rigctld`, `systemctl --user status rigctld`,
and `journalctl --user -u rigctld`. The unit executes `$HOME/.local/bin/rigctld`
without a PATH search. Confirm the installed binary exists and is executable,
then reload the manager after changing the unit. A terminal's environment is not
necessarily the manager's environment; inspect `systemctl --user show-environment`
for `XDG_RUNTIME_DIR` and any inherited `RUST_LOG`.

**Recovery:** Follow the [development installation/update guide](./systemd.md).
`Type=exec` confirms execution only; active state does not promise request dispatch.
Native journal and formatted stderr copies of an event are expected under the
initial [logging policy](./systemd.md#logging-policy). Investigate failures before
restarting; there is no automatic restart or stale-socket removal policy.

## Future troubleshooting sections

These sections intentionally have no device-specific fixes yet. Fill them only
after the relevant behavior and diagnostics can be reproduced.

| Area | Why the section matters | Add when implemented |
| --- | --- | --- |
| Configuration and profiles | Separate syntax/schema failures from missing references and persistence errors | Example diagnostic, affected file, validation command, safe correction, recovery behavior |
| OpenRazer mouse | Separate missing hardware, backend availability, capabilities, and read-back mismatch | Verified discovery checks, backend/driver versions, permission diagnosis, operation-specific recovery |
| Ajazz keyboard | Diagnose interface selection, report errors, and connection-mode differences | Verified device IDs, HID reports, permitted transports, protocol fixtures, recovery limitations |
| PipeWire EQ | Identify the correct output and distinguish filter setup from profile state | Selected integration mechanism, graph inspection, reconnect behavior, safe bypass/removal |
| Crusher ANC 2 | Separate unknown current mode from control-transport failures | Verified channel, notifications/query behavior, reconnect checks, concurrent controller behavior |
| Fans, later | Diagnose permissions and missing sensors without losing safe control | Verified target interface, selected privilege model, fallback state, recovery and stop procedures |

## Template for a new troubleshooting entry

```text
Symptom:
Applies to: version/commit, backend, device, environment
Expected behavior:
Evidence to collect:
Read-only diagnostic commands and example output:
Confirmed cause and how it was established:
Recovery steps and any state they change:
How to confirm recovery:
Known limits or unresolved causes:
Related issue, test, research note, or decision:
```

When a diagnosis reveals a new design constraint, also update the
[decision log](./decisions.md) or the relevant
[hardware research note](../hardware/README.md).
