# Protocol and IPC transport tests

[Back to the test guide](./README.md)

These suites cover shared protocol types, the public client, daemon transport
components, and F02 production serving. No physical devices are used.

## Protocol contracts

**Source:** [protocol_v1.rs](../../crates/rigctl-ipc/tests/protocol_v1.rs)

```bash
cargo test -p rigctl-ipc --test protocol_v1
```

These seven tests construct shared Rust types, inspect their JSON representations,
and deserialize them. A round trip checks that the decoded object equals the
original; explicit JSON comparisons also catch accidental wire-format changes.

| Test | Contract verified |
| --- | --- |
| `protocol_version_is_one` | `PROTOCOL_VERSION` is exactly `1` |
| `request_matches_v1_wire_format` | A request has the expected version, type, ID, method, and object-shaped params; it round-trips |
| `success_response_matches_v1_wire_format` | Success uses `status: "ok"` with `result`; it round-trips |
| `error_response_matches_v1_wire_format` | Failure uses `status: "error"` with the shared code/message error object; absent optional details are omitted; it round-trips |
| `event_matches_v1_wire_format` | An event has its name and data without a request ID; it round-trips |
| `response_cannot_contain_result_and_error` | A response containing both success and error payloads fails deserialization |
| `request_params_must_be_an_object` | Array-valued params fail deserialization |

**Limits:** The version-constant assertion does not test rejection of unsupported
versions by a running server. Present optional details and the full error-code
vocabulary are covered by the separate [error suite](./errors.md). The issue #25 suites below independently exercise integer boundaries and
malformed/duplicate/version-invalid envelopes; no running dispatcher is implied.

## Bounded production serving (F02)

**Sources:** [serving_tests.rs](../../crates/rigctld/src/ipc/serving_tests.rs),
[daemon_process.rs](../../crates/rigctld/tests/daemon_process.rs).

```bash
cargo test -p rigctld --lib ipc::serving::tests
cargo test -p rigctld --test daemon_process
```

Controlled handlers and bounded duplex streams exercise admission through full
writes, pipelining/out-of-order replies, duplicate IDs and reuse, stalled output,
handler failures, cancellation/joining and one-second forced draining. A real
Unix-socket test additionally gates handlers so IDs remain outstanding, then
exercises a duplicate *outstanding* ID and the fifth admission without an extra
handler or ambiguous reply, and proves a later independent client still queries.
Additional [cancellation tests](../../crates/rigctld/src/ipc/cancellation_tests.rs)
assert resource termination before socket cleanup after direct caller cancellation.
Paused Tokio time makes the 10/300/5/5-second frame/idle/handler/write deadlines
deterministic. Injected accepts test interrupted retry, fatal error propagation,
client cancellation before cleanup, and preservation of replacement objects.

Actual executable tests query status, recover invalid-param/unknown-method/version
errors, isolate malformed/oversized/unrecoverable-ID clients, accept exactly 1 MiB,
exercise concurrent persistent/pipelined clients and the production 16-connection
limit, and signal idle/partial clients with SIGINT/SIGTERM before same-path restart.
They assert no configuration/state roots are created and no private input/path
is logged. An oversized-frame regression also requires a controlled diagnostic.
Blocked handlers/writers and fatal listener failures use the controlled
library seam, not a fake production method or unsafe process fault injection.

## JSONL framing

**Source:** [framing.rs](../../crates/rigctld/src/ipc/framing.rs), internal test module

```bash
cargo test -p rigctld --lib ipc::framing::tests
```

The framing layer separates newline-delimited messages before JSON parsing. These
six tests use in-memory byte slices and buffered readers, so no socket is needed.

| Test | Behavior verified |
| --- | --- |
| `reads_complete_frame` | A newline ends a frame and is excluded from the returned bytes |
| `reconstructs_frame_across_multiple_reads` | A small reader buffer can split a message into chunks without changing its contents |
| `preserves_multiple_frames` | Two consecutive messages are returned separately and in order |
| `rejects_oversized_frame` | A frame with more than 1 MiB of payload returns `MessageTooLarge` |
| `rejects_partial_frame_at_eof` | EOF after partial message data returns `UnexpectedEof` |
| `clean_eof_returns_none` | EOF before any message bytes returns no frame rather than an error |

