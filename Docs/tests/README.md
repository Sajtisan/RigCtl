# RigCtl test documentation

[Documentation index](../README.md)

This directory explains the automated tests currently present in the repository.
The [Technical Stack testing strategy](../design/technical-stack.md#testing-strategy)
also describes future coverage; this guide documents implemented tests only.

## Running the tests

Run commands from the repository root:

```bash
cargo test --workspace
# Use --locked when validating the checked-in dependency resolution.
```

The suite needs a Rust toolchain supporting the workspace's Rust 2024 edition,
Linux/Unix socket and signal support, and a writable temporary directory. Process
tests also invoke the external `kill` executable through `PATH` to signal their
own child processes. Cargo may need registry access to download dependencies on
the first run.

No target hardware, OpenRazer daemon, PipeWire instance, installed RigCtl service,
or running RigCtl daemon is needed. Filesystem tests use temporary directories.
Process tests supply isolated XDG paths to their child process; they do not change
the test runner's XDG environment or use the developer's RigCtl configuration.

Useful commands:

| Command | Purpose |
| --- | --- |
| `cargo test --workspace -- --list` | List tests without executing their bodies |
| `cargo test -p rigctl --test ipc_client --locked` | Run public-client contracts against test-owned Unix peers |
| `cargo test -p rigctl-ipc --test protocol_v1` | Run the shared wire-contract suite |
| `cargo test -p rigctld --test paths` | Run injected-environment XDG path tests |
| `cargo test -p rigctld --lib` | Run framing, decoder, and replacement unit tests |
| `cargo test -p rigctld --test persistence --locked` | Run intentional document replacement tests |
| `cargo test -p rigctld --test ipc_server` | Run Unix socket transport tests |
| `cargo test -p rigctld --test app_lifecycle` | Run application lifecycle tests |
| `cargo test -p rigctld --lib logging::tests --locked` | Run logging tests (real journal probe ignored) |
| `cargo test -p rigctld --test daemon_process` | Run executable and signal tests |
| `cargo test -p rigctl --test cli_process --locked` | Run real CLI process contracts against a fake peer |
| `cargo build -p rigctl --bin rigctl --locked` | Prebuild the CLI sibling required by the real-pair suite |
| `cargo test -p rigctld --test cli_process --locked` | Run the real CLI ↔ daemon exchange (same target directory/profile) |

To inspect one failure with its output and a backtrace:

```bash
RUST_BACKTRACE=1 cargo test -p rigctld --test app_lifecycle cleanup_preserves_replacement_socket -- --exact --nocapture
```

Code-quality checks are separate from behavioral tests:

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

## Suite map

Inventory updated on 2026-12-05 for issue #29 / F05: **208 passing ordinary tests**
and one ignored journal probe. See
[completion evidence](../plans/foundation/completion-evidence.md) for the exact
gate mapping, commands and results. F05 expands the real executable-to-executable
suite to six tests and adds one real-socket admission test. The 2026-12-03 issue
#28 / F04 update recorded 202 passing ordinary tests and the same ignored probe; see
[startup loading](./config.md#startup-loading-issue-28) and
[startup process evidence](./daemon-lifecycle.md#startup-process-evidence-issue-28).
The same date's issue #27 / F03 update recorded 184 passing ordinary tests and the
same ignored probe; see [initial CLI](./ipc.md#issue-27-initial-cli).
The 2026-12-02 issue #26 remediation recorded 169 passing ordinary tests and the
same ignored probe; see [bounded production serving](./ipc.md#bounded-production-serving-f02).
The issue #11 inventory built on issues #4–#9: lifecycle, errors, paths,
global/mouse parsing, safe replacement, and logging. Issue #10 adds static and live
[user-service checks](./systemd.md), not additional Rust tests.
The clean issue #11 baseline already had 107 ordinary tests and one ignored probe.
Issue #11 adds seven ordinary tests and retains all existing scenarios. See the
[acceptance audit and helper conventions](./foundations.md).

| Suite | Count | Test level | Documentation |
| --- | --- | --- | --- |
| `rigctl-ipc/tests/protocol_v1.rs` | 7 | Public data-contract integration tests | [Protocol and transport](./ipc.md#protocol-contracts) |
| `rigctl-ipc/tests/status.rs` | 3 | Typed status contracts and literal fixtures | [Foundation safeguards](./ipc.md#issue-25-foundation-safeguards) |
| `rigctld/tests/request_validation.rs` | 3 | Duplicate-aware identity recovery, strict envelope validation and versions | [Foundation safeguards](./ipc.md#issue-25-foundation-safeguards) |
| `rigctld/src/ipc/framing.rs` | 6 | Unit tests of private framing behavior | [Protocol and transport](./ipc.md#jsonl-framing) |
| `rigctld/src/ipc/codec.rs` | 4 | Unit tests of request decoding | [Protocol and transport](./ipc.md#request-decoding) |
| `rigctld/tests/ipc_server.rs` | 8 | Transport integration tests using real temporary sockets | [Protocol and transport](./ipc.md#unix-socket-transport) |
| `rigctld/tests/app_lifecycle.rs` | 16 | Library lifecycle integration tests | [Daemon lifecycle](./daemon-lifecycle.md#application-lifecycle) |
| `rigctld/tests/daemon_process.rs` | 13 | Child-process integration tests | [Daemon lifecycle](./daemon-lifecycle.md#executable-behavior) |
| `rigctl-ipc/tests/errors.rs` | 4 | Error wire contracts, stable vocabulary, optional details and forward compatibility | [Error tests](./errors.md) |
| `rigctl/src/client.rs` | 11 | Client framing, error boundary, injected deadlines, cancellation and partial I/O tests | [Error tests](./errors.md) |
| `rigctl/src/cli.rs` | 5 | Executable-only parsing, local help/version separation, usage classification, write-failure exits and control-character escaping | [Initial CLI](./ipc.md#issue-27-initial-cli) |
| `rigctl/tests/cli_process.rs` | 10 | Real CLI processes: help/version without a runtime directory, flag and non-UTF-8 usage, JSON passthrough, human state rendering, degraded/unknown rendering, sanitized failures, unavailable-daemon exits, and no config/profile/daemon side effects | [Initial CLI](./ipc.md#issue-27-initial-cli) |
| `rigctld/tests/cli_process.rs` | 6 | Real CLI and daemon executables over one socket: JSON/human/verbose status, safe output, SIGTERM cleanup and same-path restart; four loaded/degraded startup environments with file inode/mode/mtime preservation and no writes; local command and endpoint exit categories including ENOTDIR; raw-frame protocol failures with usable CLI status; production frame/write deadline expiry; SIGINT/SIGTERM closure of idle/partial/blocked clients before restart | [Initial CLI](./ipc.md#issue-27-initial-cli) and [F05 executable evidence](./ipc.md#issue-29-executable-evidence) |
| `rigctl/tests/errors.rs` | 7 | Mapping, rendering, stream, exit and CLI process tests | [Error tests](./errors.md) |
| `rigctld/src/ipc/codec.rs` error boundary module | 3 | Typed failure mapping and JSONL error writing | [Error tests](./errors.md) |
| `rigctld/tests/errors.rs` | 3 | Lifecycle and transport public mapping tests | [Error tests](./errors.md) |
| `rigctld/tests/paths.rs` | 9 | Injected-environment path resolution and filesystem preservation tests | [XDG paths](./paths.md) |
| `rigctld/tests/profile_names.rs` | 3 | Profile-name validation and lexical filename namespaces | [XDG paths](./paths.md) |
| `rigctld/tests/config.rs` | 13 | Strict global/mouse schema parsing and read-only loaders | [Configuration](./config.md) |
| `rigctld/src/persistence.rs` | 4 | Controlled failure injection, ordering, cleanup, temporary names, safe errors | [Configuration](./config.md#safe-replacement-issue-8) |
| `rigctld/tests/persistence.rs` | 6 | Complete replacement, validation boundaries, permissions, symlinks/hardlinks, real filesystem failures | [Configuration](./config.md#safe-replacement-issue-8) |
| `rigctld/tests/startup.rs` | 13 | Startup loading classification: absence/defaults, loaded references, mouse-reference degradation with retained snapshot, malformed/UTF-8/size/nonregular/symlink/unresolvable cases, injected IO failures | [Startup loading](./config.md#startup-loading-issue-28) |
| `rigctld/tests/startup_process.rs` | 3 | Real daemon processes: snapshot immutability across edits, contents/inode/mode/mtime preservation across status and clean restart, inotify-observed deferred namespaces | [Startup process evidence](./daemon-lifecycle.md#startup-process-evidence-issue-28) |
| `rigctld/src/logging.rs` | 13 (+1 ignored) | Isolated and task-scoped subscribers, lifecycle fields/secrets/errors and cancellation, startup configuration outcome events, child global install; separate real-journal probe | [Logging](./logging.md) |
| `rigctl/tests/ipc_client.rs` | 13 | Public client against controlled Unix peers: IDs, events, unavailable endpoints, malformed frames, oversized sends | [Client contracts](./ipc.md#client-contracts) |
| `rigctld/src/ipc/serving_tests.rs` | 14 | Bounded serving, deadlines and owned-task scenarios, including duplicate outstanding IDs and fifth admission over a real Unix socket | [Bounded serving](./ipc.md#bounded-production-serving-f02) |
| `rigctld/src/ipc/cancellation_tests.rs` | 6 | Direct cancellation and resource ordering before socket cleanup | [Daemon lifecycle](./daemon-lifecycle.md#application-lifecycle) |
| `rigctld/tests/scoped_lifecycle_logging.rs` | 2 | Public lifecycle diagnostics with task-scoped subscribers on both runtime types | [Daemon lifecycle](./daemon-lifecycle.md#application-lifecycle) |
| **Total** | **208 (+1 ignored)** | | |

Cargo also reports successful targets with zero unit tests or documentation tests;
these are not additional coverage. The two codec rows describe separate modules
in the same source file.

## How to interpret coverage

The protocol suite verifies serialized shapes without opening sockets. Framing and
decoder tests exercise in-memory input. Transport tests drive `IpcServer` directly
and supply their own request handling. Lifecycle tests own an `Application`, and
process tests execute the actual `rigctld` binary built by Cargo.

The production daemon accepts bounded requests, dispatches read-only
`system.status`, and loads one read-only startup configuration snapshot. A passing
transport test is not the end-to-end CLI command test; see the
[initial CLI inventory](./ipc.md#issue-27-initial-cli) and the
[F05 executable evidence](./ipc.md#issue-29-executable-evidence), which cover the
real executable-to-executable exchange, production deadlines and shutdown with
live clients.
Strings such as `mouse.dpi.get` in fixtures do not cause hardware access.

Current coverage gaps include event
subscriptions, keyboard/audio schema parsing, state persistence, and hardware
backends. Service journal association and live lifecycle checks are recorded
separately in the [service inventory](./systemd.md); automatic startup at a real
login/logout remains a session-test gap. See also the direct
[real-journal procedure](./logging.md#separate-real-journal-check). There are no hardware-in-the-loop suites yet. More specific limitations
appear in the suite guides.

## Test conventions

- Unit tests for private helpers live beside the implementation under `#[cfg(test)]`.
  Public API and process scenarios live in each crate's `tests/` directory.
- Use temporary paths for filesystem scenarios. Pass runtime paths directly to
  the application where possible; supply environment overrides only to child
  processes when testing production startup.
- Reuse helpers only for demonstrated needs; see [support modules and fixtures](./foundations.md#helpers-and-fixtures).
- Coordinate asynchronous lifecycle tests with channels and owned `JoinSet` tasks.
  Bound socket scenarios and readiness/shutdown waits to five seconds, with contract
  names in timeout messages. Keep production timeout policy separate from test deadlines.
- Process helpers check readiness and exit against five-second deadlines, sleeping
  briefly between checks. Their shared guard kills and reaps the child on drop, including
  assertion failures, and captures streams in anonymous temporary files to prevent
  pipe-capacity deadlocks. Timeout and early-exit diagnostics include captured output. These polling helpers belong to the tests; the production
  daemon waits asynchronously.
- Keep physical hardware tests separate when introduced. Document their required
  devices and explicit execution procedure rather than adding them to the normal
  hardware-independent suite.
- Update the inventory and scenario tables when adding, removing, or changing a
  test. Record architectural testing decisions in the
  [development decision log](../development/decisions.md).

## Diagnosing failures

| Symptom | What to check |
| --- | --- |
| `Operation not permitted` or `PermissionDenied` while binding test sockets | Whether the execution sandbox permits Unix socket operations; these tests need socket access, not root privileges |
| Failure to execute `kill` | Whether an external `kill` executable is available on `PATH`; a shell builtin alone is insufficient |
| Unix socket path is too long | Whether `TMPDIR` points to a deeply nested directory; retry with a short temporary base such as `/tmp` |
| `daemon did not bind its socket` or `daemon did not exit` | The process test's five-second deadline expired; rerun the individual test with output and a backtrace to investigate |
| A test name or documented count differs from Cargo's list | The documentation needs to be updated alongside the tests |
