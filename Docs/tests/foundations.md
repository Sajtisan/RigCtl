# Automated test foundations (issue #11)

[Test inventory and commands](./README.md) · [Issue #11](https://github.com/Sajtisan/RigCtl/issues/11)

The starting branch was clean at `b36c3775c1d3b54fd85f3da46577ffe5ba1d6200`.
Before edits, `cargo test --workspace --locked` passed 107 tests with one ignored
real-journal probe. Restricted execution initially blocked Unix sockets; allowing
local sockets established the passing baseline. No test was disabled to obtain it.
No applicable `AGENTS.md` files were found in the checkout or ancestor directories.

## Acceptance audit

| Issue acceptance criterion | Existing evidence before issue #11 | Addition or remaining boundary |
| --- | --- | --- |
| Standard `cargo test --workspace` command | All three workspace members run under Cargo | Retained; 114 ordinary tests and one ignored probe |
| Each first-party crate can contain/run unit tests | All three have libraries and compile unit targets; client/daemon already have unit tests | Retained; shared IPC public contracts appropriately remain integration tests |
| Daemon integration test location | `crates/rigctld/tests/` already contains lifecycle, process, transport, paths, config, persistence and error suites | Added public client/server transport exchange there |
| Clear helper/fixture home where reused | Suite-local constants, controlled replacement I/O, logging captures, process guard | Shared process guard, daemon deadline module and client peer described below |
| Isolated filesystem/config paths | TempDir, injected `RigCtlPaths::from_env`, explicit runtime paths | Replaced guessed missing socket and `/dev/null` path with owned temporary cases |
| No real developer config/state access | Injection and child-only XDG overrides; read-only preservation assertions | New peers only use explicit temporary endpoints; no parent environment mutation |
| Ordinary suite needs no hardware | All 107 baseline tests hardware-independent | All additions hardware-independent |
| Hardware boundaries support mocks where practical | Private replacement-I/O fake, injected shutdown/environment/journal demonstrate boundary pattern | Concrete guidance below; hardware APIs do not yet exist |
| Hardware-independent IPC behavior | Seven wire contracts, framing/codec and server socket tests | Client response correlation, reversed replies, event FIFO, malformed replies, message sizes and real public client/server exchange |
| Hardware-independent CLI/daemon contracts | Shared errors, output/exit mapping, CLI placeholder/usage processes, daemon signal processes | Real missing/refused endpoint to human/JSON output and exit 3; no invented CLI command or daemon dispatcher |
| Foundation implementations include/can add documented unit tests | Parsing, safe writes, paths, logging, lifecycle, error and protocol coverage in inventory | Client framing boundary unit test; suite placement conventions retained |
| Hardware-in-the-loop separate | Hardware research/procedures separate; real-journal probe ignored and service checks manual | Separation retained; no hardware test target invented before a device implementation |
| Diagnostic test failures | Existing typed errors, lifecycle/process assertions and five-second lifecycle/process waits | Named socket deadlines, non-detached futures, guarded child timeout/early-exit output and shared process cleanup |

At the issue #11 baseline, protocol-version rejection, subscriptions, request dispatch, real command execution,
state persistence, and subsystem isolation behind implemented hardware interfaces
remained future production work. That baseline's version test asserts the wire constant,
not negotiation or rejection. Completing this foundation does not make the product
operational. No new production defect was confirmed by those tests. F01/F02 have
since added protocol validation and bounded production dispatch; see the
[current IPC inventory](./ipc.md).

## Helpers and fixtures

- Unit tests stay under `#[cfg(test)]` beside their implementation; integration
  tests stay in the owning crate's `tests/` directory.
- `crates/rigctld/tests/support/async_wait.rs` provides the same named five-second deadline
  to lifecycle and transport suites. It cancels the passed future on timeout;
  callers must use owned joined futures or a task owner such as `JoinSet`, never
  pass a consumed `JoinHandle` that would detach on drop.
- `test-support/process.rs` owns child cleanup and anonymous temporary
  stdout/stderr captures. It is reused by daemon and CLI process tests, signal
  utility invocations and, via a test-only path import, the isolated logging unit child. Both executables receive
  temporary HOME/config/state/runtime paths (including deliberate missing-path
  cases); the parent environment is unchanged. Captures cannot fill a pipe and
  deadlock the child; exit timeout reports include status and both streams.
  Normal assertion unwind kills/reaps owned children. Readiness remains daemon
  specific, checks child liveness, and reports captured output on failure.
- `crates/rigctl/tests/support/peer.rs` owns a temporary Unix peer used by four
  scenarios; all five client scenarios use its local deadline. The small deadline
  helper avoids coupling crates' async test code. Peer
  creation, writes and receives run inside the scenario deadline. No peer task is
  spawned; the daemon transport exchange uses `join!` under its deadline.
- Literal wire frames stay next to their expectations; tiny TOML constants stay
  suite-local. Existing persistence fixtures deliberately differ in formatting
  and preserve exact bytes. No fixture directory, shared test crate, generic mock
  framework, or workspace helper dependency is needed yet. If a captured protocol
  sample is reused later, put it under the owning crate's `tests/fixtures/`, remove
  identifying data, and document origin and supported device/firmware.

The client adds dev-only `tempfile` and Tokio timing for owned endpoints/deadlines.
The daemon adds dev-only `rigctl` to exercise the actual public client against the
actual server transport. All packages already existed in the lockfile; no versions
or production dependencies changed.

## Future hardware mocks

When a concrete backend is implemented, keep capability validation, operation
ordering, public error mapping, and verification decisions separate from device I/O.
Inject only the operations that implementation needs, using a private trait or
small concrete fake as appropriate. Let a fake return scripted capabilities,
read-back values and typed errors, and record writes for observable assertions:
invalid complete profiles produce zero writes; unsupported values are rejected;
partial writes/read-back mismatches remain failures; unavailable backends do not
claim success or stop unrelated subsystems where the production policy permits.

Use channels/explicit results for completion and failure, with test deadlines;
avoid timing sleeps, physical-device discovery, real D-Bus/PipeWire sessions,
process-wide environment mutation or global subscriber replacement. Preserve
Application ownership of any eventual backend resources. Hardware initialization
hooks are currently no-ops: there is no meaningful backend interface to implement
or mock yet. Do not add a generic backend registry or public abstraction in advance.

Physical verification belongs in separately invoked, documented hardware suites
with device/firmware prerequisites and explicit cleanup. Keep genuine journal and
service-manager checks separate as documented in the inventory. Issue #11 does
not rerun those checks. Ordinary daemon child tests may emit their normal lifecycle
journal records; they do not query journal delivery, install units or call a manager.

## Optimization and final verification

The pre-optimization snapshot at `/tmp/rigctl-11-pre-optimization` contains the
tracked diff, status, and every changed/untracked file as it stood before applying
`/home/sajtisan/libs/prompts/optimize-code.md`. Its workspace suite passed all 114
ordinary tests, with the journal probe ignored.

The clarity pass made wire JSON literal and readable, removed needless transport
future wrappers, reused the named lifecycle deadline, and moved the process guard
into `test-support/` when CLI tests revealed a third concrete consumer. CLI and
signal utility child waits are now bounded too. All assertions and failure cases
were retained; no generic backend or shared test crate was introduced. No runtime
performance claim is made.

Final audit covered all thirteen acceptance criteria above, isolation, deterministic
coordination, deadlines, cleanup on unwind/cancellation, diagnostic context,
public compatibility and actual helper reuse. Rust/Cargo 1.95.0 validation:

| Command | Result |
| --- | --- |
| `cargo test --workspace` | 114 passed, 0 failed, 1 ignored; doc-test targets have 0 tests |
| `cargo test --workspace --locked` | Same counts before optimization and after the initial clarity changes |
| `cargo test -p rigctl --test ipc_client --locked -- --test-threads=16` | 5 passed, 0 failed |
| `cargo test -p rigctld --test app_lifecycle --test ipc_server --test daemon_process --locked -- --test-threads=16` | 12 + 7 + 8 passed, 0 failed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Passed |
| `cargo fmt --all --check` | Passed |
| `python3 /tmp/rigctl-11-check-doc-links.py` | 231 local file/fragment links in README and 23 Docs files passed; external URLs not fetched |
| `python3 /tmp/rigctl-11-check-whitespace.py` | Tracked diff and all 5 untracked files passed |

The formatter and Clippy were installed but absent from the default PATH. The
actual invocations prefix PATH with
`/nix/store/sc3a1dfya07rzi4pikr488y8y1aifygl-rustfmt-1.95.0/bin` for formatting and
`/nix/store/jns8kcb5md7991kjxzxy4n0wnjiw34ds-clippy-1.95.0/bin` for Clippy.
The focused 16-thread rerun checks the changed socket/task/process coordination;
it is not a stress or exhaustive schedule test. No journal probe, service-manager
procedure or hardware validation was run. No real user configuration/state was
read or changed; nothing was committed, pushed, published or written to GitHub.
