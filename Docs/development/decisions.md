# RigCtl — Development Decisions

This document records significant development choices and why they were made.
The [Project Plan](../design/project-plan.md) describes the intended product;
the [Technical Stack](../design/technical-stack.md) describes its architecture and
contracts. This log preserves the reasoning behind those choices and later changes.

An **accepted** decision is a chosen direction, not evidence that its implementation
has been committed, merged, or released. Consult the linked issue and Git history
for implementation status.

**Implementation correction (2026-11-29):** PR #15 and its original branch
committed the lifecycle documentation but omitted the corresponding Rust changes
and tests. Issue #4 was reopened, and the missing implementation is now supplied
in the working tree of the restored issue branch. D001–D007 remain the chosen
design; their original date does not establish when the code landed. Check the
Git diff and history before treating this correction as merged or released.

## Maintaining the log

- Add an entry when a change affects architecture, scope, public behavior,
  dependencies, resource ownership, or testing strategy. Routine fixes do not need
  an entry unless they reveal a new constraint or change an earlier decision.
- Use the next stable ID and record the date, status, context, decision, reasoning,
  consequences, and relevant issue or code links.
- Use **Proposed**, **Accepted**, or **Superseded** for decision status. Keep open
  questions in the separate section below until a choice is made.
- Preserve historical entries. If a decision changes, add a new entry and mark the
  old one superseded with a link to its replacement. Correct factual mistakes in
  place and identify substantive corrections.
- Update the Project Plan and Technical Stack when a decision changes the current
  design. The log explains the history; it does not replace those specifications.

## Existing architectural baseline

These choices already appear in the project documents. They are summarized here
for orientation; their original decision dates are not established by this log.
This is not a complete retrospective of every earlier development choice.