**Limits:** Oversize rejection is tested at the framing helper. This suite does
not demonstrate isolation of an oversized client in the production daemon. Client framing tests exercise exact-limit acceptance across small and large
buffers; validator tests accept exactly 1 MiB and reject one byte more.

## Request decoding

**Source:** [codec.rs](../../crates/rigctld/src/ipc/codec.rs), internal test module

```bash
cargo test -p rigctld --lib ipc::codec::tests
```

These four tests pass in-memory JSONL input through the legacy request reader.
The duplicate-aware production-boundary validator has separate tests below.

| Test | Behavior verified |
| --- | --- |
| `parses_valid_request` | A valid request yields the expected version, ID, method, and DPI parameter |
| `rejects_malformed_json` | Incomplete JSON produces an `InvalidJson` decoding error |
| `rejects_wrong_message_type` | An event-tagged envelope cannot deserialize as a request |
| `clean_disconnect_returns_none` | Empty input yields no request rather than an error |

**Limits:** Decoding does not dispatch methods or validate their parameters against
hardware capabilities. The error boundary module separately checks typed read
failures and a mapped JSONL error response. Actual response write-error and
oversize-response branches are not injected; their variant-to-public conversions
are covered by the mapping suite. Success writing is covered by transport tests.

## Unix socket transport

**Source:** [ipc_server.rs](../../crates/rigctld/tests/ipc_server.rs)

```bash
cargo test -p rigctld --test ipc_server
```

Each test creates a temporary directory and binds `IpcServer` directly. Client
connections use Tokio's `UnixStream`, with one additional public `IpcClient` contract.
Test-owned futures explicitly accept connections, read requests, and write responses.
Each complete scenario has a five-second deadline; bidirectional exchanges use
`join!`, so timeout or panic drops both peers without detaching a task.

| Test | Behavior verified |
| --- | --- |
| `binds_socket_with_expected_permissions` | Runtime directory permissions are `0700` and socket permissions are `0600` |
| `accepts_unix_socket_connection` | A client can connect and the server can accept its stream |
| `receives_request_over_unix_socket` | A JSONL request crosses the socket with the expected ID, method, and params |
| `persistent_connection_receives_multiple_requests` | One connection carries two requests without losing their IDs or method names |
| `sends_response_over_unix_socket` | A test-generated success response crosses the socket and preserves request ID `42` |
| `public_client_and_server_transport_preserve_requests_and_both_response_statuses` | Public client and public server transport exchange identical request IDs/methods/params and both success and error responses on one connection; owned socket is removed |
| `malformed_client_does_not_break_listener` | After the test drops a malformed client's connection, the same listener accepts a valid client's request |

**Limits:** These tests do not test concurrent production request dispatch or
oversized-message isolation by a production accept loop. Client correlation and
event interleaving are covered below. The malformed-client test
explicitly handles the read error and drops the bad connection; it does not prove
that a production accept loop implements that policy. A fixture method named
`system.status` is only test data and does not establish a real status API.

Socket lifetime and pathname cleanup are documented separately in the
[daemon lifecycle suite](./daemon-lifecycle.md).

## Client contracts

**Source:** [ipc_client.rs](../../crates/rigctl/tests/ipc_client.rs), with a
[test-owned peer](../../crates/rigctl/tests/support/peer.rs).

```bash
cargo test -p rigctl --test ipc_client --locked
cargo test -p rigctl --lib --locked
```

