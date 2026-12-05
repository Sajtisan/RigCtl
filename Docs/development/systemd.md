# Development user service

[Developer guide](./README.md) · [Service verification](../tests/systemd.md)

The initial [rigctld.service](../../packaging/systemd/rigctld.service) runs the
normal daemon as the current user through `systemd --user`. Use a normal login
account, without sudo. The CLI never starts or manages the service.

## Behavior and limits

`Type=exec` reports successful execution of the binary, not application readiness.
Even a bound socket and an active service do **not** establish request readiness.
The daemon accepts bounded IPC requests and dispatches read-only `system.status`;
a successful status response establishes serving readiness. There is no readiness
notification or socket activation. The daemon loads a read-only startup
configuration snapshot before binding (F04); state/hardware startup hooks
remain placeholders.

`WantedBy=default.target` allows opt-in startup with the user manager. On a normal
login-managed session this starts with login and stops when the user manager
exits. Multiple sessions share the same manager; closing one terminal or logging
out of one session need not stop it. Existing linger settings can keep the manager
running beyond logout. This guide does not change linger or guarantee graphical
session-specific lifetime.

There is no `ExecStop`: systemd's default SIGTERM reaches the existing graceful
shutdown handler. The daemon closes its listener and removes only its owned socket,
retaining the runtime directory. The directory is `0700` and socket `0600`.
SIGKILL, a crash, or expiry of the manager's default stop timeout can bypass cleanup;
startup does not remove stale sockets. Never delete an occupied path blindly.

The unit intentionally sets no restart policy, backend ordering, failure backoff,
shutdown timeout, `RUST_LOG`, hardening, or package-time enablement policy. Installed
manager defaults apply for now, including no automatic restart by default; a failed
daemon may remain failed until investigated and started again. These are initial
development defaults, not finalized release decisions. There are no privileged
helpers, udev rules, Nix packaging, or hardware integrations.

## Logging policy

Native structured journald delivery remains canonical. Both stdout and stderr are
explicitly forwarded to the journal; daemon stdout is currently empty. The
existing always-on filtered stderr mirror is preserved, including unconditional
bootstrap/fallback warnings and the executable's final error report. Discarding
stderr would lose those diagnostics when native journal setup fails or events are
filtered off.

