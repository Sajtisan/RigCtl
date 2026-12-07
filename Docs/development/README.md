# RigCtl developer guide

[Documentation index](../README.md)

## Purpose and current status

This guide is the starting point for building RigCtl, finding the right code, and
checking a change. Keeping these steps reproducible makes it easier to return to
the project or contribute without rediscovering its structure.

The current working tree includes the issue #4 daemon lifecycle and issue #5
shared error implementations, issue #6 XDG path resolution, and issue #7
global/mouse structural parsing, plus issue #8 intentional safe replacement,
issue #9 tracing/journald logging, and the issue #10 initial development user service.
That describes local code, not a released or merged version. The workspace,
protocol types, transport components, and daemon lifecycle exist. Full command
parsing beyond the initial CLI, state persistence,
hardware backends, and release packaging are unfinished. The initial
[user-service guide](./systemd.md) covers development installation and operation.

The accepted [Foundation completion plan](../plans/foundation/README.md) and its
five work packages cover the production integration. F01–F05 are implemented in
the working tree; automated core gates pass, and the isolated service-plus-CLI
smoke passed on 2026-12-05 with full cleanup. See the
[completion evidence](../plans/foundation/completion-evidence.md).
See the [library contracts and compatibility notes](../design/ipc.md#issue-25-library-contracts).

## Development environment

- Use Linux; the initial target is NixOS.
- Install Rust and Cargo with support for Rust edition 2024 and Cargo resolver 3.
  The repository currently sets neither an explicit minimum Rust version nor a
  pinned toolchain file. Record a compatibility decision before introducing either.
- Have a working native linker and normal build tools for your Rust installation.
- Use a normal user account with a writable temporary directory and permission to
  create Unix sockets. Root is not required.
- Cargo needs dependency registry access on the first build unless dependencies
  are already cached. Hardware services are not needed for Foundation work.

From the repository root, inspect the toolchain and build using the workspace's
lockfile, including any local changes under review:

```bash
rustc --version
cargo --version
cargo check --workspace --locked
cargo build --workspace --locked
```

`--locked` prevents Cargo from changing dependency resolution. If a change
intentionally adds a dependency or feature requiring lockfile updates, regenerate
the lockfile as part of that change and review the resulting diff.

## Run the current daemon

In a desktop session with `XDG_RUNTIME_DIR` set:

```bash
cargo run -p rigctld
```

The daemon binds `$XDG_RUNTIME_DIR/rigctl/rigctld.sock` and waits. Press Ctrl+C to
send SIGINT and shut it down. Sending SIGTERM directly to the daemon has the same
orderly cleanup behavior. Exit status `0` means successful shutdown; failures are
printed to stderr and return `1`.

For an isolated run without using the session's RigCtl socket:

```bash
rigctl_dev_runtime=$(mktemp -d /tmp/rigctl-dev.XXXXXX)
XDG_RUNTIME_DIR="$rigctl_dev_runtime" cargo run -p rigctld
```

After shutdown, the socket is gone but the temporary base and `rigctl/` directory
remain. Inspect them if needed; this example does not automatically delete them.
The temporary override applies to that command only.

The listener accepts bounded IPC requests and dispatches read-only `system.status`.
A socket file alone does not establish readiness. With the daemon running, use
the same `XDG_RUNTIME_DIR` in another terminal:

```bash
cargo run -p rigctl -- status
cargo run -p rigctl -- status --json
cargo run -p rigctl -- --json status
cargo run -p rigctl -- version
cargo run -p rigctl -- version --json
cargo run -p rigctl -- --help
cargo run -p rigctl -- --version
```

`--json` and `--verbose` are global flags accepted before or after a command.
Help and `--version` remain text even with `--json`; `version --json` is
machine-readable. Invoking `rigctl` without a command is a usage error (exit `2`). Local version/help
do not need a daemon. Status uses the bounded standard-XDG client without retries
or starting a daemon; it does not open configuration/profile files or access
hardware. The daemon loads a read-only startup configuration snapshot: with no
configuration it reports `defaults`; with a valid document it reports `loaded`
and structural mouse-reference diagnostics; unusable documents report `degraded`
while the daemon stays queryable. Restart observes edits.
Human status shows a degraded error when reported and treats unknown states as
unknown. JSON preserves the validated original result, including additive fields.
Verbose output is controlled stderr diagnostics only; the CLI does not use journald.
Verbose diagnostics are plain text in both output modes. With `--json --verbose`,
an operation failure ends with the unchanged JSON error object on its own line.
Without `--verbose`, a JSON failure emits only that error object.

The reusable `rigctl::output` path writes successful data directly to stdout,
errors to stderr, and maps success to `0`, operation failures to `1`, CLI usage
failures to `2`, and `daemon_unavailable` to `3`. A daemon's `invalid_request` is
an operation failure (`1`), not a local CLI usage failure. Output write/flush
failures return `1` in the executable. Transport-to-public conversions never
copy raw source diagnostics into messages or details. See the
[error reference](../design/ipc.md#errors-and-client-output) for the mapping policy.

## Find the right code

| Area | Location and responsibility |
| --- | --- |
| CLI executable | [rigctl main](../../crates/rigctl/src/main.rs); status, local version/help, global flags and usage-error rendering |
| Client transport | [client.rs](../../crates/rigctl/src/client.rs); connecting, sending requests, receiving responses and events |
| Daemon executable | [rigctld main](../../crates/rigctld/src/main.rs); Tokio runtime and process exit handling |
| Daemon lifecycle | [app.rs](../../crates/rigctld/src/app.rs); startup stages, server ownership, and shutdown |
| Daemon paths | [paths.rs](../../crates/rigctld/src/paths.rs); configuration, profiles, state, runtime, and socket path construction |
| Server transport | [ipc directory](../../crates/rigctld/src/ipc); framing, decoding, listening, connections, and owned-socket cleanup |
| Shared contracts | [rigctl-ipc](../../crates/rigctl-ipc/src); message shapes and the public error object |
| Automated tests | [test guide](../tests/README.md); suite layout, commands, and coverage limits |
| Generated files | `target/`; Cargo binaries and build caches, excluded from Git |

The CLI and daemon both depend on `rigctl-ipc`. The shared crate contains data
contracts, not socket, configuration, or hardware behavior. Future subsystem
implementations belong inside `rigctld` initially. See the
[workspace architecture](../design/technical-stack.md#rust-workspace-structure).

Startup configuration loading is real: one read-only snapshot is built before the
listener accepts requests, and status publishes it without reopening files.
Persistent-state restoration and hardware initialization remain no-op placeholders.
When implementing one of those stages, introduce its error handling and owned
resources deliberately; a function name alone does not mean the integration exists.

## Daemon logging

`rigctld::run()` initializes `logging` before signal registration and other startup
stages. `Application::start`/`start_defaults` emit events through the caller's
subscriber without changing global logging state; library hosts install their own
subscriber. State and hardware startup hooks still do no work and emit no
successful initialization events; configuration loading emits one outcome event.
The IPC listener serves read-only `system.status`.

The default filter is INFO, including when `RUST_LOG` is absent or empty. Both
journald and stderr receive the same filtered events. Standard `EnvFilter` syntax
supports global and targeted verbosity:

```bash
RUST_LOG=debug cargo run -p rigctld
RUST_LOG=info,rigctld::app=trace cargo run -p rigctld
RUST_LOG=warn,rigctld::app=debug cargo run -p rigctld
```

A target-only filter retains INFO for unmatched modules. Invalid or non-Unicode
`RUST_LOG` produces a fixed stderr warning and falls back to INFO for the entire
filter; its supplied value/parser error is never printed. `RUST_LOG=off` disables
events, but bootstrap warnings and the existing final executable error report
remain on stderr. Daemon stdout remains empty; CLI results are unchanged.

Journald is the canonical destination. If its socket cannot be opened/probed,
startup warns directly on stderr and continues with filtered stderr logging.
`tracing-journald` 0.3.2 ignores send errors after initialization, so stderr is
always retained as an independent diagnostic copy. The initial user service forwards
stderr to the journal, so filtered events can appear as both native structured
entries and formatted stderr copies. See the
[service logging policy](./systemd.md#logging-policy) for the tradeoff. Delivery is
best effort; neither destination guarantees retention, and a broken stderr cannot be
repaired by the daemon. No logging failure is made fatal or changes a returned
operation error. An existing global subscriber is retained with an unconditional
stderr warning; that host subscriber then controls event destinations/filtering.

INFO records process startup, successful listener binding, shutdown beginning and
successful completion. DEBUG explains remaining placeholder state/hardware stages
and signal receipt. Configuration loading logs its outcome and, when degraded, the
failing document and controlled code. Failures record controlled operation/subsystem context and error classification,
without formatting arbitrary source errors or paths. Both shutdown-source and
cleanup failures are logged even though the former retains return precedence.
Drop cleanup remains best effort and warns on failure. Idle waiting has no loop logs.
There is no protocol capture; future raw traffic must require explicitly enabled
TRACE and exclude credentials, pairing material, keys, full configuration, unnecessary
identifiers, and unrelated traffic even then. No log files/directories, rotation,
telemetry, uploads, or hardware backends are added.

For the installed development user service named `rigctld`, use:

```bash
journalctl --user -u rigctld
journalctl --user -u rigctld -f
```

Install the [development unit](./systemd.md) before using unit selectors.
For direct terminal runs, use stderr or
`journalctl -t rigctld` (add `-f` to follow; journal permissions apply).
Native journal fields include `SYSLOG_IDENTIFIER=rigctld`, `TARGET`, `PRIORITY`,
and prefixed event fields such as `F_OPERATION`, `F_SUBSYSTEM`, `F_BACKEND`, and
`F_ERROR_CODE`; `journalctl -o json -t rigctld` exposes them. Service association
comes from the launching unit, not the syslog identifier. Final unit environment,
restart policy, hardening, and release packaging remain separate work.

See [D013](./decisions.md#d013-nonfatal-journal-integration-with-stderr-diagnostics)
and the [logging test inventory](../tests/logging.md).

## XDG path resolution

`rigctld::paths::RigCtlPaths::from_environment()` captures the relevant environment.
`from_env(get)` accepts an injected lookup for deterministic tests. Each accessor
resolves its own required base, so socket startup does not require `HOME`, a
configuration root, or a state root. There is no eager all-paths success requirement.

| Accessor | Location |
| --- | --- |
| `config_dir()` | `$XDG_CONFIG_HOME/rigctl`, default `$HOME/.config/rigctl` |
| `config_file()` | `config.toml` beneath the configuration root |
| `profile_dir(ProfileKind::{Mouse, Keyboard, Audio})` | `profiles/{mouse,keyboard,audio}` beneath the configuration root |
| `state_dir()` | `$XDG_STATE_HOME/rigctl`, default `$HOME/.local/state/rigctl` |
| `runtime_dir()` | `$XDG_RUNTIME_DIR/rigctl` |
| `socket_path()` | `rigctld.sock` beneath the runtime root |
| `socket_path_in(runtime_dir)` | Socket beneath an explicitly supplied RigCtl runtime directory |

The [XDG specification](https://specifications.freedesktop.org/basedir/latest/)
requires absolute bases. Unset, empty, or relative configuration/state values use
the fallback; `HOME` must then be nonempty and absolute. Absolute XDG overrides
work without `HOME`. Tildes are not expanded. Unix paths retain non-UTF-8 bytes.
An unset, empty, or relative runtime base fails rather than falling back to the
working directory or a persistent directory. Requiring runtime environment
preserves the existing lifecycle contract; a replacement runtime policy is deferred.

Unresolvable required bases return shared `RigCtlError` with `internal_error`, a
controlled message identifying the required variable, and no environment values.
The existing I/O listener API adapts runtime resolution failure into a local I/O
error; the lifecycle boundary retains its existing public `internal_error` mapping.
Filesystem permission and bind errors still follow the existing lifecycle mappings.
The client only resolves its connection endpoint, rejects unusable runtime bases
as `daemon_unavailable`, and has no configuration/state path access.

Resolution performs no filesystem reads, writes, directory creation, permission
changes, canonicalization, or existence checks. A resolved path is not a promise
that it exists or is accessible; the eventual file operation must handle that.
`profile_file(kind, &ProfileName)` constructs a `.toml` filename from a validated
stem. `ProfileName::parse` accepts only lowercase ASCII letters, digits, and
hyphens, with alphanumeric ends; invalid names return shared `invalid_profile`
without echoing input. Internal repeated hyphens are allowed by the character
contract. Different subsystem directories provide separate namespaces. These
helpers perform no I/O. No cache/data directory, state schema, or persistence is added.

`IpcServer` still owns runtime-directory creation, mode `0700`, socket binding,
mode `0600`, listener lifetime, and socket cleanup. Explicit `Application::start`
and `IpcServer::bind` runtime injection remains available with its original meaning.
The session runtime base's ownership, mode, filesystem capabilities, and lifetime
are supplied by the session; resolution does not inspect or repair that base.

## Configuration parsing

`rigctld::config::parse_config(source)` and
`parse_mouse_profile(filename, source)` perform structural validation in memory.
`read_config(&paths)` and `read_mouse_profile(&paths, &name)` read only locations
constructed by `RigCtlPaths`. The profile parser takes a single `.toml` filename,
not an arbitrary path; its stem supplies identity. Neither parser writes files.

The [schema reference](../design/technical-stack.md#global-configuration) defines
optional global tables/references and the required mouse integer fields. Reading
an absent file fails rather than creating it. Default references are validated
as names but are not eagerly loaded or checked for existence. Missing tables and
references mean no configured default. Startup loads these rules read-only into one
snapshot; semantic checks and hardware checks remain separate future work.

Document failures return the shared `RigCtlError`: `invalid_value` for global
configuration, `invalid_profile` for mouse documents/filenames. Read failures use
these same codes except permission failures (`permission_denied`) and timeouts
(`timeout`). Invalid UTF-8 is a document failure. Details identify a controlled
`document`, `reason`, and known `field`/containing table; unknown key names, raw
TOML diagnostics, source values, and filesystem paths are never copied into public
errors. Version validation precedes field checks after TOML syntax parsing.

Keyboard profile operations and Crusher ANC 2 control remain disabled pending
device mapping. PipeWire EQ is separate: `audio` paths and `audio.default_profile`
refer to EQ, not Crusher noise control. EQ parsing remains deferred because the
current schema is conceptual, not because of the decision to disable Crusher
control. Existing keyboard/EQ paths and references remain extension points; there
are no parsers/loaders for either kind, including version-only envelopes. Reading
these references does not open or apply files. No hardware connections are added.

Issue #7's foundation covers strict global/mouse parsing and shared name/path
rules. The deferred EQ parser is separate future work, not a completion blocker.
A [PipeWire EQ prototype](../design/project-plan.md#future-work--separate-pipewire-eq-prototype)
will establish the mechanism and schema before its parser and integration are
implemented. No EQ fields, defaults, or filter limits are defined here.

## Intentional configuration replacement

`rigctld::persistence::replace_config(&paths, source)` and
`replace_mouse_profile(&paths, &name, source)` are synchronous library operations
for an explicit whole-document update. `source` is the complete serialized TOML
string supplied by the caller. Each operation uses the existing strict schema
parser before resolving its canonical target and preparing owned replacement
bytes. This avoids a second serialization/schema implementation or dependency.
The supplied bytes are retained, but future formatting/comment preservation is
not a contract. There is no keyboard/EQ writer until those schemas exist.

The shared private storage sequence creates an exclusive, randomly named
`.rigctl-*.tmp` file in the target's parent directory, writes all bytes, explicitly
flushes, calls `File::sync_all`, and closes through a checked Linux `close(2)` call.
Only success through close permits `rename` to the target. `File` ownership is
transferred exactly once; close is never retried, including on EINTR, because Linux
may already have released and reused the descriptor. The `TempPath` guard attempts
unlink on every failure. Successful rename disarms cleanup. Cleanup failures do
not replace the primary error; a crash, forced termination, or failed unlink can
leave a private temporary file. Its dot prefix and `.tmp` suffix exclude it from
both validated profile filenames and ordinary `.toml` discovery.

Parent directories must already exist. These APIs neither create nor change
permissions of directories. Replacement uses a new inode with creation mode
`0600` (a restrictive umask can reduce it), following the private-file convention
used for the daemon socket. Previous file permissions, owner, ACLs, extended
attributes, and inode identity are not copied; ownership follows normal file
creation by the daemon user. Hardlinks and already-open readers retain the old
inode. A final-component symlink is replaced as a directory entry, without writing
to its referent; a directory at the target causes rename to fail. Missing targets
can be created intentionally. Parent path symlinks are followed by normal path
resolution. The caller must supply directories controlled by the user: this is
not a defense against hostile concurrent directory replacement. No locking or
compare-and-swap is implemented; concurrent successful writers are last-writer-wins.

On a local Linux filesystem supporting atomic rename, readers opening the target
see either the complete old file or the complete replacement. Validation,
creation, write, flush/sync, close, and failed rename leave the old target intact;
no operation opens it for truncation. This is **atomic replacement**, not a promise
of **durability after power loss**. Syncing the temporary file checks pending file
I/O errors, but the containing directory is not synced after rename. A successful
return does not guarantee the new directory entry survives a crash/power loss.
There are no multi-file transactions, backups, or rollback. Network filesystems
with ambiguous rename outcomes (for example after server failure) are outside
this local-filesystem guarantee. Stronger durability and concurrent-directory
security require a separate contract.

Schema/path errors retain their existing shared behavior. Persistence errors use
`permission_denied`, `timeout`, or otherwise `internal_error`, with controlled
`document` and `operation` details (`create_temporary`, `write`, `flush`, `close`,
`rename`). Raw OS diagnostics, source data, and paths are not exposed. `flush`
includes synchronization errors. `libc` is direct solely for checked close;
`tempfile` is promoted from the existing test dependency for exclusive creation
and cleanup. No locked package versions or package set changed.

Nothing invokes these APIs from reads, default application, startup, CLI, or IPC.
A version mismatch remains an error and never triggers migration or rewriting.
Callers must invoke replacement only for an intentional mutation; no dirty tracking
or automatic identical-content suppression is introduced. See [D012](./decisions.md#d012-intentional-validated-file-replacement)
and the [persistence test inventory](../tests/config.md#safe-replacement-issue-8).

## Validate and review a change

```bash
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all --check
python3 scripts/check_links.py
git diff --check
git status --short
```

The workspace selection is required: the `cli_process` suite resolves `rigctl`
as the sibling of the built daemon binary, so a per-crate test run fails on a
clean checkout. `scripts/check_links.py` verifies local Markdown links and
heading anchors repository-wide and reports external URLs without fetching
them.

Continuous integration runs these same checks on every pull request and push to
`main` (`.github/workflows/ci.yml`): Linux runner, read-only permissions, no
secrets, and a bounded job timeout. CI is not a substitute for the checks that
need a real host: the ignored journal probe stays ignored there and remains the
separate opt-in check described in
[Logging](../tests/logging.md#separate-real-journal-check), and the isolated
service smoke remains a manually executed, separately recorded procedure.

Use `cargo fmt --all` when intentionally formatting changed Rust code. Consult
the [suite guide](../tests/README.md) for focused test commands and sandbox/socket
requirements. Behavioral changes should have tests that exercise their observable
contract, including relevant failure paths.

Review both tracked and new files before committing; `git diff` alone omits the
contents of untracked files. Update the appropriate reference document and the
[decision log](./decisions.md) when a significant choice changes.
Committing and publishing are separate actions from implementation and validation.

## Where documentation belongs

| Information | Home |
| --- | --- |
| Product scope and direction | [Project Plan](../design/project-plan.md) |
| Architecture, ownership, and selected technology | [Technical Stack](../design/technical-stack.md) |
| Wire protocol and future method contracts | [IPC reference](../design/ipc.md) |
| Reasons and tradeoffs behind significant decisions | [Development Decisions](./decisions.md) |
| Experiments, evidence, and unverified device behavior | [Hardware research](../hardware/README.md) |
| Symptoms, diagnosis, and recovery | [Troubleshooting](./troubleshooting.md) |

## Sections to grow as implementation progresses

These are documentation work items, not implemented features:

- **Subsystem development:** Add backend setup, interface boundaries, mocks, and
  hardware validation procedures when the first backend is introduced.
- **Configuration development:** F04 (#28) integrates the global/mouse schemas at
  startup as a read-only snapshot. Add further subsystem schemas and mutations only
  with their owning work.
- **Service development:** The service guide covers both binaries, installation,
  lifecycle commands, updates and removal; F05 adds the isolated service-plus-CLI
  procedure and completion evidence.
- **Dependency and toolchain policy:** Record a minimum toolchain and dependency
  update procedure when chosen; no version is selected by this skeleton.
- **Packaging and release checks:** Link the future package build, installation,
  upgrade, and release-validation procedures once they are reproducible.
