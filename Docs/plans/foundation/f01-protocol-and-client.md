# F01 — Finalize Foundation IPC contracts and bound client communication

**Status:** Implemented for issue #25; F02 daemon and F03 CLI integration implemented and verified in working tree · **Milestone:** v0.1 Foundation

[Completion plan](./README.md) · [Next: serving daemon](./f02-serving-daemon.md)

## Problem and outcome

The wire envelopes and socket helpers exist, but neither endpoint enforces the
whole production protocol. Client response/event buffers have no admission limits,
version checks are absent, and a CLI request can wait indefinitely. Define and
test those boundaries before adding real handlers.

## Dependencies and scope

Build on original #2, #3, #5 and #11. Implement the selected
[IPC rules](./README.md#selected-ipc-behavior) and
[status result](./README.md#systemstatus-v1) in the existing owning crates.
`rigctl-ipc` contains result contracts, not socket code. Client policies live in
`rigctl`; recoverable-request decoding lives in `rigctld`.

## Work

- Define typed status result data and stable state spellings with example fixtures.
- Add duplicate-aware bounded-frame request validation, distinguishing a usable
  request ID from unrecoverable input. Keep low-level wire constructors compatible
  and avoid widening changes to public APIs without a demonstrated need.
- Make protocol mismatch/error responses testable without a running dispatcher.
- Bound the client outstanding set, pending responses and event FIFO; validate
  versions, IDs, statuses and object shapes before accepting results.
- Provide one owned, deadline-bounded transaction path for the CLI. Missing/refused
  endpoints retain unavailable exit 3; timeouts are operation exit 1. Do not add
  implicit retry, public socket overrides, or configurable TOML limits.
- Mark partially consumed/written or invalid peer streams unusable. Connection
  cancellation must not make a later call reuse corrupted state.
- Preserve valid pipelining and FIFO event delivery. Register IDs on successful
  send; never accept unsolicited replies merely to make old test fixtures pass.

## Acceptance criteria

- [x] Every validation branch has literal-wire fixtures, including duplicate keys,
  malformed/missing fields, invalid root types, unknown fields, integer boundaries,
  unsupported versions and reliable/unreliable IDs.
- [x] Recoverable validation yields the existing v1 error envelope and same ID;
  unrecoverable frames expose a close decision and never dispatch.
- [x] Status success/error fixtures round-trip independently of daemon internals.
- [x] Four outstanding sends succeed; a fifth or local duplicate is rejected before
  writing bytes; consumed IDs can be reused after completion.
- [x] Valid out-of-order success/error replies and events still correlate correctly.
- [x] Unsolicited/duplicate/version-invalid replies are rejected and close/invalidate
  the stream; optional details and unknown public error codes remain compatible.
- [x] Event count and aggregate byte caps are tested at the boundary, not just by
  constructing a synthetic error variant; there is no silent eviction.
- [x] Connect/transaction timeouts and cancellation are tested with controlled
  stalled peers and injected durations, without long sleeps.
- [x] Oversized pre-write requests leave the stream usable; partial-write/receive
  interruption does not. No timeout produces an automatic retry.
- [x] Existing tests remain meaningful; safe public mappings/logging avoid source
  frames, arbitrary keys and paths.
- [x] Documentation marks these exact additions as implemented only when they are.

## Out of scope

Production accept loop, CLI command parsing, configuration startup, real event
subscription/production, hardware methods, version negotiation beyond v1 rejection,
changing error-code strings, and a generic routing/plugin framework.

## Verification and handoff

Run shared protocol/client/codec suites plus the workspace checks. Test peers use
temporary sockets and bounded owned futures, not real services. Follow the
[common implementation workflow](./README.md#common-workflow-for-each-package),
including optimization, three review passes and an uncommitted reviewer handoff.

**Done means:** F02 and F03 can reuse exact production protocol and client rules
without reopening timeout, queue, status-shape or malformed-envelope decisions.

## Implementation evidence

See the [IPC implementation notes](../../design/ipc.md#issue-25-library-contracts)
and [test inventory](../../tests/ipc.md#issue-25-foundation-safeguards).
At the F01 handoff the daemon still bound without serving. F02 now supplies
unknown-method dispatch, server admission/deadlines and enforcement of close
outcomes. At the F01 handoff the CLI remained a placeholder; F03 now supplies
verified CLI integration in the working tree. F01 itself supplies
reusable validation, types and client policies only.
