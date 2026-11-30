# F05 — Verify and document the completed Foundation flow

**Status:** Issue draft; not implemented · **Milestone:** v0.1 Foundation

[Completion plan](./README.md) · [Previous](./f04-startup-configuration.md)

## Problem and outcome

The original backlog ended with isolated components. This final package requires
observable application-level evidence and reconciles every Foundation claim with
the implementation, so milestone closure cannot repeat that gap.

## Dependencies and work

Depends on F03/F04, which include F01/F02; reuse #10/#11 service/test infrastructure.

- Add a full-executable integration suite launching actual `rigctld` and `rigctl`
  with parent-owned temporary HOME/XDG trees. Query readiness by successful status,
  not a socket pathname or sleeps. Use bounded process guards and owned peer tasks.
- Exercise normal status/local commands and the failure/admission/configuration
  matrix in the [completion gate](./README.md#verification-and-completion-gate).
- Prove signal shutdown and restart while clients are idle, partial, blocked or
  admitted. No remaining task may retain a client socket after application teardown.
- Extend the development install/update/remove guide to include both release
  binaries. Keep existing guards against overwriting unrelated installations and
  using manager PATH. No new service restart/hardening/enablement policy.
- Extend the opt-in temporary service procedure to execute the real CLI against
  the isolated daemon. Native and formatted journal duplicates remain expected;
  no normal service/process is stopped or replaced.
- Update README, current status tables, decisions, troubleshooting and test inventory
  from actual results. Remove stale claims such as client correlation being untested
  or the CLI remaining a placeholder once those are no longer true.
- Record each excluded capability with its next owning milestone. Do not silently
  count event/state/hardware placeholders as implemented Foundation work.

## Acceptance criteria

- [ ] Every required gate row has a test/procedure and a dated result at an exact
  commit/tree. Where possible, assertions are automated with no systemd dependency.
- [ ] Actual executable-to-executable tests cover healthy/degraded status, local
  version/help, unavailable endpoints, JSON/verbose/errors and all exit categories.
- [ ] Contract tests cover unsupported versions, invalid/duplicate IDs, malformed
  frames, limits, slow clients and successful continued service after failures.
- [ ] Startup/default/reference tests verify no config/profile/state writes and no
  access to real user directories or physical hardware.
- [ ] Shutdown and clean restart pass after failed/stalled clients; existing
  replacement-preservation and error-precedence assertions are retained.
- [ ] Both binary development installation paths and service/CLI commands are
  documented, syntax checked and included in safe removal/update instructions.
- [ ] Isolated service smoke is recorded separately from ordinary tests, with
  external-state cleanup and explicit authorization if it is run. It covers the
  real status command and keeps all normal user resources untouched.
- [ ] Actual login/logout/linger behavior is either explicitly tested by the user
  or still marked unverified; no logout/reboot/session changes are automated.
- [ ] Workspace tests, necessary focused concurrency cases, Clippy, formatting,
  all local links/anchors and tracked/untracked whitespace pass.
- [ ] A named completion evidence table reports core complete/service verified
  separately. No fake pass, stale count or unrecorded ignored test.

## Out of scope

Starting Mouse/EQ/keyboard/Crusher work, creating release packaging or hosted CI,
benchmarking without a performance requirement, installing persistent services,
forcing logout/reboot, automatic stale-socket deletion and generic backend mocks.

## Verification and handoff

No new arbitrary test count is required. Add coverage only for observable gaps,
reuse actual helpers, and follow the [common workflow](./README.md#common-workflow-for-each-package).
Use a separate review-only pass to challenge every claim of completeness.

**Done means:** all automated gate rows pass and service evidence is honestly
recorded. Only then mark v0.1 Foundation complete; do not equate closing drafts or
passing transport-only fixtures with a working application.
