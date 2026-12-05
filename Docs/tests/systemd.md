# User-service verification

[Test guide](./README.md) · [Installation and policy](../development/systemd.md)

Issue #10 adds a minimal unit, not Rust behavior. At the issue #10 baseline, 107 ordinary Rust
tests (plus one ignored real-journal probe) formed the automated inventory; see the
[current inventory](./README.md#suite-map) for subsequent additions. In
particular, the daemon executable suite now has thirteen process tests exercising
real SIGINT/SIGTERM, exit status, filter/bootstrap diagnostics, and socket cleanup;
lifecycle tests exercise ownership and replacement preservation. Those tests do not
execute systemd.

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

For isolation, create a unique root under `/tmp/opencode` and a unique runtime-only
unit name. Build and copy **both** release binaries into that root. Copy the
repository unit and change only its `ExecStart` and add unit-local `Environment=`
settings that isolate the daemon's runtime **and** its HOME/config/state/cache/data
trees; the daemon now loads configuration, so isolating only runtime is no longer
sufficient. The invoking shell's real manager environment stays unchanged. The
original unit's `%h/.local/bin/rigctld` specifier remains covered by the separate
static check above, not by this rewritten unit.

```bash
cargo build -p rigctld -p rigctl --release --locked
TEST_ROOT=$(mktemp -d /tmp/opencode/rigctl-i29-XXXXXX)
TEST_UNIT="rigctl-i29-$$.service"
TEST_UNIT_PATH="$TEST_ROOT/$TEST_UNIT"
install -Dm755 target/release/rigctld "$TEST_ROOT/bin/rigctld"
install -Dm755 target/release/rigctl "$TEST_ROOT/bin/rigctl"
awk -v root="$TEST_ROOT" '
    /^\[Service\]$/ {
        print
        print "Environment=XDG_RUNTIME_DIR=" root "/runtime"
        print "Environment=HOME=" root "/home"
        print "Environment=XDG_CONFIG_HOME=" root "/home/.config"
        print "Environment=XDG_STATE_HOME=" root "/home/.local/state"
        print "Environment=XDG_CACHE_HOME=" root "/home/.cache"
        print "Environment=XDG_DATA_HOME=" root "/home/.local/share"
        print "Environment=RUST_LOG=info"
        next
    }
    /^ExecStart=/ { print "ExecStart=" root "/bin/rigctld"; next }
    { print }
' packaging/systemd/rigctld.service > "$TEST_UNIT_PATH"
```

Install cleanup handling **before** creating any manager links, so a failed
assertion cannot leave a runtime unit, link, process or temporary tree behind:

```bash
cleanup() {
    systemctl --user stop "$TEST_UNIT" 2>/dev/null || true
    systemctl --user disable --runtime "$TEST_UNIT" 2>/dev/null || true
    systemctl --user reset-failed "$TEST_UNIT" 2>/dev/null || true
    rm -f -- "${XDG_RUNTIME_DIR:-/nonexistent}/systemd/user/default.target.wants/$TEST_UNIT"
    rm -f -- "${XDG_RUNTIME_DIR:-/nonexistent}/systemd/user/$TEST_UNIT"
    rm -rf -- "$TEST_ROOT"
}
trap cleanup EXIT
```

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
```

Check active/running, the expected executable, and current-user process ownership.
Wait up to five seconds for the isolated socket while checking that the process
remains alive, then verify directory `0700` and socket `0600`. A socket alone is
not readiness; the bounded CLI loop below is the readiness check:

```bash
ready=0
for attempt in $(seq 1 50); do
    if XDG_RUNTIME_DIR="$TEST_ROOT/runtime" HOME="$TEST_ROOT/home" \
        "$TEST_ROOT/bin/rigctl" status --json >"$TEST_ROOT/status.json" 2>"$TEST_ROOT/status.err"; then
        ready=1
        break
    fi
    sleep 0.1
done
test "$ready" = 1
grep -q '"state":"defaults"' "$TEST_ROOT/status.json"
grep -q '"protocol_version":1' "$TEST_ROOT/status.json"
```

Then exercise human, JSON and verbose queries through the same isolated environment.
Each must exit 0, keep success on stdout, and keep verbose diagnostics on stderr.
The result must not contain the temporary root path:

```bash
XDG_RUNTIME_DIR="$TEST_ROOT/runtime" HOME="$TEST_ROOT/home" \
    "$TEST_ROOT/bin/rigctl" status >"$TEST_ROOT/human.txt" 2>"$TEST_ROOT/human.err"
XDG_RUNTIME_DIR="$TEST_ROOT/runtime" HOME="$TEST_ROOT/home" \
    "$TEST_ROOT/bin/rigctl" status --json >"$TEST_ROOT/status.json" 2>"$TEST_ROOT/json.err"
XDG_RUNTIME_DIR="$TEST_ROOT/runtime" HOME="$TEST_ROOT/home" \
    "$TEST_ROOT/bin/rigctl" --verbose --json status >"$TEST_ROOT/verbose.json" 2>"$TEST_ROOT/verbose.err"
test ! -s "$TEST_ROOT/human.err"
test ! -s "$TEST_ROOT/json.err"
grep -q 'requesting daemon status' "$TEST_ROOT/verbose.err"
grep -q 'received daemon status' "$TEST_ROOT/verbose.err"
```

Inspect the journal with bounded waiting rather than assuming immediate delivery:

```bash
journal_wait=0
while :; do
    journalctl --user -u "$TEST_UNIT" --no-pager -o json >"$TEST_ROOT/poll.json" || true
    grep -q '"F_OPERATION":"bind"' "$TEST_ROOT/poll.json" && break
    journal_wait=$((journal_wait + 1))
    test "$journal_wait" -lt 100
    sleep 0.1
done
journalctl --user -u "$TEST_UNIT" --no-pager -o json
journalctl --user -u "$TEST_UNIT" -f
```

Require native bind fields in the JSON output using their quoted field form —
`"F_OPERATION":"bind"`, `"F_SUBSYSTEM":"ipc"`,
`F_BACKEND=unix_socket`, `SYSLOG_IDENTIFIER=rigctld`, `TARGET=rigctld::app`,
`PRIORITY`, and matching `_SYSTEMD_USER_UNIT`. Expect a second formatted stream copy
without native event fields. This establishes unit journal association; `-t rigctld`
alone does not. Run `-f` in a separate terminal before starting/stopping; allow
bounded time for journal delivery rather than assuming immediate output. Stop
following with Ctrl+C. It should show lifecycle records for the test unit. Then:

```bash
systemctl --user stop "$TEST_UNIT"
systemctl --user show "$TEST_UNIT" -p ActiveState -p SubState -p Result -p ExecMainStatus
systemctl --user status "$TEST_UNIT" --no-pager
journalctl --user -u "$TEST_UNIT" --no-pager -o json
```

Require inactive/dead, Result=success, ExecMainStatus=0, `Daemon stopped`, and socket
absence with the runtime directory retained. Point the copied CLI at the now-stopped
runtime and require exit `3` with `daemon_unavailable` rather than a hang. Existing
Rust tests establish the SIGTERM handler and owned-inode cleanup; this live check
establishes that the manager stop uses it successfully.

Always clean up, including on a failed assertion: stop only the unique test unit,
disable it with `--runtime`, remove only any remaining test-owned runtime links,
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

This historical run isolated only the runtime path and did not copy or invoke the
real `rigctl`; it therefore did **not** establish service-plus-CLI request readiness.
The procedure above now adds both binaries, full XDG isolation and a validated CLI
status check.

This does **not** verify a persistent installation at the real home path, actual
future login startup, logout/user-manager termination, linger/multiple-session
behavior, journal outage delivery, crash recovery, or hardware/request readiness.
The initial live-follow assertion read too early; the check was rerun with bounded
waiting before recording success. See the [lifecycle](./daemon-lifecycle.md) and
[logging](./logging.md) inventories for lower-level coverage and gaps. Final
restart/backoff, backend ordering, timeout, filter/environment overrides, hardening,
and package-time enablement remain deferred in
[D014](../development/decisions.md#d014-minimal-development-user-service).

## Recorded F05 run (2026-12-05)

**Status: PASS.** Authorized by the user, run by the orchestrator against the
final working tree following the procedure above exactly. systemd 260 (260.5),
kernel 6.18.66, normal non-root account, user manager running; no pre-existing
rigctld installation, process or socket existed. Full results, binary hashes,
the enable/disable cycle, process ownership, socket permissions, the validated
`defaults` CLI readiness, human/JSON/verbose queries, native journal fields with
the stdout duplicate stream, graceful stop (`Result=success`, exit 0, owned
socket removed, runtime directory retained) and verified cleanup are recorded in
the [completion evidence](../plans/foundation/completion-evidence.md#service-smoke).

Two same-day iterations stopped mid-run on verification-script defects — a
journal-field grep that did not match `journalctl -o json` rendering, then a
`grep -q` SIGPIPE under `pipefail`. Both proved the pre-armed cleanup exactly as
designed (unit not-found, `Result=success`, no surviving process, no socket, no
links, no temporary root), and both corrections are folded into the procedure
above: journal-field assertions use the quoted JSON form
(`"F_OPERATION":"bind"`) and the bounded wait loop is pipefail-safe. Journal
entries from those iterations remain under their unique unit names.

The historical 2026-11-30 entry remains unchanged below. Login/logout, linger
and multiple-session behavior stay unverified until an explicit user-controlled
session test.
