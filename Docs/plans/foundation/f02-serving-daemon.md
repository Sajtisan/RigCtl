# F02 — Serve bounded IPC requests and implement system.status

**Status:** Implemented in working tree; review remediation verified · **Milestone:** v0.1 Foundation

[Completion plan](./README.md) · [Previous](./f01-protocol-and-client.md) · [Next](./f03-working-cli.md)

## Problem and outcome

The pre-F02 `rigctld` bound a listener but never accepted requests. F02 adds the real serving path
using F01's validated envelopes and truthful read-only status contract. This is
the first production handler, not evidence of hardware support.

## Dependencies and work

Depends on F01 and original #4/#9. Preserve `Application` ownership, signal setup,
structured errors/logging, runtime permissions, and identity-aware socket cleanup.

- Own the accept loop, connection readers, handlers and single writers with bounded
  task/queue lifetime. Implement all [resource defaults](./README.md#selected-ipc-behavior).
- Install only `system.status`; params must be empty. Report daemon package version,
  protocol version, monotonic uptime, `not_loaded` configuration and truthful
  unimplemented/research-disabled subsystem states.
- Use production validators for errors and isolate malformed, slow, disconnected
  or excessive clients from other connections and the listener.
- Preserve persistent connections and multiple outstanding request IDs without
  requiring response order. Unknown/uninstalled methods return `invalid_request`.
- Stop accepting first on shutdown; cancel and join owned client/request work,
  apply the bounded drain policy, and clean the socket after clients stop.
- Keep logs bounded to useful lifecycle/failure events; no raw request logging,
  hardware detection, spin loops, detached work or per-request idle polling.

## Acceptance criteria

- [ ] The production executable returns the specified `system.status` result over
  the standard Unix socket; tests inject runtime paths without changing parent env.
- [ ] Empty status params succeed; extra/malformed params and unknown methods yield
  a correlated structured error, then a later valid request still succeeds.
- [ ] Unsupported versions produce v1 `protocol_mismatch` with supported versions.
- [ ] Missing/invalid/ambiguous IDs and malformed/oversized input close only that
  connection, including exact-size boundary tests.
- [ ] Concurrent clients, persistent pipelining, duplicate in-flight IDs and ID reuse
  obey F01/F02 contracts. Controlled test handlers may block to expose admission
  behavior; no fake method is installed in production.
- [ ] Connection/request/output bounds, incomplete-frame and idle/write/handler
  deadlines are exercised with injected test limits and deterministic coordination.
- [ ] Excess connections cannot exhaust tasks; a later normal client can recover
  after occupied slots are released.
- [ ] SIGINT/SIGTERM with idle clients, partial frames, blocked handlers and stalled
  readers terminates all owned work within the drain policy and permits restart.
- [ ] Fatal accept failures are reported nonzero without deleting replacement
  filesystem objects or spinning; ordinary client failures do not stop the daemon.
- [ ] Status opens no configuration/profile/state files and performs no device I/O.
- [ ] Existing logging tests are updated for actual serving events without losing
  secret-avoidance, original-error or cleanup assertions.

## Out of scope

Configuration loading (F04), new CLI commands (F03), event subscriptions,
hardware routing/registries, persistent state, automatic stale-socket removal,
systemd readiness notifications, automatic restarts and production hardening.

## Verification and handoff

Add full daemon-process raw-socket tests and application-level controlled handlers.
Use five-second test guards with shorter injected production deadlines where needed;
do not wait 300 seconds to prove idle expiry. No live user service is required.
Follow the [common workflow](./README.md#common-workflow-for-each-package).

**Done means:** the actual daemon can be queried and shut down reliably without
hardware; binding an endpoint is no longer mistaken for serving it.

## Implementation evidence (2026-12-02)

The live [issue #26](https://github.com/Sajtisan/RigCtl/issues/26), its pinned
F02 document at `f800ce358670844ec86ef7a8acc5a22846bcca4a`, and that ref's
linked IPC resource contract were read directly. The local F02 contract matches;
F01's intervening implementation changes status descriptions, not selected
limits or policies. No baseline exception is taken.

`ipc/serving.rs` owns acceptance, one persistent reader and serialized writer per
connection, bounded request tasks/response and acknowledgement queues, admission
through full writes, and cancellation/joining before application socket cleanup.
Only `system.status` is installed; its handler constructs typed in-memory data
without configuration, state, or device access.

`ipc/serving_tests.rs` uses controlled handlers, bounded duplex streams, paused
Tokio time and injected connection admission to cover out-of-order completion,
ID reuse/duplicates, admission through stalled writes, frame/idle/handler/write
deadlines, task cancellation, one-second forced draining, and fatal accepts with
original-error/replacement-object preservation. `tests/daemon_process.rs` covers
the real executable, recoverable errors, exact 1 MiB payloads, malformed-client
isolation, concurrent persistent clients, SIGINT/SIGTERM and same-path restart.
Blocked handlers/writers and fatal accept failures are injected library tests,
not production-only methods or OS fault injection into the executable.

The original implementation handoff reported workspace tests, build, all-target
checks, formatting and strict Clippy passing; those results do not verify the
subsequent cancellation remediation.
The existing real-journal probe remains ignored; no service/hardware probe is
claimed. See the implementation handoff for exact command results. CLI (F03),
configuration loading (F04), and the Foundation completion audit (F05) remain open.

Cancellation of the running application, while its Tokio runtime remains alive
and driven, now requests asynchronous teardown of owned connection and request
work before socket cleanup. A lifecycle supervisor retains ownership through
the bounded drain; controlled destructors and public direct-drop regressions
verify resource ordering and restart.
Runtime destruction or a process crash cannot guarantee asynchronous teardown.
This is lifecycle remediation, not a new feature.

### Remediation verification (2026-12-02)

Against the working tree based on `f71eeaa`:

- `cargo test --workspace --quiet`: 164 passed, one real-journal probe ignored.
- Cancellation (6), serving (13), lifecycle (16), and daemon-process (13) suites
  each passed ten repeated runs, including the oversized-frame diagnostic.
- Workspace all-target checks, build, formatting and strict all-target Clippy pass.
- Tracked and untracked Rust whitespace checks pass.

The oversized-frame path retains typed failures and emits a controlled diagnostic;
ordinary idle expiry remains quiet. Test-local task guards abort on unwind and
successful test paths join their serving work. No live journal, service-manager,
or hardware validation was performed.

The subsequent scoped-subscriber fix attaches the caller's tracing dispatcher to
the lifecycle supervisor without changing global subscriber policy. Two public
integration tests (current-thread and multithread runtimes) failed before that
fix and pass afterward. Three logging unit tests cover scoped failure diagnostics,
privacy/error precedence, and subscriber retention after caller cancellation.
The updated workspace suite passes 169 ordinary tests with one journal probe
ignored; scoped integration, scoped logging, cancellation, lifecycle, and process
suites each passed ten consecutive runs. All-target checks, build and strict
Clippy pass.
