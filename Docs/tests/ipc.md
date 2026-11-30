# Protocol and IPC transport tests

[Back to the test guide](./README.md)

These suites cover shared protocol types, the public client, and daemon transport components.
They do not launch the production daemon or operate physical devices.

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
vocabulary are covered by the separate [error suite](./errors.md). The client suite
uses IDs 0 and `u64::MAX`; rejection of out-of-range JSON IDs and every malformed
envelope combination remain untested.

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
not demonstrate isolation of an oversized client in the production daemon. Exact
limit acceptance and all combinations of buffer boundaries are not tested.

## Request decoding

**Source:** [codec.rs](../../crates/rigctld/src/ipc/codec.rs), internal test module

```bash
cargo test -p rigctld --lib ipc::codec::tests
```

These four tests pass in-memory JSONL input through the request reader.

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
a five-second test deadline; this does not add a production timeout. The daemon's
production lifecycle still binds only. CLI executable tests still cover its current
placeholder/usage behavior; operation/unavailable results exercise its reusable
client/output APIs, not a command that the executable does not implement.

Future work: unsupported protocol-version policy, duplicate/unsolicited response
policy and pending-queue limits, event subscriptions, request dispatch, real CLI
commands, and production timeout/cancellation semantics. These require production
features or policy decisions. No acceptance of other versions is asserted as a
supported negotiation policy.