| Test | Observable contract |
| --- | --- |
| `request_round_trip_preserves_id_method_params_and_result` | Public `request()` sends the exact request and returns the matching result, including maximum ID |
| `out_of_order_success_and_error_responses_keep_their_ids_and_events` | Three sent requests, reversed replies, success/error correlation at IDs 0/42/MAX, preserved failure details, FIFO interleaved events, buffered replies survive peer EOF and are consumed once |
| `missing_and_refused_sockets_render_unavailable_without_source_paths` | Missing and stale test-owned endpoints produce typed unavailability, exact safe human/JSON stderr, empty stdout and exit 3 |
| `malformed_and_incomplete_peer_frames_return_typed_failures` | Bad JSON, wrong/missing type, invalid status, partial and clean EOF return diagnostic error variants |
| `oversized_request_writes_nothing_and_connection_remains_usable` | Oversized send fails before any bytes cross the socket; the next valid request arrives intact |

Client unit tests additionally check exact 1 MiB payload acceptance and rejection
one byte above it across small and large reader buffers. The existing invalid-path
case now uses a temporary regular file instead of `/dev/null`; missing endpoints
are owned by the integration suite rather than guessed globally unique names.
The existing socket-pair test still verifies partial-application error details
through decoding and JSON rendering.

Peers use literal JSON frames for independent wire expectations. They neither
subscribe to events nor implement a method dispatcher. Every socket scenario has
a five-second coordination deadline, distinct from the new production deadline
policy. Reliability unit tests additionally inject shorter production deadlines.
At the F01 baseline, CLI executable tests covered placeholder/usage behavior and
operation/unavailable results exercised reusable client/output APIs. F02 covers
production serving; F03 replaced the placeholder CLI and is covered by the
[initial CLI section](#issue-27-initial-cli) below.

Event subscriptions remain future work.
The client now rejects unsupported versions; no version negotiation is provided.

## Issue 27 initial CLI

**Sources:** [cli.rs](../../crates/rigctl/src/cli.rs),
[cli_process.rs](../../crates/rigctl/tests/cli_process.rs) with its
[test fixture](../../crates/rigctl/tests/support/cli_fixture.rs), and the
[real-pair suite](../../crates/rigctld/tests/cli_process.rs).

```bash
cargo test -p rigctl --locked
cargo test -p rigctl --test cli_process --locked
# The real-pair suite needs the CLI sibling in the same target directory/profile:
cargo build -p rigctl --bin rigctl --locked
cargo test -p rigctld --test cli_process --locked
```

| Suite | Count | Independently exercised behavior |
| --- | --- | --- |
| [cli.rs](../../crates/rigctl/src/cli.rs), `cargo test -p rigctl --bin rigctl --locked` | 5 | Clap definition `debug_assert`; local version JSON and usage separation; help/version stay text under `--json`; stdout/stderr write failures exit 1 for help and verbose paths; control characters in peer text cannot inject terminal escapes |
| [cli_process.rs](../../crates/rigctl/tests/cli_process.rs), `cargo test -p rigctl --test cli_process --locked` | 10 | Real executable processes over a fake peer: help/version without a runtime directory and with non-UTF-8 arguments; usage classification for missing/unknown/duplicate/attached/extra arguments with JSON detection limited to an exact `--json` before `--`; JSON passthrough of additive and unknown states; human rendering of every public configuration state; degraded configuration still exits 0 and renders its controlled error; unknown error codes, malformed/mismatched/unsupported frames, disconnect (3) and stall (1) keep the last JSON error line while verbose adds only safe stderr lines; public `permission_denied`/`timeout`/`invalid_request` details preserved; missing/refused daemon leaves no socket and never leaks the temp path; inotify observes no config/profile open; PATH traps prove no daemon/service invocation |
| [rigctld cli_process.rs](../../crates/rigctld/tests/cli_process.rs), `cargo test -p rigctld --test cli_process --locked` | 6 | Both real executables on one socket in isolated XDG paths: the original defaults/flag/human/SIGTERM/same-path-restart assertions; four loaded/degraded startup environments with file inode/mode/mtime preservation, no state/cache/data roots and no missing-profile creation; local command/help/version and missing/refused/ENOTDIR endpoint exit categories; raw protocol failures followed by usable status; production frame/write deadline expiry including a truncated large response; SIGINT/SIGTERM closure of idle, partial and blocked clients before restart |

**Limits:** The inotify observer proves access behavior for its fixture paths, not
every filesystem path. The fake peer covers permission and output failures at the
public library boundary rather than as deterministic OS-level process failures.
The real-pair suite is Linux-only and never searches `PATH`, runs a nested Cargo
build, or silently skips: a missing sibling CLI fails with a message naming the
required prebuild. Readiness retries are test-only and bounded by the same guard;
the production CLI still performs exactly one transaction with no retry.

## Issue 29 executable evidence

**Source:** [rigctld/tests/cli_process.rs](../../crates/rigctld/tests/cli_process.rs),
[serving_tests.rs](../../crates/rigctld/src/ipc/serving_tests.rs).

```bash
cargo build -p rigctl --bin rigctl --locked
cargo test -p rigctld --test cli_process --locked
cargo test -p rigctld --lib ipc::serving --locked
```

| Test | Independently exercised behavior |
| --- | --- |
| `actual_cli_queries_daemon_and_survives_same_path_restart` | Original defaults result, four flag orders, human subsystem text, stream separation, safe diagnostics, no created roots, SIGTERM cleanup and same-path restart |
| `actual_cli_reports_loaded_and_degraded_snapshots_without_writes` | Four fresh environments: valid loaded mouse reference, invalid global document, missing mouse reference, invalid mouse document. Readiness uses actual CLI status; human and JSON exit 0 including degradation; JSON exposes state/error/nullable references; verbose diagnostics stay on stderr; existing files keep contents/inode/mode/mtime; missing profiles are not created; state/cache/data stay absent; clean restart preserves results |
| `actual_cli_local_commands_and_endpoint_errors_have_stable_exit_categories` | Local `version`/`--version`/help exit 0; unknown JSON command exits 2 with structured usage and empty stdout; missing and refused test-owned sockets exit 3 with `daemon_unavailable` and no endpoint creation; a regular file at the runtime base produces the real `ENOTDIR` classification (`transport_error`, exit 1); human/JSON/verbose separation and path sanitization |
| `actual_daemon_protocol_failures_leave_real_cli_status_usable` | Raw frames into the actual daemon: recoverable v2 ID yields correlated `protocol_mismatch` with `[1]` then a valid reuse; negative/out-of-range/missing/duplicate root IDs, malformed JSON and invalid UTF-8 close only the offender; invalid status params are correlated then valid; CLI status succeeds after every failure; sentinels never appear in diagnostics |
| `actual_daemon_stalled_clients_expire_without_blocking_real_cli` | Production deadlines: a partial frame closes within the real 10-second frame deadline while CLI status works; a ~900 KiB deferred audio name stays below the document and response limits and establishes write backpressure; Linux `poll` observes peer shutdown, the drained response is truncated, and CLI status works during/after; controlled `incomplete_frame_timeout`/`write_failed` diagnostics appear |
| `actual_daemon_signals_close_idle_partial_and_blocked_clients_before_restart` | For SIGINT and SIGTERM: an idle persistent client, a partial-input client and a non-reading blocked-output client all observe closure; the daemon exits 0 within five seconds, removes only its socket, retains the runtime directory and safe diagnostics; restart on the same paths serves again and preserves files |
| `duplicate_and_excess_requests_close_real_socket_and_preserve_listener` | Handlers are gated so admitted IDs stay outstanding; duplicate outstanding ID and fifth admission over a real Unix socket close the offender with no extra handler or reply; a later independent client queries successfully; the serving owner is joined before socket cleanup |

**Limits:** Readiness is test-only retry of genuine startup unavailability; the
production CLI performs one transaction with no retry. The 300-second idle deadline
remains covered with paused Tokio time rather than a real wait. Raw peers are
bounded and owned; the suite is native-Linux-only. A missing sibling `rigctl` fails
with explicit prebuild instructions instead of skipping. See the
[completion evidence](../plans/foundation/completion-evidence.md) for recorded
results.

## Issue 25 Foundation safeguards

The 2026-11-30 working-tree suite contains 136 passing tests and one ignored real
journal probe. These additions are libraries, not production handlers/commands.

| Source / command | Count | Independently exercised behavior |
| --- | --- | --- |
| [status.rs](../../crates/rigctl-ipc/tests/status.rs), `cargo test -p rigctl-ipc --test status --locked` | 3 | Literal status/error fixtures; MAX uptime; configured/degraded references; unknown states and additive keys; missing required nullable fields; malformed field/error types |
| [request_validation.rs](../../crates/rigctld/tests/request_validation.rs), `cargo test -p rigctld --test request_validation --locked` | 3 | Broken/empty/invalid UTF-8/non-object input; duplicate root keys including escaped ID spelling; missing/bad types; 0/MAX IDs, oversized IDs and u32 versions; reliable-ID v1 replies versus Close; safe diagnostics; exact 1 MiB boundary |
| [ipc_server.rs](../../crates/rigctld/tests/ipc_server.rs), `cargo test -p rigctld --test ipc_server --locked` | 8 total | Adds literal version-error response followed by a valid request on the same stream and an ambiguous-ID Close decision; test owner enforces closure |
| [ipc_client.rs](../../crates/rigctl/tests/ipc_client.rs), `cargo test -p rigctl --test ipc_client --locked` | 13 total | Local duplicate rejection below capacity and four/fifth admission; no rejected-send bytes; reuse after consume; pending replies retain slots; duplicate buffered/consumed and unsolicited replies; strict duplicate/version/type/shape checks; unknown codes/details and additive shared-error metadata; status validation with original additive object preservation; oversized incoming invalidation |
| [client.rs](../../crates/rigctl/src/client.rs), `cargo test -p rigctl --lib --locked` | 11 total | Adds injected connection and total deadlines; exactly one connection attempt; total deadline despite event/partial-reply progress; cancellation while idle/partially read and partially written; write timeout with a proven partial frame; EOF/write errors; unusable follow-up operations and socket closure |

Peer-wire checks now live in [client/validation.rs](../../crates/rigctl/src/client/validation.rs);
reliability tests live in [client/reliability_tests.rs](../../crates/rigctl/src/client/reliability_tests.rs).
Test registration helpers send and verify real requests before supplying replies.

The reliability suite also injects smaller admission/count/byte caps through the
same production path, without adding public tuning settings.

The client integration queue test sends literal event frames at exactly 16 entries
and 1 MiB aggregate payload bytes, then one entry/byte above. It verifies FIFO,
no eviction, closure on overflow, and budget reuse after popping events. Whitespace
and all received payload bytes count; newlines do not. Four reversed replies exercise
the maximum reachable pending buffer (three buffered plus the requested response),
then prove buffered replies still consume admission slots.

Malformed-reply fixtures register requests through successful production sends.
The consumed-ID call now expects local `conflict`; it never returns an old reply.
The shared error socket-pair fixture also registers its request. Validation is never
weakened to accommodate an unsolicited fixture.

Connection-deadline tests inject a stalled connection future holding a test-owned
socket pair: this avoids platform-specific Unix listen-backlog behavior. These use
Tokio paused time; real socket progress tests use a 50 ms injected total deadline.
Cancellation tests poll/drop owned futures, and partial-write tests observe a prefix
or a short unterminated payload before asserting closure. All peers/futures are owned;
no background retries or detached tasks are used. The read/write operations exposed
for manual pipelining intentionally depend on caller deadlines; the complete CLI
transaction API supplies the five-second bound.

Normal tests never probe the real journal, user configuration, services or hardware.
CLI commands are implemented and verified by F03 (#27); the read-only startup
configuration snapshot is F04 (#28); F05 (#29) adds full-executable, real-socket,
deadline and shutdown evidence, and the authorized isolated service smoke passed
on 2026-12-05 with full cleanup.
