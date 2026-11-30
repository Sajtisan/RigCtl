# F02 — Serve bounded IPC requests and implement system.status

**Status:** Issue draft; not implemented · **Milestone:** v0.1 Foundation

[Completion plan](./README.md) · [Previous](./f01-protocol-and-client.md) · [Next](./f03-working-cli.md)

## Problem and outcome

`rigctld` binds a listener but never accepts requests. Add the real serving path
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