| Existing choice | Practical consequence | Source |
| --- | --- | --- |
| One user-level `rigctld`, with `rigctl` and a future Quickshell UI as clients | Hardware and application state belong to the daemon; systemd owns its process lifecycle | [Project architecture](../design/project-plan.md#architecture) |
| Three first-party crates: `rigctl`, `rigctld`, and `rigctl-ipc` | Both executables share data contracts; hardware and socket behavior stay outside the shared crate | [Workspace structure](../design/technical-stack.md#rust-workspace-structure) |
| Unix stream socket with versioned JSONL messages | CLI and future persistent clients share one local protocol | [IPC](../design/project-plan.md#ipc) |
| Daemon-owned TOML configuration and profiles, separate from persistent state | Clients request changes over IPC; defaults and last-applied state have distinct meanings | [Configuration](../design/project-plan.md#configuration) |
| Capability validation before hardware writes, with verification where supported | An invalid complete profile causes zero hardware writes; partial application remains failure | [Mouse hardware safety](../design/project-plan.md#mouse-hardware-safety) |
| Structured tracing to journald and one public error vocabulary | Diagnostic detail stays separate from the stable client-facing error contract | [Logging and errors](../design/project-plan.md#logging-diagnostics-and-shared-errors) |
| Mouse, keyboard, and audio are initial subsystems; fans and Quickshell come later | No plugin framework or privileged fan architecture is introduced into the foundation | [Project overview](../design/project-plan.md#overview) |

## Decision index

Entries D001–D007 were recorded on **2026-10-22** for
[#4 — Daemon startup skeleton](https://github.com/Sajtisan/RigCtl/issues/4).
Later entries identify their own scope.

| ID | Decision | Status |
| --- | --- | --- |
| [D001](#d001-library-owned-lifecycle) | Library-owned lifecycle with a thin executable | Accepted |
| [D002](#d002-bind-the-listener-without-request-dispatch) | Bind the listener without request dispatch | Accepted |
| [D003](#d003-explicit-stages-for-unfinished-components) | Explicit stages for unfinished components | Accepted |
| [D004](#d004-asynchronous-waiting-and-process-signals) | Asynchronous waiting and process signals | Accepted |
| [D005](#d005-inject-paths-and-shutdown-for-tests) | Inject paths and shutdown for tests | Accepted |
| [D006](#d006-own-and-clean-up-the-socket) | Own and clean up the socket | Accepted |
| [D007](#d007-report-lifecycle-failures-without-expanding-error-policy) | Report lifecycle failures without expanding error policy | Superseded by D009 |
| [D008](#d008-focused-reference-documents-and-research-records) | Focused reference documents and research records | Accepted |
| [D009](#d009-stable-error-data-and-owner-controlled-mappings) | Stable error data and owner-controlled mappings | Accepted |
| [D010](#d010-independent-daemon-owned-xdg-path-resolution) | Independent daemon-owned XDG path resolution | Accepted |
| [D011](#d011-strict-daemon-owned-structural-parsing) | Strict daemon-owned structural parsing | Accepted |
| [D012](#d012-intentional-validated-file-replacement) | Intentional validated file replacement | Accepted |
| [D013](#d013-nonfatal-journal-integration-with-stderr-diagnostics) | Nonfatal journal integration with stderr diagnostics | Accepted |
| [D014](#d014-minimal-development-user-service) | Minimal development user service | Accepted |
| [D015](#d015-test-owned-peers-and-focused-support-modules) | Test-owned peers and focused support modules | Accepted |
| [D016](#d016-foundation-completion-boundary-and-integration-contracts) | Foundation completion boundary and integration contracts | Accepted; F01–F05 implemented under D017–D021, automated gates passed, service smoke passed 2026-12-05 |
| [D017](#d017-foundation-ipc-library-safeguards) | Foundation IPC library safeguards | Accepted; implemented in working tree |
| [D018](#d018-cancellation-safe-daemon-lifecycle-supervision) | Cancellation-safe daemon lifecycle supervision | Accepted; implemented and automatically verified in working tree |
| [D019](#d019-initial-cli-and-workspace-process-evidence) | Initial CLI and workspace process evidence | Accepted; implemented and automatically verified in working tree |
| [D020](#d020-read-only-startup-configuration-snapshot) | Read-only startup configuration snapshot | Accepted; implemented and automatically verified in working tree |
| [D021](#d021-foundation-completion-evidence-and-isolated-service-plus-cli-verification) | Foundation completion evidence and isolated service-plus-CLI verification | Accepted; implemented and verified in working tree |

## D001 Library-owned lifecycle

**Recorded:** 2026-10-22 · **Status:** Accepted · **Scope:** Issue #4

**Context:** The daemon previously printed its name and exited. The existing IPC
transport needed an application that could own it for the lifetime of the process.

**Decision:** Keep executable bootstrap and exit-code handling in `main.rs`.
Place startup, runtime ownership, and shutdown in the library's `app.rs`.
`Application` owns the IPC server; the public `run()` function connects the
application to process shutdown signals.

**Reasoning:** Lifecycle behavior can be exercised directly in tests without
launching the production executable for every scenario. Future configuration and
subsystem resources have a clear owner in the same daemon process.

**Consequences:** `run()` is now asynchronous and returns `io::Result<()>`.
The binary supplies the Tokio runtime and translates the result into a process
exit status. No additional daemon or crate is introduced.

**References:** [Application](../../crates/rigctld/src/app.rs),
[executable entry point](../../crates/rigctld/src/main.rs).

## D002 Bind the listener without request dispatch

**Recorded:** 2026-10-22 · **Status:** Accepted · **Scope:** Issue #4

**Context:** We considered three scopes: binding only; accepting requests and
returning protocol errors; or adding a successful status method. Issue #4 specifies
the startup lifecycle and resource ownership, but does not explicitly require a
request-processing loop or a new method.

**Decision:** Reuse the existing transport to bind and retain the listener. Do not
accept or dispatch requests in this lifecycle implementation, and do not add a
status API.

**Reasoning:** This follows the agreed issue boundary and avoids defining new API
behavior before its state and subsystem models exist.

**Consequences:** A socket existing means the listener is bound; it does not mean
the daemon can serve commands yet. A client may connect through the operating
system's backlog but receives no response. Request dispatch requires follow-up
work. During this review, no dedicated dispatch issue existed in the inspected
backlog; this log does not assume one has subsequently been created.

**References:** [Issue #4](https://github.com/Sajtisan/RigCtl/issues/4),
[#3 transport scope](https://github.com/Sajtisan/RigCtl/issues/3).

## D003 Explicit stages for unfinished components

**Recorded:** 2026-10-22 · **Status:** Accepted · **Scope:** Issue #4

**Context:** The lifecycle needs places for components whose actual implementations
belong to separate issues.

**Decision:** Call these stages in order: application initialization, logging,
configuration loading, persistent-state restoration, independent mouse/keyboard/
audio initialization, then IPC binding. Until their implementations exist, the
first stages are documented functions that perform no work.

**Reasoning:** Startup order and responsibility are visible without prematurely
implementing configuration, logging, or hardware protocols. Separate subsystem
entry points allow later initialization to remain independently organized.

**Consequences:** Names such as `load_configuration()` describe integration points,
not completed features. They currently read and write nothing, and startup requires
no physical hardware. These stages must become fallible and own their resources
when real implementations are added. No generic plugin or lifecycle framework is
introduced. Their source-code order does not decide which subsystem is developed
first.

**References:** [Startup stages](../../crates/rigctld/src/app.rs),
[configuration parsing #7](https://github.com/Sajtisan/RigCtl/issues/7),
[logging #9](https://github.com/Sajtisan/RigCtl/issues/9).

## D004 Asynchronous waiting and process signals

**Recorded:** 2026-10-22 · **Status:** Accepted · **Scope:** Issue #4

**Context:** The daemon should stay alive with little idle work and shut down both
from a terminal and when a future user service stops it.

**Decision:** Use a Tokio runtime with one execution thread for the binary. Register
SIGINT and SIGTERM handlers before binding the socket, then asynchronously wait
for either signal. Enable Tokio's signal feature rather than adding a separate
application-level signal library.

**Reasoning:** Ctrl+C sends SIGINT; service managers normally use SIGTERM to stop
processes. Registering first avoids exposing the listener before these shutdown
handlers exist. Asynchronous waiting requires no periodic polling loop, and the
skeleton does not need a pool of worker threads.

**Consequences:** Tokio adds its `signal-hook-registry` dependency to `Cargo.lock`.
Future blocking backend work must be kept off the runtime thread, or the runtime
choice revisited. SIGKILL cannot run cleanup; this implementation does not provide
automatic crash recovery.

**References:** [Signal handling](../../crates/rigctld/src/app.rs),
[runtime entry point](../../crates/rigctld/src/main.rs),
[daemon dependencies](../../crates/rigctld/Cargo.toml).

## D005 Inject paths and shutdown for tests

**Recorded:** 2026-10-22 · **Status:** Accepted · **Scope:** Issue #4

**Context:** Most lifecycle tests should not depend on the developer's session,
configuration, hardware, or process-wide signal handlers.

**Decision:** Provide `Application::start(runtime_dir)` and
`Application::run_until(shutdown)`. The explicit path identifies the RigCtl runtime
directory itself. The shutdown future returns `io::Result<()>`; tests can complete
it deterministically. Production uses `start_defaults()` and real Unix signals.

**Reasoning:** Temporary directories and injected shutdown isolate application
tests without mutating process-wide environment variables. A small set of child
process tests verifies the real executable, signals, stderr, and exit codes.

**Consequences:** Application tests use real temporary Unix sockets but no hardware.
Process tests set XDG variables only for their child process and use bounded waits.
Tokio's timing feature is enabled for tests. Socket tests need an execution
environment that permits Unix socket operations.

**References:** [Lifecycle tests](../../crates/rigctld/tests/app_lifecycle.rs),
[process tests](../../crates/rigctld/tests/daemon_process.rs).

## D006 Own and clean up the socket

**Recorded:** 2026-10-22 · **Status:** Accepted · **Scope:** Issue #4

**Context:** Closing a Unix listener does not remove its filesystem pathname. A
leftover socket can prevent the next startup. Blindly deleting the pathname could
also remove a replacement object belonging to another instance.

**Decision:** Record the socket's filesystem device and inode after binding.
Explicit shutdown closes the listener, then checks the pathname with
`symlink_metadata` and removes it only if it is still a socket with that identity.
Successful cleanup disarms the ownership guard. Dropping the server also attempts
cleanup, but cannot report its errors. Retain the runtime directory.

**Reasoning:** The process should release the endpoint it created while preserving
replacement files, symlinks, and sockets. The ownership guard also covers task
cancellation, ordinary drops, and failure while setting socket permissions after
the guard has been created.

**Consequences:** An already-removed socket counts as cleaned up. Explicit cleanup
errors are returned; cleanup in `Drop` is best effort. Startup never automatically
deletes an occupied path, including a potentially stale socket. Device/inode checks
reduce accidental deletion but do not make the separate metadata check and unlink
atomic against concurrent filesystem changes. Stale-socket recovery and stronger
concurrent-path handling require separate design if needed.

**References:** [Socket ownership and shutdown](../../crates/rigctld/src/ipc/server.rs),
[cleanup and replacement tests](../../crates/rigctld/tests/app_lifecycle.rs).

## D007 Report lifecycle failures without expanding error policy

**Recorded:** 2026-10-22 · **Status:** Superseded by [D009](#d009-stable-error-data-and-owner-controlled-mappings) · **Scope:** Issue #4

**Context:** Startup and shutdown failures must reach the caller, while the complete
shared error policy belongs to issue #5.

**Decision:** Return internal `io::Result` values with operation context. The binary
prints a concise error to stderr and exits with status `1` on failure; orderly
shutdown returns `0`. It emits no success text to stdout. Reuse existing XDG runtime
resolution and report missing environment variables or bind failures.

**Reasoning:** This meets the lifecycle issue's failure-reporting requirement
without establishing competing public error codes or prematurely implementing the
CLI's error-rendering policy.

**Consequences:** The current skeleton is quiet and has no tracing subscriber yet.
Cleanup still runs when the injected shutdown future fails. If both shutdown and
cleanup fail, the shutdown error takes precedence in the returned result. Typed
public error mappings and structured daemon diagnostics remain separate work.

**References:** [Application error propagation](../../crates/rigctld/src/app.rs),
[process exit handling](../../crates/rigctld/src/main.rs),
[shared errors #5](https://github.com/Sajtisan/RigCtl/issues/5).

## D008 Focused reference documents and research records

**Recorded:** 2026-10-22 · **Status:** Accepted · **Scope:** Documentation organization

**Context:** Returning to the project requires setup instructions, a usable IPC
reference, research history, and diagnostic procedures. Some of those areas have
no implementation or experimental findings yet.

**Decision:** Add focused developer, IPC, hardware research, and troubleshooting
documents. Move the detailed IPC specification out of the Technical Stack into
its dedicated reference, retaining an overview and link. Give unfinished sections
a purpose, open questions, and an evidence/template structure instead of inventing
results. Link all guides from the README.

**Reasoning:** One detailed wire reference reduces specification drift. Separating
confirmed observations from hypotheses prevents planned hardware capabilities from
being mistaken for measured support. Purposeful skeletons show where later work
belongs without claiming that the feature exists.

**Consequences:** Future protocol changes belong in the IPC reference as well as
the relevant types and tests. Hardware findings remain research until supported
by evidence and adopted into the design. These documentation changes select no
subsystem priority, protocol method schema, hardware value range, or backend
mechanism. Existing technical sections outside the extracted IPC specification
remain authoritative for their topics.

**References:** [Developer guide](./README.md),
[IPC reference](../design/ipc.md), [hardware research](../hardware/README.md),
[troubleshooting](./troubleshooting.md).

## D009 Stable error data and owner-controlled mappings

**Recorded:** 2026-11-29 · **Status:** Accepted · **Scope:** Issue #5

**Context:** Protocol v1 already carries string-valued errors. A closed enum would
reject future codes and change the existing Rust field/constructor contract.
Transport errors also contain implementation details unsuitable for public output.

**Decision:** Add named constants for the documented vocabulary in `rigctl-ipc`,
retaining `RigCtlError` and existing Serde behavior (including null details as
absence on input). Keep explicit safe conversions in client/server transport and
daemon application code. Do not introduce a blanket `From<io::Error>` in the
shared crate: a missing socket and a missing internal file mean different things.
The executable-facing daemon `run()` returns shared errors; lower-level lifecycle
operations retain local I/O diagnostics. This extends D001 and supersedes D007's
plain executable diagnostics; daemon failures still exit `1`.

**Reasoning:** String constants stabilize known vocabulary without restricting
forward compatibility. Kind/variant-based mapping avoids leaking raw source text.
Typed request framing errors retain permission/timeout semantics previously lost
by stringification. JSON output preserves public errors and optional details;
human output uses only their concise message. Future backends must supply safe
context deliberately rather than passing raw diagnostics to constructors.

**Consequences:** CLI presentation and exits live in `rigctl::output`, with usage
classified independently from operation failures. Only `--json` handling and usage
rejection are wired into the placeholder executable; no commands, request loop,
hardware abstraction, logging, retry or timeout policy is added. Full CLI parsing
with clap remains deferred. Tests cover the reusable operation path and client
transport without claiming working production commands. Local `Display`/`Debug`
errors remain diagnostic APIs and must not be used directly for public replies.

**References:** [Issue #5](https://github.com/Sajtisan/RigCtl/issues/5),
[shared error data](../../crates/rigctl-ipc/src/error.rs),
[CLI output](../../crates/rigctl/src/output.rs),
[mapping reference](../design/ipc.md#errors-and-client-output).

## D010 Independent daemon-owned XDG path resolution

**Recorded:** 2026-11-29 · **Status:** Accepted · **Scope:** Issue #6

**Context:** Configuration, profiles, persistent state, and the existing socket
need a stable layout without making socket startup depend on unrelated bases.
The shared crate owns wire contracts, while the CLI may locate only its endpoint.

**Decision:** Keep `RigCtlPaths` and `ProfileKind` in `rigctld`. Snapshot environment
values with an injectable lookup, then resolve each location independently. Use
absolute XDG overrides; ignore empty/relative configuration/state values and use
absolute `HOME` for the documented defaults. Preserve Unix path bytes. Return
shared `internal_error` for unresolved required bases without exposing values.
Keep the listener's I/O API and public lifecycle mapping unchanged via a narrow
runtime-error adapter. Keep endpoint-only runtime validation in the client.

**Reasoning:** Lazy, independent resolution avoids an all-or-nothing environment
requirement. Named accessors distinguish location responsibilities without adding
storage or parsing. A profile-kind enum limits directories to the three required
subsystems without introducing profile-name rules or arbitrary path fragments.

**Consequences:** Resolution is lexical, with no filesystem I/O. Listener ownership,
permissions, shutdown, cleanup, and explicit runtime injection remain unchanged.
No dependency or IPC contract changes. Missing/empty/relative `XDG_RUNTIME_DIR`
remains an error: although XDG recommends a replacement runtime directory and
warning when unset, selecting and securing that replacement is deferred to preserve
the existing session-runtime contract and issue scope. Base directory security and
lifetime remain the session's responsibility; file-operation errors remain the
consumer's responsibility. Configuration parsing, profile filenames/mutation,
state schemas, and cache/data directories are outside this decision.

**References:** [Issue #6](https://github.com/Sajtisan/RigCtl/issues/6),
[XDG specification 0.8](https://specifications.freedesktop.org/basedir/latest/),
[path API and semantics](./README.md#xdg-path-resolution),
[path tests](../tests/paths.md).

## D011 Strict daemon-owned structural parsing

**Recorded:** 2026-11-29 · **Status:** Accepted · **Scope:** Issue #7

**Context:** The global example was conceptual and subsystem payloads require
careful separation from unverified hardware details. Public errors must not expose
raw TOML diagnostics or filesystem paths.

**Decision:** With explicit user approval, global v1 requires integer version `1`
and accepts optional subsystem tables containing only optional `default_profile`
strings. Absence means no configured default. Mouse profiles require integer
`dpi` and `polling_rate`, with no defaults or invented capability bounds. Validate
filename stems once with `ProfileName`; `RigCtlPaths` constructs filenames. Keep
parsing and read-only loaders in `rigctld`, independent of startup and transport.

**Reasoning:** Explicit field checks on parsed TOML tables allow strict types,
missing/unknown-field rejection, and controlled known-field diagnostics without
copying parser messages or arbitrary keys. Version checks precede structure.
`toml` 0.8 with only its parse feature adds one direct dependency and eight locked
packages; no existing package versions change. Serialization is unnecessary.

**Consequences:** Global failures use `invalid_value`; profile failures use
`invalid_profile`; permission/timeout read failures retain their shared codes.
There is no reference-existence scan, file creation, mutation, migration, state
schema, dispatch, or hardware write. Parsing does not authorize applying values.
By explicit user decision, keyboard profile operations and Crusher ANC 2 control
remain disabled until device mapping is complete. Crusher control is separate
from PipeWire EQ; `audio` profile paths and references belong to EQ. EQ is not
disabled by this choice, but its parser remains deferred because the documented
schema is conceptual. Keyboard/EQ `ProfileKind` paths, validated names, and
optional references remain extension points, without parsers/loaders (including
version-only envelopes). Global reads never open those files. No placeholder
hardware connection or operation is introduced.

**Scope clarification (2026-11-29):** Issue #7's foundation acceptance covers the
implemented global/mouse schemas and shared name/path infrastructure. Defining
and parsing the EQ schema is separate future work and does not block foundation
completion. Earlier chat handoffs describing EQ schema finalization as a blocker
are superseded by this clarification. A separate
[PipeWire EQ prototype](../design/project-plan.md#future-work--separate-pipewire-eq-prototype)
will establish the integration mechanism and schema before parser/integration
implementation. Keyboard and Crusher deferrals remain unchanged.

**References:** [Schema reference](../design/technical-stack.md#global-configuration),
[parser](../../crates/rigctld/src/config.rs), [tests](../tests/config.md).

## D012 Intentional validated file replacement

**Recorded:** 2026-11-29 · **Status:** Accepted · **Scope:** Issue #8

**Context:** D011 finalized global/mouse schemas, and #8 requires preserving the
previous document through failed writes without adding mutation commands or
startup persistence. Ordinary Rust file drop cannot report close errors.

**Decision:** Expose explicit daemon-library replacement operations taking complete
serialized TOML and canonical paths/validated names. Reuse strict parsers before
preparing owned bytes, then share exclusive same-directory `.rigctl-*.tmp`
creation, `write_all`, flush, `sync_all`, checked Linux close, and rename. Use
`tempfile` ownership for best-effort cleanup and a small private I/O seam for
controlled stage failures. Use direct `libc` only for ownership-consuming close;
never retry it on Linux. No new locked package versions are needed.

**Reasoning:** Complete-document input avoids a parallel schema/serialization
implementation. Reusing tempfile avoids inventing temporary-name collision and
cleanup machinery. Successful close must precede rename; file sync also exposes
pending I/O failures. Non-TOML names prevent orphaned temporary files becoming
profiles. A short linear storage sequence is reusable once future schemas exist.

**Consequences:** Parents must exist; directory creation/security policy is not
introduced. New files and replacement inodes use private `0600` creation mode
(subject to umask), consistent with the existing private-file convention. Prior
inode metadata is not preserved. Final symlinks are replaced, not followed;
hardlinks/open readers retain old content. Local Linux atomic rename is the
visibility boundary. No directory sync means no promise of power-loss durability.
No locks, hostile-directory protection, backup, multi-file transaction, or rollback
is added. Cleanup is best effort and preserves the primary failure. Persistence
errors map to existing shared codes with controlled document/operation context.
Reads, defaults, version checks, startup, and IPC contracts remain unchanged.
Keyboard/EQ writers await their schemas; persistent-state schemas remain deferred.

**References:** [Issue #8](https://github.com/Sajtisan/RigCtl/issues/8),
[full persistence contract](./README.md#intentional-configuration-replacement),
[implementation](../../crates/rigctld/src/persistence.rs),
[test inventory](../tests/config.md#safe-replacement-issue-8).

## D013 Nonfatal journal integration with stderr diagnostics

**Recorded:** 2026-11-29 · **Status:** Accepted · **Scope:** Issue #9

**Context:** Development/test environments may have no accessible journal.
`tracing-journald` 0.3.2 probes the journal socket when creating its layer but
ignores subsequent send failures. Making logging fatal would change the daemon's
availability contract; a journal-only subscriber could silently lose diagnostics.

**Decision:** Initialize process logging at the beginning of `run()`, before signal
registration. Combine `EnvFilter`, an optional native journal layer, and an always
active filtered stderr layer. INFO is the default, including empty filters;
invalid/non-Unicode filters warn without printing their value and fall back to INFO.
Journal setup failure warns directly on stderr and continues. Warnings bypass the
filter. Keep an existing global subscriber with a fixed warning instead of panicking
or replacing host policy. This updates D003's logging placeholder/order; all other
placeholder startup stages remain unimplemented. Direct Application users own their
subscriber rather than causing global initialization as a side effect.

**Reasoning:** Journal delivery remains native and structured, while stderr retains
diagnostics during both initial and later journal outages. Neither logging setup
nor filtered/missing events changes shared errors, exit codes, or socket ownership.
Only controlled context/classifications are emitted; raw error text and paths are
excluded even at TRACE. No capture is added; future raw traffic requires explicit
TRACE and sensitive-data protections. Bootstrap warning writes are best effort.

**Consequences:** Stderr forwarding by a future unit may duplicate journal entries;
service packaging must review that tradeoff. Both destinations can fail and neither
provides delivery/retention guarantees. No retry or availability policy is added.
Three direct daemon-only dependencies add twelve locked packages, with no existing
versions changed; unused default features (ANSI, log bridge, tracing attributes)
are disabled. Ordinary tests inject journal failure/use isolated subscribers, with
child-process global initialization tests. An ignored real-journal probe separately
checks native fields via journalctl. Unit association and `--user -u rigctld`/`-f`
inspection require a future installed service and are not claimed as packaged here.

**References:** [Issue #9](https://github.com/Sajtisan/RigCtl/issues/9),
[logging policy](./README.md#daemon-logging), [test inventory](../tests/logging.md),
[upstream journal implementation](https://docs.rs/tracing-journald/0.3.2/src/tracing_journald/lib.rs.html).

D014 below resolves the initial service forwarding/installation questions left
open by D013; its native logging and stderr contracts remain unchanged.

## D014 Minimal development user service

**Recorded:** 2026-11-30 · **Status:** Accepted · **Scope:** Issue #10

**Context:** D004/D006 already provide signal shutdown and owned-socket cleanup.
D013 retains stderr even with native journald, leaving forwarding to service work.
The user manager must find a binary without relying on the terminal's PATH.

**Decision:** Add `packaging/systemd/rigctld.service` as a user-only development
unit with `Type=exec`, quoted `%h/.local/bin/rigctld`, stdout/stderr journal
forwarding, and `WantedBy=default.target`. Install the release build manually at
that fixed home-relative path. Let systemd's default SIGTERM use existing cleanup;
add no stop helper, privilege mechanism, socket unit, CLI management, or readiness
protocol. Preserve D013's stderr mirror. Document the expected native/stream
duplicates rather than discarding bootstrap/fallback diagnostics.

**Reasoning:** Execution success catches a missing/unexecutable binary without
pretending that a process or bound listener can dispatch commands. A fixed path
avoids Cargo wrappers, checkout dependence, and manager PATH inheritance. Keeping
stderr retains diagnostics when native setup fails or later send errors are ignored;
under this unit both paths still ultimately rely on journald availability.

**Consequences:** Enablement is an explicit user choice. `default.target` follows
the user manager lifetime, shared across sessions and possibly extended by linger;
no graphical-session-specific binding is claimed. Manager defaults apply, including
no automatic restart and its default stop timeout. Crash/stale-socket recovery,
final restart/backoff/timeout, backend ordering, environment/filter overrides,
hardening, release binary location, and package-time enablement stay deferred.
Testing uses a unique runtime-only unit with an isolated runtime/binary, checks
runtime enablement without logout/reboot, and cleans only test-owned resources.
Existing Rust suites cover signal/ownership/filter contracts; no duplicate
configuration-mirroring Rust test is needed. Live service evidence is separate
from static validation and session-login verification.

**References:** [Issue #10](https://github.com/Sajtisan/RigCtl/issues/10),
[installation and policy](./systemd.md), [verification inventory](../tests/systemd.md),
[systemd service types](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html),
[unit install semantics](https://www.freedesktop.org/software/systemd/man/latest/systemd.unit.html).

## D015 Test-owned peers and focused support modules

**Recorded:** 2026-11-30 · **Status:** Accepted · **Scope:** Issue #11

**Context:** The clean baseline already passes 107 ordinary tests with one ignored
journal probe. Client response buffering/event ordering lacks public coverage;
transport waits and the isolated subscriber child can hang without local deadlines.

**Decision:** Retain the existing suites and placement. Exercise the public client
against controlled, temporary Unix peers, and connect the actual client and server
transport with a test-owned handler. Keep daemon async deadlines under its
`tests/support/` and the process guard in `test-support/process.rs`, reused by
daemon/CLI process tests and the isolated logging child. Use joined futures or
owned task sets, named test deadlines, temporary-file stream
captures, and child kill/reap guards. Keep wire fixtures local and literal.

**Reasoning:** Observable contract tests cover current production interfaces
without inventing request dispatch, commands, protocol negotiation, subscriptions,
a shared test crate or a speculative hardware framework. Helpers remove real
coordination/cleanup duplication rather than hiding assertions or growing counts.

**Consequences:** Seven ordinary tests are added (114 total); all prior scenarios
remain. Client dev dependencies reuse `tempfile` and Tokio timing; the daemon's
dev-only `rigctl` dependency checks both public transports. Lockfile package
versions and production dependencies remain unchanged. Five-second deadlines are
test coordination limits, not production timeout policy. Hardware mock guidance
requires concrete backend operations before introducing interfaces. Real journal,
service-manager and hardware checks remain separately invoked. Full daemon/CLI
operation, version policy and hardware behavior remain future work.

**References:** [Acceptance audit and helper conventions](../tests/foundations.md),
[client/transport contracts](../tests/ipc.md#client-contracts),
[test inventory](../tests/README.md).

## D016 Foundation completion boundary and integration contracts

**Recorded:** 2026-11-30 · **Status:** Accepted; F01–F05 implemented under D017–D021, automated gates passed, isolated service smoke passed 2026-12-05 · **Scope:** Finish v0.1 Foundation

**Context:** Original issues #1–#11 establish tested components, but the daemon
still binds without serving, the CLI remains a placeholder, and configuration is
not loaded at startup. Closing those issues does not complete the product's
Foundation milestone. The user authorized autonomous completion planning after
review of all existing documentation, without starting implementation.

**Decision:** Use five ordered work packages: F01 protocol/client safeguards,
F02 production dispatch and read-only `system.status`, F03 actual CLI commands,
F04 read-only startup configuration, and F05 integrated completion evidence.
The [completion plan](../plans/foundation/README.md) defines the exact boundary,
dependencies, issue drafts, acceptance gates and implementation workflow.
Detailed wire policy lives in the [IPC reference](../design/ipc.md#planned-foundation-ipc-contracts).

Select bounded connections, admitted requests, response/event buffers, frame/write/
handler/CLI deadlines, unambiguous ID recovery and duplicate/version validation.
Keep the original v1 envelopes, stable errors, privacy boundaries, standard socket,
user-level service and identity-aware cleanup. Unknown methods remain
`invalid_request`; event shapes are reserved without inventing subscription support.
Status reports actual implementation/research-disabled states, not invented device
presence. Local help/version never need a daemon. `--json` preserves requested
result objects and errors; no-command invocation becomes local usage failure.

Global configuration is optional only when genuinely absent: use documented absent
defaults in memory. Read/parse/path errors yield degraded diagnostic status rather
than preventing all inspection or silently applying defaults. Validate only a
configured mouse reference structurally; keyboard/EQ references remain inert.
Restart observes edits. No startup writes, live reload, hardware application,
empty state-file schema, fake active profile or automatic stale-socket deletion.

**Reasoning:** A real command flow is the smallest useful proof that components
work together. Explicit resource/error/startup rules prevent implementation agents
from selecting incompatible policies or reopening every schema question. Keeping
the diagnostic daemon available does not authorize future hardware operations on
invalid configuration. A missing active-state schema is deliberate until an actual
subsystem has successfully applied something meaningful to persist.

**Consequences:** D002's bind-only scope and D003's placeholder startup are extended
by a selected future plan, not retroactively described as implemented. F04 must
preserve D010's independent runtime availability and D011's strict explicit parsers;
optional startup absence is a distinct typed outcome. D012–D015 retain their storage,
logging, service and test contracts. F05 verifies actual executables, task shutdown,
read-only behavior, developer installation of both binaries and isolated service
evidence. Real login/logout remains a separate explicit session test. Hardware,
subscriptions/producers, active-state persistence and production packaging remain
owned by the milestones/triggers listed in the plan. No GitHub issues, commits,
services or implementation changes are created by this planning work.

**References:** [Source audit](../plans/foundation/source-audit.md),
[issue draft sequence](../plans/foundation/README.md#implementation-order),
[completion checklist](../plans/foundation/README.md#verification-and-completion-gate).

## D017 Foundation IPC library safeguards

**Recorded:** 2026-11-30 · **Status:** Accepted; implemented in working tree · **Scope:** Issue #25 / F01

**Decision:** Implement the F01 subset of D016 without changing its selected limits,
status fields or error vocabulary. Shared status structs and extensible state enums
remain data only. A data-only duplicate-preserving envelope representation supports
both boundary validators. Daemon request validation returns complete Request,
correlated v1 Reply or Close; socket/application owners apply these outcomes.
Legacy low-level request decoding remains available. Empty status params are checked
after the version decision; uninstalled-method dispatch belongs to F02.

The client owns four admitted IDs until replies are consumed, a bounded response
map, and a 16-event/1 MiB received-byte FIFO. Decode original response bytes after
root inspection to retain duplicate-field rejection inside public errors. Validate
status types while returning the original additive result object. An I/O future
owns both socket halves until success; cancellation/error drops them and prevents
reuse. Pre-write admission/serialization/size rejection never takes the stream.
Two-second connection and five-second complete transaction bounds never retry.
Manual pipelining remains caller-deadlined. Private resource-cap/timing seams and dev-only Tokio
test time support short, controlled tests.

**Compatibility:** Wire envelopes/public Serde constructors and existing method
signatures are preserved. Add `validate_request`, `read_validated_request`, typed
status structures and `transact_default`. `IpcClientError` gains explicit variants,
requiring external exhaustive matches to be updated. Unregistered/consumed local
receive IDs return `conflict` before I/O; this is an API clarification supporting
production admission, not permission to accept unsolicited peer replies. Old tests
now register requests. No dependency packages/lockfile changes; enable existing
Tokio `time` in the client and `test-util` only for tests.

**Consequences:** These libraries do not establish a running status API. Production
accept/task ownership, daemon admission/deadlines and dispatch remain #26; commands
remain #27; startup configuration remains #28. No settled D016 choice is reopened.
Normal verification uses isolated files/socket peers and never user data, journal,
services or hardware.

**References:** [Exact library policies](../design/ipc.md#issue-25-library-contracts),
[test inventory](../tests/ipc.md#issue-25-foundation-safeguards),
[F01 implementation](../plans/foundation/f01-protocol-and-client.md).

## D018 Cancellation-safe daemon lifecycle supervision

**Recorded:** 2026-12-02 · **Status:** Accepted; implemented and automatically verified in working tree · **Scope:** Issue #26 / F02 remediation

**Context:** F02's normal shutdown joins client work before removing the socket.
Direct cancellation of `Application::run_until` previously bypassed that sequence:
the socket guard could remove the pathname before accepted client tasks stopped.

**Decision:** Once `run_until` is polled, one lifecycle supervisor owns the
application, server, and bounded client-task tree through teardown. The caller
retains its shutdown future and sends its result through a one-shot channel.
Dropping the caller closes that channel and requests normal shutdown. The
supervisor stops acceptance, cancels clients, applies the one-second task drain,
aborts and joins remaining work, then performs identity-aware socket cleanup.
No cleanup task is created from `Drop`.

The supervisor captures the caller's current tracing subscriber when it is
spawned. Task-scoped subscribers therefore retain lifecycle and cleanup
diagnostics, including after caller cancellation, without installing a global
subscriber. This does not add dispatcher propagation to separately spawned
connection tasks.

**Consequences:** Awaiting `run_until` still waits for cleanup and reports errors;
the primary shutdown error retains precedence over cleanup failure. A polled
future's cancellation now requests asynchronous cleanup rather than promising
immediate pathname removal. Its supervisor handle may be detached, but the
supervisor retains ownership of its resources until bounded teardown completes.
The Tokio runtime must remain alive and driven for that work to finish.
An unpolled future creates no supervisor and releases its socket synchronously.
Runtime destruction, SIGKILL, and crashes retain best-effort drop semantics, not
graceful asynchronous teardown guarantees. Public method signatures and
borrowed/non-`Send` shutdown futures remain supported.

Controlled cancellation tests assert resource destruction before socket cleanup;
public lifecycle tests exercise direct future drop and same-path restart.
Focused and workspace checks pass; no service or hardware evidence is implied.

**References:** [Lifecycle implementation](../../crates/rigctld/src/app.rs),
[cancellation tests](../../crates/rigctld/src/ipc/cancellation_tests.rs),
[F02 plan and evidence](../plans/foundation/f02-serving-daemon.md).

## D019 Initial CLI and workspace process evidence

**Recorded:** 2026-12-03 · **Status:** Accepted; implemented and automatically verified in working tree · **Scope:** Issue #27 / F03

**Decision:** Keep Clap parsing, command dispatch, and human status presentation in
the executable's private `cli` module. The public client/output libraries retain
their existing APIs. Only `status` uses a current-thread Tokio runtime and the
existing bounded `transact_default` path; version/help are local. No daemon
management, configuration/profile access, retries, hardware logic, or CLI journald
subscriber is introduced.

Use Clap's builder API with only `std`, `help`, `usage`, and `error-context`
features. The lockfile adds Clap, its builder/lexer, and anstyle without changing
existing package versions. No minimum toolchain or toolchain pin is selected.

**Output policy:** JSON success retains the original validated result object,
including additive keys and unfamiliar state strings. Human status renders
unfamiliar states as unknown, displays configuration errors, and escapes control
characters in status text. Help and `--version` remain conventional text even
with `--json`. Usage errors use controlled messages rather than echoing arbitrary
arguments; non-UTF-8 user arguments are rejected before help can short-circuit.
Only an exact `--json` argument before `--` requests JSON usage errors.
Duplicate boolean flags and attached boolean values are usage errors.

Verbose diagnostics are controlled plain-text stderr lines in either mode.
With JSON and verbose together, an operation failure ends with the unchanged
JSON error object on its own line; without verbose, it is the only stderr output.
Existing exit categories and public daemon errors/details are preserved.

**Process evidence:** The real-pair suite is workspace-scoped. It obtains the
daemon from Cargo's package-local `CARGO_BIN_EXE_rigctld` and the CLI as the sibling
final executable. `cargo test --workspace --locked` selects both packages and
builds both actual binaries. A focused pair test requires first building `rigctl`
with the same target directory and profile. The test never searches PATH, invokes
Cargo internally, silently skips, or assumes a `target/debug` directory.
This is a native Linux test, not a claim of cross-target runner support.

The shared process guard keeps its five-second default and adds a caller-selected
watchdog duration. The stalled CLI test uses a longer outer guard so the real
five-second transaction deadline, rather than the watchdog, produces the failure.
Open/access observers and launch-command traps exercise test-owned side-effect
boundaries; they do not claim universal syscall tracing.

**References:** [CLI implementation](../../crates/rigctl/src/cli.rs),
[CLI process tests](../../crates/rigctl/tests/cli_process.rs),
[real-pair test](../../crates/rigctld/tests/cli_process.rs),
[F03 requirements](../plans/foundation/f03-working-cli.md).

## D020 Read-only startup configuration snapshot

**Recorded:** 2026-12-03 · **Status:** Accepted; implemented and automatically verified in working tree · **Scope:** Issue #28 / F04

**Decision:** The startup outcome is a closed sum type, `StartupConfiguration`,
whose variants mirror the public status states: `NotLoaded`, `Defaults`,
`Loaded(Config)` and `Degraded { config, error }`. `Application` owns exactly one
immutable instance built before the listener accepts requests; every
`system.status` reply publishes a view derived from it by exhaustive match, and
no query reopens a file. Restart observes edits.

Constructor ownership is explicit. Production uses `start_defaults`, which
resolves `RigCtlPaths::from_environment()` and loads; `start_with_paths` is the
fully injected equivalent for tests. The runtime-only `start(runtime_dir)`
constructor never reads HOME, config or state and reports `NotLoaded`, so
existing runtime-only tests cannot implicitly touch developer files. The
production binary reaches only the loading constructors.

A typed outcome, not string matching or an `exists()` precheck, classifies
results. Only a genuine `NotFound` opening the resolved global path means absent
configuration and yields in-memory `defaults` with populated `not_configured`
references (`name: null`). After a `NotFound` open, entry metadata inspection
distinguishes a dangling final symlink, which is degraded, from genuine absence.
Every other failure — unresolvable base, permission, read, invalid UTF-8, TOML,
schema, nonregular referent, oversized document — yields `degraded` with the
existing controlled public error codes and details; no new error codes are
introduced. When the global document itself is unusable, `profile_references`
is `null` because the configured names are unknowable, not `not_configured`.

Startup document reads are bounded to 1 MiB per global or mouse document,
excluding no bytes; exactly at the limit the document continues to parsing and
one byte over is a controlled document failure. This limit is equal to the IPC
frame limit but is a separate startup boundary. Opens are non-blocking so a FIFO
or special file cannot hang startup; the opened referent must be a regular
file, checked after open, so symlinks to regular files work. This is input
validation, not a defense against hostile concurrent directory replacement.

Only the configured mouse reference is read, and only structurally: a validated
profile is `structurally_valid`, never applied or device-verified. A
missing/invalid/unreadable mouse reference marks that reference `invalid`,
degrades configuration while retaining the parsed global snapshot, and never
substitutes another profile. Document failures on the referenced profile report
`invalid_profile`, keeping the existing permission and timeout codes. Keyboard
and audio references stay deferred names whose documents are never opened, even
if deliberately malformed.

A narrow document-IO seam, following the D015 persistence pattern, lets tests
inject deterministic open and entry failures without filesystem permission
assumptions. One structured startup event logs the source document, the outcome
and a controlled error code, never document contents or private paths. No reload,
watch, mutation or state-writing behavior is introduced; the existing explicit
library reads keep their absent-file failures.

**References:** [startup loader](../../crates/rigctld/src/startup.rs),
[application ownership](../../crates/rigctld/src/app.rs),
[status publication](../../crates/rigctld/src/ipc/serving.rs),
[F04 plan](../plans/foundation/f04-startup-configuration.md).

## D021 Foundation completion evidence and isolated service-plus-CLI verification

**Recorded:** 2026-12-05 · **Status:** Accepted; implemented and verified in working tree, isolated service smoke passed 2026-12-05 · **Scope:** Issue #29 / F05

**Decision:** Close the Foundation evidence gap by extending the existing
`crates/rigctld/tests/cli_process.rs` suite rather than creating a second
executable suite. Test A retains the original defaults/flag/human/SIGTERM/restart
assertions. Tests B–F add: loaded and degraded snapshots over four prepared
environments with preservation and no-write checks; local command and endpoint
exit categories including the real ENOTDIR classification; raw-frame protocol
failures followed by usable CLI status; production frame/write deadline expiry
under a partial and a non-reading peer; and SIGINT/SIGTERM closure of idle,
partial, and blocked clients before same-path restart. A separate real-socket
serving test covers duplicate *outstanding* IDs and the fifth admission without
confusing them with the existing duplicate envelope-key validation.

Helper ownership follows D015/D019. Each case owns a `TempDir` before spawning;
both executables receive test-owned `HOME`, all five standard XDG bases, and a
test-owned working directory. Shared fixtures keep providing the daemon spawn
environment, socket path, and stop sequence; the executable suite adds its own
absolute readiness helper because socket existence is not request readiness.
Readiness invokes the actual `rigctl status --json`, requires exit 0 and a
validated status within one absolute five-second deadline, retries only genuine
startup unavailability, and fails immediately on usage, protocol, or operation
errors. Raw peers use bounded reads/writes and absolute deadlines; process guards
kill and reap owned children on failure.

CLI resolution retains D019 exactly:
`env!("CARGO_BIN_EXE_rigctld").with_file_name("rigctl")`. There is no PATH search,
nested Cargo invocation, fixed target path, or silent skip. A missing sibling
fails with a message naming the required same-profile prebuild and the
`--workspace` alternative. The suite remains native-Linux-only.

**Evidence levels:** Real executable-to-executable and real-socket tests are
distinguished from controlled transport/cancellation tests. Production deadlines
are exercised with real processes and sockets where practical; paused Tokio time
continues to cover the 300-second idle deadline that would make a real run
unreasonably slow. The large blocked-output fixture uses a valid deferred audio
profile name large enough to exceed the socket send buffer while keeping both the
startup document and serialized response below their independent 1 MiB limits.
If backpressure cannot be established, the test fails with diagnostics instead of
skipping. Controlled tests remain authoritative for resource-ordering and
fault-injection scenarios that cannot be reproduced safely with the real
executable.

**Evidence separation:** Automated core gates, the isolated development
service-plus-CLI smoke (run 2026-12-05, PASS), and actual
login/logout/linger/multiple-session behavior are recorded separately. The
installation procedure and live-service procedure remain documented and syntax
checked; the authorized live run succeeded with full cleanup, and only expected
journal records remain. No completion claim treats an unexecuted procedure as
evidence.

**Consequences:** No production wire contract, dependency, service policy,
hardware support, or CLI behavior changes. Installed binaries and the unit remain
development conventions. The final completion wording was recorded after the
authorized smoke succeeded. Login/logout, linger, and multiple-session behavior
remain unverified by this evidence.

**References:** [Executable suite](../../crates/rigctld/tests/cli_process.rs),
[real-socket admission test](../../crates/rigctld/src/ipc/serving_tests.rs),
[completion evidence](../plans/foundation/completion-evidence.md),
[installation guide](./systemd.md), [service verification](../tests/systemd.md),
[F05 plan](../plans/foundation/f05-completion-audit.md).

## Open questions and deferred work

Foundation dispatch, status fields and resource/error policy are selected in
D016/F01–F02. F01 library safeguards/types are implemented under D017; production
daemon serving is implemented by F02 and the initial CLI by F03 in the working tree.
Startup configuration is implemented by F04 and D020. F05 automated completion
evidence is implemented under D021, and the authorized isolated service smoke
passed on 2026-12-05 with full cleanup. Event subscriptions stay with the first
real producer rather than being implied by a status handler.

These are not accepted decisions:

- **Subsystem development order:** Mouse, keyboard, and audio implementation
  priority remains undecided. Existing roadmap orderings should be reconciled when
  a priority is chosen.
- **Crash recovery:** Decide whether and how a future startup can identify a stale
  socket without interfering with a live instance.
- **Backend execution and shutdown:** Actual hardware integrations will determine
  which work may block, how operations are cancelled or completed, and which
  resources must be released before socket cleanup.
- **Persistent-state schema and hardware-specific configuration:** These are still
  deferred in the main documents. Lifecycle placeholders do not settle their design.

## Reading the issue #4 implementation

The normal path is:

```text
main.rs starts Tokio
    -> run() initializes logging, then registers SIGINT and SIGTERM
    -> Application runs the startup stages
    -> IpcServer binds the socket
    -> run_until() waits for shutdown
    -> IpcServer closes the listener and cleans up its socket
    -> main.rs returns exit status 0, or reports an error and returns 1
```

`Application` owning the server means that dropping the application drops the server
as well. The server's listener field closes first; its socket guard then attempts
to remove the owned pathname. Explicit shutdown uses the same cleanup logic but
can return an error to the caller. That is why both explicit shutdown and a `Drop`
fallback exist.

The `?` operator returns an error to the caller immediately when a step fails.
`.await` lets the asynchronous runtime wait for work, rather than repeatedly
checking in a busy loop. The future passed to `run_until()` represents the event
that ends the daemon's lifetime: a process signal in production, or a controlled
test event in lifecycle tests.
