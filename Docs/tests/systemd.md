# User-service verification

[Test guide](./README.md) · [Installation and policy](../development/systemd.md)

Issue #10 adds a minimal unit, not Rust behavior. At the issue #10 baseline, 107 ordinary Rust
tests (plus one ignored real-journal probe) formed the automated inventory; see the
[current inventory](./README.md#suite-map) for subsequent additions. In
particular, the eight process tests exercise real SIGINT/SIGTERM, exit status,
filter/bootstrap diagnostics, and socket cleanup; twelve lifecycle tests exercise
ownership and replacement preservation. Those tests do not execute systemd.

## Static validation without installation

Run from the repository root after building. A temporary HOME supplies the unit's
exact `%h/.local/bin/rigctld` path without changing the real installation. This
validates the original unit, not a rewritten `ExecStart`. It requires systemd
lookup/socket access even though it does not launch a service:

```bash
cargo build -p rigctld --release --locked
(
    set -eu
    rigctl_verify_dir=$(mktemp -d /tmp/rigctl-verify.XXXXXX)
    trap 'rm -r -- "$rigctl_verify_dir"' EXIT
    install -Dm755 target/release/rigctld "$rigctl_verify_dir/home/.local/bin/rigctld"
    HOME="$rigctl_verify_dir/home" systemd-analyze --user verify packaging/systemd/rigctld.service
)
```

`systemd-analyze` should exit zero with no diagnostics. A restricted environment
may prohibit its lookup sockets. A passing static check establishes syntax and
executable-path validity in that temporary layout, not actual service operation.

## Separate live procedure

Use an accessible user manager and readable journal under a normal, non-root
account. First inspect `systemctl --user show rigctld.service`,
`systemctl --user list-unit-files 'rigctld*'`, `pgrep -a -x rigctld`, the default
socket, and both development installation paths. Preserve all existing resources.
Do not install over them or stop their processes. Check the manager's environment
for `XDG_RUNTIME_DIR` and `RUST_LOG`; do not change its global environment for tests.

For isolation, create a unique `/tmp/rigctl-i10-XXXXXX` directory with a private
runtime child and a copy of `target/release/rigctld`. Copy the repository unit as
`rigctl-i10-XXXXXX.service` inside it. Change only `ExecStart` to the temporary
binary's absolute path and add `Environment=XDG_RUNTIME_DIR=<temporary-runtime>`
in `[Service]`. Keep type, journal forwarding, and install target unchanged. This
tests the same binary and lifecycle while separating its socket and installation.
The original executable-path specifier is covered by the static check above.

Use the unique name/path in every command below; `TEST_UNIT` and `TEST_UNIT_PATH`
stand for those values, not the normal `rigctld.service`:

```bash
systemd-analyze --user verify "$TEST_UNIT_PATH"
systemctl --user link --runtime "$TEST_UNIT_PATH"
systemctl --user enable --runtime "$TEST_UNIT"
systemctl --user is-enabled "$TEST_UNIT"
systemctl --user disable --runtime "$TEST_UNIT"
```

Assert `enabled-runtime`, and inspect the runtime-only
`$XDG_RUNTIME_DIR/systemd/user/default.target.wants/$TEST_UNIT` symlink before
disabling. It must resolve to the temporary unit. Disable must remove it. Some
systemd versions also remove the runtime unit link: link it again before startup.
No persistent enablement, logout, or reboot is needed for this configuration check.

```bash
systemctl --user link --runtime "$TEST_UNIT_PATH"
systemctl --user start "$TEST_UNIT"
systemctl --user status "$TEST_UNIT" --no-pager
systemctl --user show "$TEST_UNIT" -p MainPID -p ActiveState -p SubState -p ExecStart
journalctl --user -u "$TEST_UNIT" --no-pager -o json
journalctl --user -u "$TEST_UNIT" -f
```

Check active/running, the expected executable and current-user process ownership.
Wait up to five seconds for the isolated socket, checking the process remains alive;
verify directory `0700` and socket `0600`. In JSON output require native bind fields
`F_OPERATION=bind`, `F_SUBSYSTEM=ipc`, `F_BACKEND=unix_socket`,
`SYSLOG_IDENTIFIER=rigctld`, `TARGET=rigctld::app`, `PRIORITY`, and matching
`_SYSTEMD_USER_UNIT`. Expect a second formatted stream copy without native event
fields. This establishes unit journal association; `-t rigctld` alone does not.

Run `-f` in a separate terminal before starting/stopping; allow bounded time for
journal delivery rather than assuming immediate output. Stop following with Ctrl+C.
It should show lifecycle records for the test unit. Then:

```bash
systemctl --user stop "$TEST_UNIT"
systemctl --user show "$TEST_UNIT" -p ActiveState -p SubState -p Result -p ExecMainStatus
systemctl --user status "$TEST_UNIT" --no-pager
journalctl --user -u "$TEST_UNIT" --no-pager -o json
```

Require inactive/dead, Result=success, ExecMainStatus=0, `Daemon stopped`, and socket
absence with the runtime directory retained. Inactive `status` returning 3 is
expected. Existing Rust tests establish the SIGTERM handler and owned-inode cleanup;
this live check establishes that the manager stop uses it successfully.

Always clean up, including on a failed assertion: stop only the unique test unit,
disable it with `--runtime`, remove only any remaining test-owned runtime link,
reload the manager, and reset only its failed state if present. Confirm
LoadState=not-found/ActiveState=inactive, both runtime links absent, no test process,
and no socket before deleting the unique temporary directory. If stop fails,
investigate before deleting its executable or runtime. Leave persistent user
configuration, normal sockets, and unrelated services untouched. Journal records
are expected to remain; do not purge the journal.

## Recorded evidence and gaps

On **2026-11-30**, systemd **260.5**, the implementation environment provided a
working normal-user manager and journal when local socket access was allowed.
The original unit passed the temporary-HOME static check. An isolated runtime-only
unit verified execution, active/running status, current-user process ownership,
structured journal fields and unit association, formatted stderr duplicates,
live following, successful stop/exit 0, socket permissions and cleanup, retained
runtime directory, and runtime enable/disable configuration. The temporary unit,
links, binary, and runtime were removed; the normal development paths were not
installed and persistent enablement was not changed. Test journal entries remain.

This does **not** verify a persistent installation at the real home path, actual
future login startup, logout/user-manager termination, linger/multiple-session
behavior, journal outage delivery, crash recovery, or hardware/request readiness.
The initial live-follow assertion read too early; the check was rerun with bounded
waiting before recording success. See the [lifecycle](./daemon-lifecycle.md) and
[logging](./logging.md) inventories for lower-level coverage and gaps. Final
restart/backoff, backend ordering, timeout, filter/environment overrides, hardening,
and package-time enablement remain deferred in
[D014](../development/decisions.md#d014-minimal-development-user-service).
