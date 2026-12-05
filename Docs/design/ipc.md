# RigCtl IPC reference

## Purpose and ownership

This is the detailed reference for RigCtl's internal wire protocol. Keeping the
transport, message shapes, failure semantics, and future method contracts in one
place prevents clients and the daemon from developing different interpretations.
The [Technical Stack](./technical-stack.md#ipc) links here instead of
maintaining a second copy of the specification.

The protocol content was extracted from the existing Technical Stack. Future
contract changes should update this reference, its shared types and tests, and the
[decision log](../development/decisions.md) where the choice is significant.
The original reference records the baseline wire contract. The later
[planned Foundation section](#foundation-implementation-plan) selects missing
status/resource semantics under D016. Issue #25 implements the library subset
described below; issue #26 implements bounded production daemon serving and status.
Issue #27 adds verified CLI integration, issue #28 adds the startup configuration
snapshot, and issue #29 / F05 adds full-executable, real-socket and deadline
evidence in the working tree.

## Implementation status

This table describes the current working tree, including the local daemon
lifecycle implementation. It does not imply a released or merged feature.

| Layer | Current behavior |
| --- | --- |
| Shared message types | v1 envelopes, shared errors, and typed `SystemStatus` result structures with extensible state strings are implemented in `rigctl-ipc` |
| Daemon transport components | Binding, accepting streams, JSONL framing, legacy decoding, duplicate-aware validation with Reply/Close outcomes, and response writing are library operations |
| Client transport library | Four admitted IDs, bounded replies/events, strict peer validation, 2-second connect and 5-second total transactions, cancellation/partial-I/O invalidation; controlled peer tests |
| Production daemon | Owns bounded acceptance, persistent readers, at most four request tasks/queued responses per client, serialized writers, deadlines, and cancellation/joining before owned cleanup. F04 loads a read-only startup configuration snapshot published with each status. Real-socket tests cover duplicate outstanding IDs, excess admission, stalled frames/writes and shutdown with live clients |
| Methods and subscriptions | Only read-only `system.status` is installed; no subscription handler or event producer |
| User-facing CLI | Status uses the bounded standard-XDG client; version/help are local; JSON and verbose flags are global. Verified by the F03 process tests and the F05 full-executable suite |

Except for `system.status`, method names and event exchanges below describe the intended
protocol, not working commands against the current daemon. Pretty-printed JSON is shown
for readability; an actual message must be encoded on one line and terminated
with a newline.

Current Rust types require JSON objects for `params`, `result`, `data`, and present
error `details`. Public Serde constructors retain their original permissiveness. The new daemon
validator and client receive boundary enforce strict outer envelopes, duplicate
keys and supported versions. The production dispatcher installs only `system.status`;
status params must be empty. Payload objects retain v1 semantics.

RigCtl will use Inter-Process Communication (IPC) over a Unix domain stream socket between `rigctld`, the `rigctl` CLI, and the future Quickshell UI.

## Transport, framing, and access control

```text
Transport:       Unix domain stream socket
Location:        $XDG_RUNTIME_DIR/rigctl/rigctld.sock
Serialization:   JSON
Framing:         one JSON object per line
Encoding:        UTF-8
Message limit:   1 MiB
```

`rigctld` owns the socket. The `rigctl` CLI and future Quickshell UI connect as clients.

The documented and implemented listener permissions are:

```text
$XDG_RUNTIME_DIR/rigctl/                 0700
$XDG_RUNTIME_DIR/rigctl/rigctld.sock     0600
```

The current framing implementations count payload bytes before the terminating
newline against the 1 MiB limit. Connection lifetime and orderly socket cleanup
are described in the [developer guide](../development/README.md#run-the-current-daemon).

Unix filesystem permissions are the v1 access-control boundary. No additional authentication token is required for protocol v1.

```text
                  Quickshell
                      │
                      │ UTF-8 JSONL
                      ▼
rigctl ── UTF-8 JSONL ──► rigctld
                              │
               ┌──────────────┼──────────────┐
               ▼              ▼              ▼
             Mouse         Keyboard         Audio
```

## Protocol envelope and version

The protocol defines three message types:

```text
request
response
event
```

Every message contains `version` and `type`. The initial IPC protocol version is `1` and is independent from the RigCtl application version.

```rust
pub const PROTOCOL_VERSION: u32 = 1;
```

This allows, for example, RigCtl application version `0.4.2` to continue using IPC protocol version `1`.

## Requests

A request contains `version`, `type`, `id`, `method`, and `params`:

```json
{
  "version": 1,
  "type": "request",
  "id": 42,
  "method": "mouse.dpi.set",
  "params": {
    "dpi": 800
  }
}
```

Request IDs are `u64` values and need to be unique only among outstanding requests on the same connection. Every response includes the matching ID.

IPC methods use dot-separated `subsystem.resource.action` names with snake_case components. Representative v1 names include:

```text
system.status

mouse.status
mouse.dpi.get
mouse.dpi.set
mouse.polling_rate.get
mouse.polling_rate.set
mouse.profile.list
mouse.profile.current
mouse.profile.apply
mouse.profile.create
mouse.profile.delete

keyboard.status
keyboard.profile.list
keyboard.profile.current
keyboard.profile.apply
keyboard.keymap.get
keyboard.remap.set

audio.status
audio.profile.list
audio.profile.current
audio.profile.apply
audio.profile.create
audio.profile.delete
audio.noise_control.get
audio.noise_control.set

events.subscribe
```

The shell-facing CLI may use kebab-case, such as `polling-rate`, while the IPC name uses `polling_rate`.

`params` is always a JSON object. A request without arguments uses an empty object rather than omitting the field, using `null`, or using a positional array:

```json
{
  "version": 1,
  "type": "request",
  "id": 1,
  "method": "mouse.dpi.get",
  "params": {}
}
```

## Responses

A successful response contains `version`, `type`, `id`, `status`, and `result`:

```json
{
  "version": 1,
  "type": "response",
  "id": 42,
  "status": "ok",
  "result": {
    "dpi": 800
  }
}
```

`result` should normally be an object even when it contains one value, leaving room for compatible related fields later.

Error responses use the shared RigCtl error model:

```json
{
  "version": 1,
  "type": "response",
  "id": 42,
  "status": "error",
  "error": {
    "code": "unsupported_value",
    "message": "Unsupported polling rate: 700 Hz",
    "details": {
      "requested": 700,
      "supported": [125, 500, 1000],
      "unit": "Hz"
    }
  }
}
```

A response is exactly one of:

```text
status = ok
    └── result

status = error
    └── error
```

It must not contain both `result` and `error`.

## Events and subscriptions

`rigctld` may send daemon-originated events to persistent clients. Events have no request ID and use dot-separated names:

```json
{
  "version": 1,
  "type": "event",
  "event": "mouse.battery.changed",
  "data": {
    "percent": 72
  }
}
```

Initial event names may include:

```text
mouse.connected
mouse.disconnected
mouse.battery.changed
mouse.profile.changed

keyboard.connected
keyboard.disconnected
keyboard.profile.changed

audio.output.changed
audio.profile.changed
audio.noise_control.changed
```

Clients do not receive every event automatically. A persistent client subscribes to the exact event names it needs:

```json
{
  "version": 1,
  "type": "request",
  "id": 1,
  "method": "events.subscribe",
  "params": {
    "events": [
      "mouse.battery.changed",
      "audio.profile.changed",
      "audio.noise_control.changed"
    ]
  }
}
```

The response returns the accepted exact names in `result.subscribed`. Wildcard subscriptions are not required for v1.

## Connection model

The protocol supports multiple outstanding requests on one connection. Responses are correlated by request ID, and clients must not assume that responses arrive in request order. Events may arrive between responses.

The CLI normally opens a short-lived connection, sends one request, receives its response, and disconnects. The future Quickshell UI may keep one persistent connection for requests and subscribed events. Both use the same protocol.

## Protocol failures

Production request handling applies the validator's explicit Reply/Close decisions.
The legacy codec remains available as a lower-level decoding helper.

If a request uses an unsupported protocol version but can still be parsed well enough to recover its ID, the daemon returns `protocol_mismatch` in a normal v1 response envelope and reports its supported version in `details`.

If input is valid JSON and follows enough of the envelope to respond, but has a missing required parameter, an unknown method, or an invalid field combination, the daemon returns `invalid_request`.

Malformed JSON without a reliably recoverable request ID does not introduce a second error format. The daemon logs the condition, closes only that client connection, and remains running. Real-process tests drive these frames into the actual socket and then require a successful CLI status.

A message exceeding 1 MiB is handled the same way: the daemon logs the condition, closes the offending connection, performs no hardware operation from the partial request, and remains running.

## Rust representation

The shared `rigctl-ipc` crate currently defines `Request`, `Response`,
`SuccessResponse`, `ErrorResponse`, `Event`, and `RigCtlError`, with Serde
serialization. `RequestId` is an alias for `u64`, `JsonObject` is a JSON object map,
and version fields and `PROTOCOL_VERSION` use `u32`. A dedicated `ProtocolVersion`
type mentioned in earlier design prose is not implemented. The shared crate owns
data contracts, not socket transport.

## Communication layers

```text
User
 │
 ▼
rigctl
 │
 │ Unix socket + JSONL
 ▼
rigctld
 │
 ├── D-Bus ─────► openrazer-daemon
 ├── HID/USB ───► Ajazz AK820 MAX
 ├── PipeWire ──► Audio EQ processing
 ├── TBD ───────► Crusher ANC 2 control
 └── hwmon ─────► Fan control (later)
```

D-Bus is not used for RigCtl's own internal IPC. OpenRazer D-Bus is an external backend integration.

Systemd socket activation is not required for the initial version because `rigctld` is expected to remain active as a lightweight user-level daemon.

Because `$XDG_RUNTIME_DIR` is scoped to the user session, the runtime directory and socket will be recreated whenever `rigctld` starts.

The protocol v1 wire format documented above is considered finalized enough for implementation.

## Method documentation to add with dispatch

Only `system.status` is implemented; its parameter and result contract is specified
[below](#planned-systemstatus-v1). Other names listed above establish the planned
naming vocabulary; their operation-specific parameter and result schemas remain
to be specified when their implementations are designed.

For each method, add an entry with this structure:

```text
Method name and implementation status:
Owning subsystem and handler:
Supported protocol version:
Purpose and prerequisites:
Params: required/optional fields, types, units, validation
Result: fields, types, authoritative versus advisory state
Errors: stable codes and any operation-specific details contract
State changes and hardware writes:
Verification and partial-failure behavior:
Concurrency, cancellation, and idempotency expectations:
Events emitted, if any:
Request, success, and failure examples:
Contract and integration tests:
```

Do not choose hardware-dependent parameter ranges or status fields merely to fill
this skeleton. Link verified [research findings](../hardware/README.md) before
turning them into capability requirements.

## Event documentation to add with producers

For each implemented event, record its exact name, data fields, triggering
condition, subscription requirement, initial-state behavior, and relevant tests.
Define delivery, ordering, and disconnect behavior when event infrastructure is
implemented; this skeleton does not invent those policies.

## Errors and client output

The response envelope above uses the shared error object. The initial code
vocabulary and meanings remain documented in the
[Error Model](./technical-stack.md#error-model). `rigctl-ipc::error_codes`
provides constants for all 15 initial codes. `RigCtlError` retains its string
`code` and `message`, plus optional object-shaped `details`, preserving the v1
wire format and allowing unknown future codes to round-trip. Serialization omits
absent details. For compatibility, deserialization still accepts `details: null`
as absence; other non-object values are rejected. No optional detail key is
required by the current foundation.

Mappings belong to the owning crate, not the data-contract crate:

| Boundary | Public mapping |
| --- | --- |
| Client missing/refused socket, missing/empty/relative XDG runtime base, EOF or disconnected stream | `daemon_unavailable` |
| Client/server IPC permission denial or timeout | `permission_denied` / `timeout` |
| Other client/server communication I/O | `transport_error` |
| Malformed messages or oversized request/client message | `invalid_request` |
| Server incomplete request frame | `transport_error` |
| Server response serialization or size failure | `internal_error` |
| Daemon lifecycle permission denial, timeout, occupied path | `permission_denied`, `timeout`, `conflict` |
| Unresolvable required daemon path base | `internal_error`; controlled variable name, no environment value |
| Other daemon lifecycle failures | `internal_error` |

Mappings inspect error kinds/variants and use controlled messages, never source
`Display`/`Debug` text or raw backend objects. Low-level Rust APIs retain local
diagnostics. `rigctld::run()` now returns `Result<(), RigCtlError>`; the lower-level
`Application` methods retain `io::Result` for lifecycle control and inspection.
`RequestReadError` preserves typed I/O, oversize and EOF causes instead of
flattening them into strings; its legacy `Frame(String)` variant remains available
for callers. No wire shape changes. Decode failure conversion does not authorize
an error response without a recoverable request ID; the production owner must enforce the new validator’s Reply/Close outcome.
`protocol_mismatch` is produced by request/client version validation. F02 applies
these outcomes in bounded production serving.

IPC responses and CLI output are different contracts. `rigctl::output::Output`
prints successful objects directly in JSON mode and errors as `{"error":...}`,
including unchanged optional details and unknown codes. Human mode prints
`Error: <message>`. Success uses stdout; failures use stderr. CLI usage is a
separate local classification (`2`), while daemon `invalid_request` is an
operation failure (`1`). `daemon_unavailable` maps to `3`; other public codes,
including future unknown codes, map to `1`. Success maps to `0`.

The executable uses this path for status, local version and usage errors.
Help and `--version` remain text with `--json`; verbose diagnostics use controlled
stderr only, not CLI journald. Status does not retry, start the daemon, open
configuration/profile files or access hardware; the F03 process tests verify that
path. Hardware-specific mappings remain planned; server handler timeouts and connection
recovery, client deadlines without retries, and daemon lifecycle logging are implemented.
Future backends must construct safe public context at their owning
boundary and keep raw errors local. Partial application remains failure; optional
rollback context must not imply transactional behavior.

## Tests and open work

See [protocol and transport tests](../tests/ipc.md) for exact implemented coverage.
In particular, hardware-method fixture names do not prove a production method exists.
F02 adds running-daemon status and failure-isolation tests. F03 adds CLI
process and real-pair tests. F04 adds startup loading and preservation tests
(see the [lifecycle inventory](../tests/daemon-lifecycle.md)). F05 extends the real
executable suite with loaded/degraded snapshots, exit categories, raw protocol
failures, production frame/write deadline expiry and signal shutdown with live
clients, plus a real-socket duplicate-outstanding-ID admission test.

Work remaining includes further operation schemas. Client safeguards, bounded
daemon serving and status below are implemented; event producers/subscriptions
remain outside the milestone gate.

## Foundation implementation plan

The following contracts were selected on 2026-11-30 under
[decision D016](../development/decisions.md#d016-foundation-completion-boundary-and-integration-contracts).
F01 library contracts, F02 server, F03 CLI integration, F04 startup
configuration and F05 completion evidence are implemented and verified in the
working tree; the authorized isolated service smoke passed on 2026-12-05. The current
implementation-status table above remains authoritative for existing code. See the
[Foundation completion plan](../plans/foundation/README.md) and F01–F05 for
implementation order, scope and acceptance tests. Event/subscription examples
remain future protocol vocabulary, not Foundation handlers.

## Planned Foundation IPC contracts

F01 client and F02 server behavior below is implemented. These are initial
production defaults, not benchmarked performance claims. Keep
limits in one owning module with injectable test values; they are not new TOML
fields or public tuning flags in v1. Existing 1 MiB framing excludes the newline.

| Resource/operation | Foundation default | Failure behavior |
| --- | --- | --- |
| Live accepted client connections | 16 | Close an excess accepted stream without a reply; no request ID exists yet |
| Outstanding admitted requests per connection | 4 | Close only the offending connection on a fifth request; do not allocate an unbounded queue |
| Request/response/event payload | 1 MiB each | Oversized incoming frame closes its connection; never dispatch partial data |
| Response queue per connection | At most 4 bounded entries | Backpressure within the admitted-request bound; no detached writer |
| Incomplete frame | 10 seconds from first payload byte | Close that connection; progress does not restart the deadline |
| Idle connection between frames | 300 seconds | Close quietly; persistent clients can reconnect |
| Read-only Foundation handler | 5 seconds | Correlated `timeout` if possible; cancel owned work |
| Response write | 5 seconds | Close that connection; do not block other clients |
| CLI connection sub-deadline | 2 seconds | `timeout`, exit 1; missing/refused endpoint remains exit 3 |
| Entire CLI connect/send/receive transaction | 5 seconds total | `timeout`, exit 1; discard connection and never retry automatically |
| Client outstanding request set | At most 4 | Reject an extra send before writing bytes, using safe local error → `conflict` |
| Client buffered events | At most 16 events and 1 MiB aggregate received frame payload bytes | Overflow invalidates/closes the connection with `transport_error`; never silently drop events |
| Shutdown task drain | 1 second after cancellation | Abort remaining read-only tasks, join them, then finish socket cleanup |

At most four pending response objects exist per client; consume them once. Validate
response/event versions before buffering. Reject unsolicited or duplicate responses
and malformed peer frames, invalidate the connection, and preserve existing safe
`invalid_request` mapping for malformed messages. An unsupported well-typed reply
version maps to `protocol_mismatch`. A local duplicate outstanding send is `conflict`
and writes nothing. A timeout/cancellation after a send begins invalidates that
connection because partial writes/consumed frames cannot safely be resumed. A
pre-write serialization/size failure leaves the stream usable. Add explicit tests
and migrate old fixtures to register requests rather than weakening admission checks.

Server tasks can complete out of order. Use one owned reader, bounded admission,
owned request tasks and a single serialized writer per connection (or a simpler
equivalent with the same observable guarantees). Count a request as outstanding
until its full response is written. Never block the reader indefinitely waiting
for handler completion or a queue slot. Excess work must not create unbounded tasks.

An ID can be reused after its prior reply has been fully written. A duplicate
outstanding ID closes the offending connection without a second response carrying
the same ambiguous ID. Log the reason without raw input. Handler failure affects
only its request where a safe error response is possible; stream failure affects
only that connection. Persistent listener/accept failure is a daemon operation
failure, not a retry/spin loop. Interrupted accepts may retry.

### Envelope recovery and validation order

1. Bound frame size and time before JSON decoding. Empty/invalid UTF-8 or malformed
   JSON, a non-object root, and unrecoverable request identity close that connection.
2. Recover identity only from an unambiguous `type: "request"` and integer `u64`
   `id`, including 0/MAX. No regex recovery from broken JSON. Duplicate `type`/`id`
   keys make identity ambiguous and close the connection.
3. With reliable identity, malformed/missing version, method or object `params`,
   duplicate other envelope keys, or unknown root keys produce `invalid_request`.
   Do not rely on a lossy JSON-map parse that silently accepts duplicate keys.
4. A structurally recoverable, well-typed `u32` version other than 1 produces a v1
   `protocol_mismatch` with `details.supported_versions: [1]`, before method dispatch.
5. A method not installed in the dispatch table is `invalid_request`, including
   reserved future hardware/subscription names. Known names in design examples do
   not imply implemented handlers. Invalid method parameters are `invalid_request`.
6. Dispatch only complete validated requests. Recoverable errors keep the stream
   open; after a successful error reply, subsequent valid requests still work.

Request methods are nonempty strings. Foundation status accepts exactly `{}`.
Shared v1 serialization remains compatible. Strictness at the production boundary
need not change permissive public Serde constructors merely to reject wire input.
All raw payloads, arbitrary keys, filter contents, paths and source errors stay out
of public diagnostics/logs under the existing controlled-context policy.

## Planned system.status v1

**Params:** exactly `{}`. **Writes:** none. **Events:** none. **Version:** 1.
The shared crate owns typed result data only; daemon state construction and
validation remain daemon-owned. No D-Bus, HID, Bluetooth, or PipeWire calls occur.

```json
{
  "daemon": {
    "version": "0.1.0",
    "protocol_version": 1,
    "uptime_ms": 123
  },
  "configuration": {
    "state": "defaults",
    "error": null,
    "profile_references": {
      "mouse": { "name": null, "state": "not_configured" },
      "keyboard": { "name": null, "state": "not_configured" },
      "audio": { "name": null, "state": "not_configured" }
    }
  },
  "subsystems": {
    "mouse": { "state": "not_implemented" },
    "keyboard": { "state": "disabled_pending_research" },
    "audio_eq": { "state": "not_implemented" },
    "crusher_anc2": { "state": "disabled_pending_research" }
  }
}
```

This is the successful **result object**, wrapped by the existing IPC success
envelope and printed directly by `rigctl status --json`. Its shared
data types, production handler and CLI command exist in the working tree and are
verified together by the F03 real-pair and F05 full-executable suites.
Version comes from daemon package metadata;
uptime is monotonic milliseconds since application startup begins (including
configuration load), represented as a nonnegative `u64` with saturating conversion.
No wall-clock assumptions, uptime writes, fake battery/device fields, device scans,
or inferred active profiles.

F04 loads one read-only startup snapshot, so production status uses only
`defaults`, `loaded`, or `degraded`; `not_loaded` remains valid wire vocabulary
for runtime-only embedded instances and is never produced by the daemon binary:

- `defaults`: global file genuinely absent; all global tables/references have their
  documented in-memory absent defaults. `error` is null.
- `loaded`: global document loaded and its mouse reference is either absent or
  structurally valid. Deferred references do not count as validated or applied.
- `degraded`: configuration path/read/parse or supported-reference validation
  failed. `error` is the controlled shared error; the daemon remains diagnostic.

When a usable global snapshot exists, `profile_references` is an object keyed by
`mouse`, `keyboard`, `audio`. Each value has `name` (validated string or null) and
`state`: `not_configured`, `structurally_valid` (mouse only), `invalid` (mouse only),
or `deferred` (configured keyboard/audio). When global configuration cannot be
resolved/read/parsed, it is null; never present invented default references.
These states do not describe hardware presence or successful application.

Required result keys and their types are validated, while additive result keys
are allowed for forward compatibility. Clients preserve the original validated
result object in JSON output. An unfamiliar future state string is displayed as
an unknown state in human output, never as healthy/available, and preserved in
JSON. Missing required data, wrong field types and invalid error shapes remain
protocol failures. This does not relax strictness of the outer v1 envelope.

A successful status call returns exit 0 even when configuration is degraded: the
diagnostic query succeeded and its result exposes the error. Startup transport or
signal failures remain fatal with daemon exit 1. `status` must not conceal degraded
configuration in human output; display the state and controlled error message.

## Issue 25 library contracts

Implemented in the working tree on 2026-11-30. D016 limits and wire choices are
unchanged. The historical `Planned` headings above retain their link anchors;
server defaults in that table are now implemented by F02, including 16 connections,
four-request admission, frame/idle/handler/write deadlines and shutdown draining.

- `rigctl_ipc::SystemStatus` and its nested structs model every selected field.
  Nullable fields are required even when null. Known state enums retain stable
  spellings and `Unknown(String)` preserves future values. Additive result keys
  are allowed; the client returns the original result object after validating it,
  including `daemon.protocol_version == 1`. Construction, uptime calculation and
  configuration/subsystem truth remain application responsibilities.
- `rigctld::ipc::validate_request(&[u8]) -> RequestValidation` produces `Request`,
  correlated v1 `Reply`, or `Close`. It bounds payloads, preserves duplicate root
  keys, recovers only unique request type/u64 ID, rejects unknown/missing/duplicate
  envelope fields, checks typed u32 version/nonempty method/object params, and
  checks empty status params after version validation. Unsupported versions reply
  with `protocol_mismatch` and `supported_versions: [1]`. Structural failures with
  identity use `invalid_request`; ambiguous/broken input closes without a reply.
  `IpcConnection::read_validated_request()` exposes this path after JSONL framing.
  Its owner must drop on Close/framing failure and write Reply before continuing.
  Legacy `read_request()` remains a low-level compatible decoder. Neither API
  installs a method; F02 rejects uninstalled names as `invalid_request`.
- The client admits four requests, registers IDs only after a complete write,
  and counts buffered replies until consumed. Duplicate local IDs and excess sends
  yield `conflict` before writing; receiving an unregistered/consumed ID also
  yields local `conflict`. Completed IDs can be reused. At most four admitted
  reply objects exist (at most three buffered while waiting for the fourth).
- Events retain FIFO order and original received payload byte accounting, excluding
  newline and including whitespace. Caps are 16 entries and 1,048,576 aggregate
  bytes. Overflow closes with `transport_error`, with no eviction. Pop releases
  bytes. Each response/event frame is separately limited to 1,048,576 bytes.
- Strict peer validation rejects duplicate/unknown outer fields, invalid types,
  IDs/statuses/shapes and invalid error objects before buffering. Unknown public
  code strings and absent/null/object details remain accepted. Additive metadata
  inside the shared error object retains its existing permissive decoding; strict
  unknown-field rejection applies to outer envelopes. Unsupported typed
  u32 versions use `protocol_mismatch`; other malformed/unsolicited/duplicate replies
  use `invalid_request`. Event names must be nonempty; events cannot carry IDs.
- `connect()`/`connect_default()` use a two-second sub-deadline.
  `request()` bounds send/receive to five seconds. New `transact_default()` owns a
  complete connection and bounds endpoint resolution/connect/send/receive to five
  seconds total, including the two-second connection sub-deadline. Progress never
  resets a deadline; there are no retries. Independent pipeline send/receive
  operations retain caller-owned deadlines. Resource caps and timing values are private and test
  caps/durations/connection futures are injectable; Tokio test time is dev-only.
- I/O futures own both socket halves until successful completion. Timeout,
  cancellation, partial I/O, invalid peers, EOF or overflow cannot restore the
  stream. Later operations return `Unusable` (public `daemon_unavailable`), and
  events on an invalidated client cannot be retrieved. Pre-write admission,
  serialization and size failures preserve usability and admission state.
  Missing/refused endpoints and disconnects retain `daemon_unavailable`/exit 3;
  timeout is `timeout`/exit 1; other error mappings above are preserved.

Existing method signatures and v1 serialization are preserved. `IpcClientError`
adds typed conflict, invalid-message, protocol-mismatch, overflow, timeout and
unusable variants; external exhaustive matches must account for them. The hidden
shared `wire::Envelope` is a data-only duplicate-preserving root representation,
not routing or application logic. No new package dependencies or lockfile changes;
Tokio `time` is enabled for the client in production and `test-util` for tests.

See the [test inventory](../tests/ipc.md#issue-25-foundation-safeguards) for literal
wire and controlled-peer evidence. No production handler, accept loop, CLI command,
configuration integration, subscription, retry, service or hardware operation is
introduced by issue #25.