When both paths work, each filtered event can appear twice: a native structured
entry (`_TRANSPORT=journal`, with `F_OPERATION`, `F_SUBSYSTEM`, `TARGET`, etc.) and
a formatted stderr entry (`_TRANSPORT=stdout`, without those native event fields).
Bootstrap warnings/final errors are stderr-only. This deliberate initial tradeoff
retains the independent diagnostic path because the native layer ignores later
send errors. Both routes still depend on journald under the service: retention and
outage delivery are not guaranteed. Deduplication or a service-aware mirroring
policy requires later design. See [D014](./decisions.md#d014-minimal-development-user-service).

## Build and install

The reproducible development executable paths are **`$HOME/.local/bin/rigctld`**
and **`$HOME/.local/bin/rigctl`**. The unit quotes `%h/.local/bin/rigctld`; `%h` is
expanded by the user manager. The CLI is always invoked by absolute path in this
guide. Neither binary uses the terminal's PATH, a Cargo/rustup wrapper, or a
checkout-relative path. These locations are development conventions; a release
package may choose different paths later. The manager supplies the normal absolute
`XDG_RUNTIME_DIR`; this unit does not override it. Terminal environment changes do
not automatically propagate to the manager.

From the repository root, inspect existing state first:

```bash
systemctl --user cat rigctld.service
systemctl --user show rigctld.service -p LoadState -p ActiveState -p FragmentPath
systemctl --user is-enabled rigctld.service
pgrep -a -x rigctld
ls -ld -- "$HOME/.local/bin/rigctld" "$HOME/.local/bin/rigctl"
ls -l -- "$XDG_RUNTIME_DIR/rigctl/rigctld.sock"
```

Missing-unit/file/process results are expected for a fresh installation. If a unit,
binary, daemon, or socket already exists, identify its owner before proceeding.
Do not overwrite another installation or stop another daemon. Use the isolated
[verification procedure](../tests/systemd.md) to test alongside it.

The following fresh-install block builds and installs both release binaries and
the unit. It refuses existing destinations, including dangling symlinks. Use the
session's absolute `XDG_CONFIG_HOME` if set, otherwise `$HOME/.config`; keep it
consistent with the user manager's configuration search path. Run each block only
after checking the previous result.

```bash
(
    set -eu
    cargo build -p rigctld -p rigctl --release --locked
    rigctl_unit_dir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
    case "$rigctl_unit_dir" in /*) ;; *) exit 1 ;; esac
    test ! -e "$HOME/.local/bin/rigctld"
    test ! -L "$HOME/.local/bin/rigctld"
    test ! -e "$HOME/.local/bin/rigctl"
    test ! -L "$HOME/.local/bin/rigctl"
    test ! -e "$rigctl_unit_dir/rigctld.service"
    test ! -L "$rigctl_unit_dir/rigctld.service"
    install -Dm755 target/release/rigctld "$HOME/.local/bin/rigctld"
    install -Dm755 target/release/rigctl "$HOME/.local/bin/rigctl"
    install -Dm644 packaging/systemd/rigctld.service "$rigctl_unit_dir/rigctld.service"
    systemd-analyze --user verify "$rigctl_unit_dir/rigctld.service"
    systemctl --user daemon-reload
)
```

The syntax verifier also checks executable existence; run it after installation.
For validation without installing that path, see the test guide.

## Manage and inspect

Manual lifecycle (installation and reload alone do not start or enable it):

```bash
systemctl --user start rigctld
systemctl --user status rigctld --no-pager
systemctl --user show rigctld -p MainPID -p ActiveState -p SubState -p Result
journalctl --user -u rigctld
journalctl --user -u rigctld -f
journalctl --user -u rigctld -o json
systemctl --user stop rigctld
```

After starting, query the same daemon through the installed absolute CLI:

```bash
"$HOME/.local/bin/rigctl" version
"$HOME/.local/bin/rigctl" status --json
"$HOME/.local/bin/rigctl" --verbose status
```

`version` is local and needs no daemon. A successful, validated `status` query is
the readiness check: an active unit, a bound socket, or `Type=exec` success alone
does not prove that requests are served. `status` exits `3` when the daemon is
inactive or unreachable, `1` for other operation/protocol failures, and `2` for
local usage errors. Queries never start the service.

Stop live journal following with Ctrl+C; that does not stop the service. A normal
stop should report `inactive (dead)`, successful exit, `Daemon stopped` in the
journal, and no owned `rigctld.sock`. `status` returns a nonzero status for an
inactive/failed unit; inspect the displayed state. Check the socket separately:
`test ! -e "$XDG_RUNTIME_DIR/rigctl/rigctld.sock"`.

Only when you want automatic startup on future user-manager starts:

```bash
systemctl --user enable rigctld
systemctl --user is-enabled rigctld
```

`is-enabled` should report `enabled` via a `default.target.wants/rigctld.service`
symlink; it does not start the service now. Use `start` separately, or explicitly
choose `enable --now`. To undo automatic startup:

```bash
systemctl --user disable rigctld
systemctl --user is-enabled rigctld
```

The latter reports `disabled` with a nonzero exit status. Disable does not stop a
running service; use `stop` separately. No logout/reboot is needed to inspect
this configuration. Actual future-login behavior needs a session test.

## Update or remove your development installation

Only operate on the installation you created above. Confirm `FragmentPath` and
`systemctl --user cat rigctld` still identify it, inspect any drop-ins, and confirm
ownership of both binaries. Build successfully **before** stopping it. Stop and
verify socket cleanup before replacing either binary (avoids writing over a running
executable):

```bash
(
    set -eu
    cargo build -p rigctld -p rigctl --release --locked
    systemctl --user stop rigctld
    systemctl --user show rigctld -p ActiveState -p Result -p ExecMainStatus
    test "$(systemctl --user show rigctld -p ActiveState --value)" = inactive
    test "$(systemctl --user show rigctld -p Result --value)" = success
    test ! -e "$XDG_RUNTIME_DIR/rigctl/rigctld.sock"
    install -m755 target/release/rigctld "$HOME/.local/bin/rigctld"
    install -m755 target/release/rigctl "$HOME/.local/bin/rigctl"
    install -m644 packaging/systemd/rigctld.service "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/rigctld.service"
    systemd-analyze --user verify "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/rigctld.service"
    systemctl --user daemon-reload
    systemctl --user start rigctld
    systemctl --user status rigctld --no-pager
    "$HOME/.local/bin/rigctl" status --json
)
```

Do not proceed with replacement if stop or cleanup failed. Existing enablement is
preserved; `daemon-reload` does not replace the running process, hence the stop/start.
For removal, disable and stop, verify state/cleanup, then remove only your files:

```bash
(
    set -eu
    systemctl --user disable --now rigctld
    systemctl --user show rigctld -p ActiveState -p Result -p ExecMainStatus
    test "$(systemctl --user show rigctld -p ActiveState --value)" = inactive
    test "$(systemctl --user show rigctld -p Result --value)" = success
    test ! -e "$XDG_RUNTIME_DIR/rigctl/rigctld.sock"
    rm -- "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/rigctld.service" \
        "$HOME/.local/bin/rigctld" "$HOME/.local/bin/rigctl"
    systemctl --user daemon-reload
)
systemctl --user reset-failed rigctld.service
```

`reset-failed` may report that the unit is no longer loaded; that is harmless.
Leave unrelated drop-ins, configuration, profiles, state, runtime directories and
journals alone. No journal deletion is needed. Reinspect `FragmentPath` in case
another installation becomes visible after removal.

## Procedure checking

The blocks above are checked as shell text, not executed as a live installation:
`bash -n` validates every fenced block, and the refusal guards are exercised as
plain shell in a temporary HOME with each destination pre-created. That establishes
syntax and guard behavior only. The isolated service-plus-CLI smoke, its cleanup
checklist and any live-installation observations belong to the separate
[service verification procedure](../tests/systemd.md) and the
[completion evidence](../plans/foundation/completion-evidence.md).
