# Shared error tests

[Back to the test guide](./README.md)

Issue #5 adds 19 tests to the existing 39, requiring no hardware or services.

| Source | Coverage |
| --- | --- |
| `crates/rigctl-ipc/tests/errors.rs` (4) | Literal spellings and v1 envelopes for all 15 codes; required string fields; absent/empty/nested details; rejection of non-object details; legacy null input; unknown-code preservation |
| `crates/rigctl/src/client.rs` (historically 2 error tests) | Isolated path-invalid socket connection failure; public error response through socket-pair client decoding into JSON stderr; partial application remains failure |
| `crates/rigctl/tests/errors.rs` (7) | Safe client mapping; concise human and unchanged JSON errors; both streams; every code's exit status plus unknown code; unavailable-to-renderer path; write/flush failure; actual CLI process success/usage and flag ordering |
| `crates/rigctld/src/ipc/codec.rs` error boundary module (3) | Real oversize/incomplete/malformed reads; injected permission-denied read; safe error response encoding including newline and ID |
| `crates/rigctld/tests/errors.rs` (3) | Lifecycle kind-based mapping; server read/write variant mapping; source diagnostics excluded |

Issue #11 moves real missing-socket coverage into the [client suite](./ipc.md#client-contracts),
adds refused-socket rendering, and replaces guessed paths with owned temporary paths.

Existing daemon process tests additionally assert public failure codes and absence
of raw OS error text while preserving exit `1` and stdout silence.

```bash
cargo test -p rigctl-ipc --test errors
cargo test -p rigctl
cargo test -p rigctld --test errors
cargo test -p rigctld --lib ipc::codec::error_boundary_tests
cargo test --workspace --locked
```

Socket tests need an environment allowing Unix sockets. Local validation used
Rust/Cargo 1.95.0. No exhaustive backend-specific mapping is claimed: no D-Bus,
HID, PipeWire or Bluetooth backend exists. Synthetic source diagnostic strings
exercise redaction at current typed boundaries, not real backend integrations.
The real CLI process tests exercise success (`0`) and usage (`2`). Operation (`1`)
and unavailable (`3`) output paths are exercised through the reusable renderer and
client tests, since no production command invokes the client yet. No version
validation, request dispatcher, timeout enforcement, logging or rollback behavior
is introduced or verified. Optional rollback data is only an error fixture.
