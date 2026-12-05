# Finish v0.1 — Foundation

**Recorded:** 2026-11-30 · **Status:** v0.1 Foundation complete — F01–F05 implemented, automated core gates pass, isolated service-plus-CLI smoke verified 2026-12-05

[Documentation index](../../README.md) · [Decision D016](../../development/decisions.md#d016-foundation-completion-boundary-and-integration-contracts) · [Completion evidence](./completion-evidence.md)

## Outcome

Foundation is complete when an ordinary user can start `rigctld`, run
`rigctl status --json`, receive truthful daemon/configuration status, and stop the
daemon cleanly—even after malformed or stalled clients. No physical hardware is
required. A working development user service and reproducible automated evidence
support this flow. Closing the original eleven issues alone does not establish it.

F01 supplies library safeguards and types; F02 supplies bounded serving and status.
Cancellation teardown while the runtime remains alive and driven is implemented
and covered by lifecycle and controlled resource-ordering tests. Runtime
destruction or crashes cannot guarantee asynchronous teardown.
F03 adds verified CLI integration in the working tree. F04 loads a read-only
startup configuration snapshot and publishes its condition. F05 adds
full-executable and real-socket evidence, two-binary installation procedures and
the completion evidence record; its authorized live service smoke passed on
2026-12-05. The clean planning baseline is commit `400af9e`, the issue #11 implementation;
its recorded suite contains 114 passing ordinary tests and one ignored journal
probe. PR #23 carries that work. Check current `main` before implementation.

## What already exists

| Area | Implemented evidence | Work still required |
| --- | --- | --- |
| Workspace and errors | Three crates; v1 envelopes; stable error vocabulary/output helpers; typed status dispatch | Further methods remain deferred |
| Transport | Bounded owned accept loop, dispatch, client/server limits and deadlines | None; F03 verified the bounded standard-XDG client path |
| Daemon | Logging, signals, bounded client serving, read-only status, and the F04 startup configuration snapshot with reference diagnostics; F05 real-socket and live-client deadline/shutdown evidence | Further methods remain deferred |
| CLI | Status, local version/help, global flags and JSON/error renderer, with process, real-pair and F05 full-executable tests | Hardware commands remain outside Foundation |
| Configuration | XDG paths, strict global/mouse parsing, safe explicit replacement, and read-only startup loading with honest degradation | Mutation/reload APIs belong to later features |
| Linux integration | Minimal development user unit for both release binaries and a real status query; unit syntax checks and refusal guards exercised; isolated service-plus-CLI smoke passed 2026-12-05 with full cleanup | Actual login/logout remains an explicitly unverified session test |
| Testing | Unit/integration/process helpers; F03 and F04 brought the workspace to 202 ordinary tests plus one ignored probe; F05 adds full-executable, real-socket and large-output evidence for 208 ordinary tests and the same ignored probe | Actual login/logout remains an explicitly unverified session test |

See the [source audit](./source-audit.md) for every preexisting document reviewed,
contradictions found, and the decisions this plan preserves.

## Implementation order

These identifiers are local work-package IDs, not GitHub issue numbers. The linked
documents are ready to become issue descriptions; no GitHub issues were created.

| ID | Proposed issue title | Depends on | Reviewable result |
| --- | --- | --- | --- |
| [F01](./f01-protocol-and-client.md) | Finalize Foundation IPC contracts and bound client communication | Original #2, #3, #5, #11 | Exact envelopes, typed status contract, safe client limits/deadlines |
| [F02](./f02-serving-daemon.md) | Serve bounded IPC requests and implement system.status | F01; original #4, #9 | Real daemon responds without hardware and owns every client task |
| [F03](./f03-working-cli.md) | Implement the initial CLI and daemon status command | F02 | First working CLI → daemon → JSON/human response flow |
| [F04](./f04-startup-configuration.md) | Load configuration at startup and report reference diagnostics | F02; original #6, #7, #8 | Truthful startup snapshot; missing/invalid configuration handled explicitly |
| [F05](./f05-completion-audit.md) | Verify and document the completed Foundation flow | F03 and F04; original #10, #11 | Full-process evidence and a signed-off completion checklist |

Recommended serial order is **F01 → F02 → F03 → F04 → F05**. F04 can technically
follow F02 directly, but completing F03 first provides a useful diagnostic tool.
Each package is one focused PR; split a package further only if review size warrants it.

## Fixed scope

### Required before Foundation closes

- Production request validation and `system.status`, persistent connections and
  isolation between clients; no unbounded connection/task/queue growth.
- CLI `status`, `version`, `--help`, `--version`, `--json`, and `--verbose`.
- Explicit daemon-unavailable, timeout, protocol-error and CLI-usage behavior.
- Read-only configuration startup and truthful reference diagnostics, with no
  implicit file creation or hardware application.
- Clean shutdown of listener, clients and owned tasks; socket cleanup remains owned.
- Automated full-process tests, updated documentation and development-service smoke
  instructions that use the working CLI.

### Deliberately outside Foundation

| Deferred work | Owner/trigger | Why it does not block this gate |
| --- | --- | --- |
| Mouse discovery, capabilities, writes and hotplug | Mouse milestone, starting with recorded OpenRazer capability research | Foundation must work without hardware; no invented support |
| Keyboard profile parser/control | Device mapping, existing user decision | No established payload schema |
| Crusher ANC 2 control | Device mapping, existing user decision | Distinct from host EQ; protocol unknown |
| PipeWire EQ prototype/schema/parser | Separate prototype already in the project plan | Integration mechanism must precede schema |
| Persistent last-applied profile state | First verified successful mouse profile application | Nothing meaningful has been applied in Foundation; paths and safe replacement already exist |
| Event subscriptions/producers | First real subsystem event producer | Event envelopes/correlation remain supported and tested; no fake events or empty subscription service |
| Profile CRUD/apply commands and global mutation/reload API | Owning configuration/subsystem feature | Safe replacement is library infrastructure; runtime configuration changes use restart for now |
| Automatic stale-socket removal/crash recovery | Dedicated ownership/recovery design | Preserve occupied paths; documented manual investigation remains the safe behavior |
| Production restart/backoff, hardening, backend ordering, Nix package/udev | Release integration after real backends exist | Do not freeze policy without backend evidence |
| Real logout/login, linger and multiple-session verification | Explicit user-controlled session test before release claims | Never interrupt the user's session to satisfy automated tests |
| Quickshell, fan control, generic plugin/backend framework | Existing later milestones | No Foundation dependency |

State restoration must be described as **not applicable until an application-state
schema exists**, not as a completed action. Do not create an empty state file or
persist configured defaults as if they were verified hardware state.

## Selected IPC behavior

The [planned production IPC contract](../../design/ipc.md#planned-foundation-ipc-contracts)
is the single detailed source for limits, deadlines, request recovery, duplicate
IDs, client queue policies and shutdown handling. F01 client safeguards and F02 server
limits/deadlines and production status dispatch are implemented. They preserve v1 envelopes and the 1 MiB message
limit; changing them requires a documented decision.

## system.status v1

The [planned status contract](../../design/ipc.md#planned-systemstatus-v1) defines
the exact result object, state meanings, parameter shape, errors and read-only
behavior. F02 reported `not_loaded`; F04 now publishes the actual startup
snapshot instead, so production status never reports `not_loaded`.
A status success means the query succeeded, not that
configuration or hardware is healthy.

## CLI contract

Use the already-selected clap dependency without pinning an arbitrary toolchain.
Only these commands/flags are required for Foundation:

| Invocation | Behavior |
| --- | --- |
| `rigctl status` | Send `system.status` over the standard XDG socket; render concise daemon/configuration/subsystem state |
| `rigctl status --json` / `rigctl --json status` | Print the result object to stdout; errors retain `{ "error": ... }` on stderr |
| `rigctl version` | Local-only version result `{ "version": "<client package version>", "protocol_version": 1 }`; supports `--json` |
| `rigctl --version` | Conventional local clap version text; no socket access |
| `rigctl --help` / command help | Local help, exit 0; do not imply future commands work |
| `rigctl --verbose status` | Safe client diagnostics on stderr; identical result schema and exit policy |
| `rigctl` / unknown command / invalid option | Usage error, exit 2; no successful placeholder object |

`--json` and `--verbose` are global flags accepted before/after the subcommand.
`--help` and `--version` remain text even with `--json`; use `version --json` for
machine-readable version output. Parse usage errors through the shared renderer
when JSON is requested, including malformed invocations; no clap usage text on
stdout for failures. Preserve original OS arguments to avoid panics on non-UTF-8
input. Unknown/unimplemented subsystem commands fail usage rather than claiming
hardware success. There is no public socket override: child tests set isolated XDG
environment values. No silent daemon start or request retry.

Exit 0 success; 1 operation/protocol/timeout/output failure; 2 local usage; 3
daemon unavailable/disconnected. Preserve unknown public error strings/details.
Validate result shape and protocol version before printing successful output.
Verbose diagnostics never print raw frames, full configuration, arbitrary source
errors or private paths. Do not add CLI journald logging.

## Startup configuration contract

Production initializes logging/signals, resolves runtime, captures the startup
timestamp and reads global configuration before accepting requests. The daemon
owns one immutable startup snapshot. The exact internal API can evolve; tests must
inject all required paths and must not make old runtime-only helpers read the
developer's real configuration. Startup reads are limited to 1 MiB per global or mouse document and regular
files/referents, as specified in F04; this is distinct from pure string parsing.
No configuration reload, file watch, SIGHUP, or mutation endpoint is introduced. Restart observes edits; status reads the snapshot
without reopening files.

- Only a genuine `NotFound` opening the resolved global path means optional absent
  configuration. Use documented defaults in memory, without creating directories
  or `config.toml`. Do not infer absence by matching public error strings or by a
  racy `exists()` precheck. Preserve typed source classification at the owning read
  boundary, while retaining controlled public errors.
- Unresolvable config base, unreadable file, invalid UTF-8/TOML/schema, or a directory
  where a file is expected produces degraded status and structured diagnostics.
  Do not silently treat these as a missing file or discard an existing invalid file.
  Runtime must still be usable without a usable HOME/config/state base (D010).
- With valid global config, load only the referenced mouse profile, if any, using
  the existing parser and validated name/path. Missing/invalid/unreadable mouse
  reference produces `invalid_profile` (or existing permission/timeout code),
  `profile_references.mouse.state = "invalid"`, and degraded configuration. Retain
  the valid global snapshot; never create/substitute a profile or write hardware.
- Keyboard/audio references remain names with `deferred` state. Do not open their
  files, accept version-only payloads, probe devices, or call them valid/applied.
- Structural mouse success is not semantic/hardware validity. Positive-value and
  device/receiver constraints remain prerequisites of later hardware application;
  Foundation status calls the result `structurally_valid` only.
- No state directory, persistent active state, cache/data directory, migration,
  implicit default profile application, or startup safe-replacement call.

Degraded configuration keeps only diagnostic Foundation methods available. Future
hardware operations must explicitly reject unavailable/invalid required config;
starting a diagnostic daemon does not authorize unsafe fallback hardware writes.

## Verification and completion gate

F05 adds a checked evidence table with date, tested working tree, commands, results and
known environment gaps in [completion evidence](./completion-evidence.md). It does not
replace evidence with a test-count target.

- [x] Two actual executables exchange a valid `system.status` request on isolated XDG paths. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Human and JSON status are truthful; local version/help work without a daemon. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] No configuration means defaults and no filesystem writes; valid config is loaded. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Invalid global config and missing/invalid mouse references remain diagnosable without writes. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Keyboard/EQ references remain inert, and no hardware/state support is invented. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Malformed/oversized/slow clients, invalid versions/IDs/params, duplicate IDs and excess connections do not kill or monopolize the daemon. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Client queues/deadlines and version checks are exercised, with no automatic retries or indefinite waits. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Multiple clients and pipelined requests work with correct response IDs. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] SIGINT/SIGTERM during idle, partial input, blocked output or an admitted handler terminates owned tasks and cleans only the owned socket. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Status and restart do not rewrite config/profiles or create persistent state. · [evidence](./completion-evidence.md#automated-gate-rows)
- [x] Dev installation docs include both release binaries and a real status query; normal tests do not install or start services. · [evidence](./completion-evidence.md#installation-procedure-checking)
- [x] Unit syntax checks passed; the isolated service-plus-CLI procedure ran on 2026-12-05 and passed with full cleanup. · [evidence](./completion-evidence.md#service-smoke)
- [x] Workspace tests, Clippy, format, link/anchor and tracked/untracked whitespace checks pass. · [evidence](./completion-evidence.md#verification-runs)
- [x] README, project plan, IPC reference, decisions and test inventory distinguish implemented, planned and deferred behavior consistently. · [evidence](./completion-evidence.md#documentation-reconciliation)

Core code completion requires the automated rows to pass. The isolated service
check is recorded separately; the authorized orchestrator run succeeded on
2026-12-05 with full cleanup, so v0.1 Foundation is complete for the recorded
working tree, subject only to the explicitly unverified session behavior and the
deferred hardware/release work below. Actual login/logout remains the explicitly
separate session test above; do not claim it was exercised by temporary
enablement.

**Recorded completion wording (2026-12-05):**
"v0.1 Foundation complete — automated core gates passed and isolated development
service-plus-CLI verified. Login/logout, linger, and multiple-session behavior
remain unverified; hardware and release integration remain deferred."

## Common workflow for each package

1. Start from current `main`, read this plan and the owning issue, establish a clean
   baseline and preserve unrelated work. No implementation is authorized by this
   planning change itself.
2. Implement only that package; update actual implementation-status sections and
   add focused tests for observable behavior and failure isolation.
3. Apply the user's `/home/sajtisan/libs/prompts/optimize-code.md` after saving a
   pre-optimization snapshot, including untracked files. Refactor only for concrete
   benefit and preserve the accepted contract.
4. Verify three times with different focuses: acceptance coverage; correctness,
   ownership/cleanup and compatibility; final automated checks. Rerun affected
   checks after fixes. Journal/service/hardware probes are separate and explicit.
5. Supply a self-contained handoff with branch/commit, all files, decisions,
   acceptance evidence, exact check results, gaps, optimization and external-state
   cleanup. Do not commit, push or publish as part of implementation.

The draft issues and decisions are concrete enough to start F01 without further
schema questions. Changes to these choices require an explicit documented reason,
not silent divergence by an implementation agent.
