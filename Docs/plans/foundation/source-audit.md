# Foundation planning source audit

**Reviewed:** 2026-11-30 · [Plan](./README.md)

All preexisting repository Markdown documents were reviewed, alongside original
issues #1–#11, current CLI/daemon/transport/configuration code, workspace manifests,
the development service unit and GitHub issue/PR state. This planning change adds
no production code, runs no hardware experiments and changes no service state.

## Document inventory

| Preexisting document | Relevant evidence and planning consequence |
| --- | --- |
| [Root README](../../../README.md) | v0.1 scope and fixed targets; keep hardware support explicitly planned |
| [Documentation index](../../README.md) | Add one navigation entry for the completion plan |
| [Project plan](../../design/project-plan.md) | CLI/daemon goals exceed original skeleton issues; add an explicit Foundation finish line |
| [Technical stack](../../design/technical-stack.md) | Preserve crate ownership, clap choice, XDG/schema/errors and hardware safety |
| [IPC reference](../../design/ipc.md) | Preserve v1 JSONL shapes/size/IDs; settle remaining method, timeout and limit policy |
| [Developer guide](../../development/README.md) | Existing libraries are not wired to startup/CLI; document current versus planned behavior |
| [Decision log D001–D015](../../development/decisions.md) | Preserve history; extend D002's deliberate bind-only scope and D003's placeholders through a new planned decision |
| [Development service](../../development/systemd.md) | Keep fixed binary path, opt-in lifecycle and documented stderr duplication; F05 installs both binaries |
| [Troubleshooting](../../development/troubleshooting.md) | Current no-response behavior is expected today; replace only when real dispatch lands |
| [Hardware research index](../../hardware/README.md) | Evidence labels and fixtures; no hardware assumption becomes Foundation support |
| [Mouse research](../../hardware/mouse.md) | No recorded capability experiments here; no premature device validation/application |
| [Keyboard research](../../hardware/keyboard.md) | Unmapped protocol; preserve user-selected disablement |
| [PipeWire EQ research](../../hardware/pipewire-eq.md) | Prototype required before schema; no version-only audio parser |
| [Crusher research](../../hardware/crusher-anc2.md) | Separate headset control; preserve disabled-pending-mapping decision |
| [Fans research](../../hardware/fans.md) | Explicitly later and privilege design unknown |
| [Test inventory](../../tests/README.md) | 114 ordinary tests + ignored journal probe; test count is not a completion definition |
| [Foundation test audit](../../tests/foundations.md) | Concrete helper reuse and production gaps; extend actual executables rather than add generic mocks |
| [IPC tests](../../tests/ipc.md) | Correlation/interleaved events already tested; version policy/admission/dispatch need production coverage |
| [Error tests](../../tests/errors.md) | Preserve string codes, optional details, safe mappings, stdout/stderr and exit meanings |
| [Configuration tests](../../tests/config.md) | Read-only strict parsing and validated replacement already exist; keep those assertions |
| [Path tests](../../tests/paths.md) | Preserve lazy per-base resolution and user-data isolation; startup degradation must not require HOME/state |
| [Lifecycle tests](../../tests/daemon-lifecycle.md) | Socket identity, signals and shutdown errors; extend to client tasks without weakening cleanup |
| [Logging tests](../../tests/logging.md) | Nonfatal logging, filtering, sensitive-data avoidance and separate journal probe |
| [Service tests](../../tests/systemd.md) | Isolated service evidence is real; actual login/logout remains unverified and user-controlled |

## Reconciled gaps and contradictions

1. **Closed backlog versus finished milestone:** original #1–#11 deliver tested
   components. The executable path and configuration startup are missing. F01–F05
   provide a gate based on real behavior.
2. **Stale IPC test claim:** the IPC implementation table still calls out-of-order
   correlation/event buffering untested, although #11 covers them. Correct the
   current-status wording now; production limits/version/dispatch remain planned.
3. **Placeholder state restoration:** no real applied hardware state exists. Keep
   state schema/persistence with first verified subsystem application; do not add
   an empty state file just to fill a stage.
4. **Event subscriptions:** v1 describes future exact-name subscriptions, but no
   producer exists. Keep shapes and client interleaving; do not claim subscription
   support. The first real producer owns its activation and delivery policy.
5. **Configuration failure behavior:** distinguish absent defaults from degraded
   invalid/unreadable configuration, retain diagnostic availability, and prevent
   future hardware operations from treating invalid config as permission to apply.
6. **Hardware-stage permissions in Phase 1:** no HID/udev/fan permission is needed
   for Foundation's no-hardware status flow. Verify actual permissions with the
   owning subsystem and keep the daemon unprivileged.
7. **Roadmap order disagreement:** README lists Mouse → Keyboard → Audio, while the
   detailed phases list Mouse → Audio → Keyboard; D008 leaves order unsettled.
   This plan chooses only Mouse research as the next action after Foundation.
   Preserve keyboard/Crusher disablement and the separate EQ prototype. Do not
   silently reorder later releases while completing an infrastructure milestone.
8. **Service availability and readiness:** `Type=exec` is execution only. A successful
   status exchange supplies application readiness evidence; no systemd notify or
   production restart policy is added.
9. **Stale implementation notes:** project/stack prose still called persistence
   and development service instructions future work after #8/#10. Correct those
   factual notes while retaining deferred release packaging/session validation.

## Planning validation

Read the plan against three independent questions: does it cover every known
Foundation gap; do its contracts fit existing code/decisions without fake hardware;
and can each package be implemented/tested with concrete acceptance criteria?
Final planning checks cover links/anchors, JSON examples, issue-draft dependencies,
whitespace, preservation of all preexisting files and unchanged production code.
No implementation test count is claimed for planning-only changes.

Final planning checks passed on 2026-11-30: 311 local file/heading links, seven
parseable JSON examples, five issue drafts, and tracked/untracked whitespace.
The diff contains only Markdown: seven existing documents updated and seven
planning documents added. Rust tests were not rerun because no implementation,
dependency, unit or test code changed. No commits or publication were performed.
