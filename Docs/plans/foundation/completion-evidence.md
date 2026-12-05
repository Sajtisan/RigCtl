# v0.1 Foundation completion evidence

[Foundation plan](./README.md) · [F05 audit](./f05-completion-audit.md) · [Documentation index](../../README.md) · [Decision D021](../../development/decisions.md#d021-foundation-completion-evidence-and-isolated-service-plus-cli-verification)

**Recorded:** 2026-12-05 (UTC) · **Branch:** `29-feature-verify-and-document-the-completed-foundation-flow` · **Base commit:** `3c89426115e94e5b076846a4c59ba5e71b74e123`

**Status:** v0.1 Foundation complete — automated core gates passed and isolated
development service-plus-CLI verified on the working tree identified below
(2026-12-05). Login/logout, linger, and multiple-session behavior remain
unverified; hardware and release integration remain deferred.

## Environment and tooling

| Item | Recorded value |
| --- | --- |
| Date/time captured | 2026-12-05T16:57Z |
| Platform | Linux 6.18.66 x86_64 |
| Rust / Cargo | rustc 1.95.0 (59807616e 2026-04-14), cargo 1.95.0 (f2d3ce0bd 2026-03-21), edition 2024, resolver 3 |
| rustfmt | 1.95.0 from `/nix/store/sc3a1dfya07rzi4pikr488y8y1aifygl-rustfmt-1.95.0/bin` |
| Clippy | 1.95.0 from `/nix/store/jns8kcb5md7991kjxzxy4n0wnjiw34ds-clippy-1.95.0/bin` |
| systemd | 260 (260.5) |
| Test environment | Native Linux, hardware-independent, writable temporary directory, Unix sockets and signals permitted |
| Exclusions | No `AGENTS.md` in the checkout or ancestors; no CI configuration; `/home/sajtisan/libs/prompts/optimize-code.md` excluded by standing user instruction |

The base commit is the last commit before this working-tree evidence; the work is
**not committed, staged, pushed, or released**. Test counts below are observed
results, not targets.

## Working-tree identity

The evidence is bound to the complete working tree, not to the base commit. A
canonical manifest includes every tracked and non-ignored untracked project file.
Each line records `type`, octal mode, SHA-256 of the content (symlinks hash their
target string), and the repository-relative path:

```text
type<TAB>mode<TAB>sha256<TAB>path
```

The manifest is sorted by raw path. It is hashed with SHA-256 to produce the
**Fingerprint** below. The mechanism is reproducible with
`/tmp/opencode/rigctl-f05-manifest.sh` (`--fingerprint` prints only the digest and
the file count). Self-reference rule: when hashing `completion-evidence.md`, any
64-hexadecimal run on a line containing `Fingerprint:` is normalized to 64 zeroes
before hashing, so inserting the recorded digest does not change its own value.
The script also accepts the manifest normal form directly.

- **Fingerprint:** `ca11321a6bb9cb527934fc43c40d96aa0679cde33d85942abb1ed513ec2a3deb`
- **Manifest files:** 98

To reproduce:

```bash
/tmp/opencode/rigctl-f05-manifest.sh --fingerprint
```

## Automated gate rows

All commands ran from the repository root. Platform/tooling is recorded above.

**Test labels used below:** **Test A** =
`actual_cli_queries_daemon_and_survives_same_path_restart`; **Test B** =
`actual_cli_reports_loaded_and_degraded_snapshots_without_writes`. The other F05
tests are always named in full: the local-commands test =
`actual_cli_local_commands_and_endpoint_errors_have_stable_exit_categories`; the
protocol-failures test =
`actual_daemon_protocol_failures_leave_real_cli_status_usable`; the stalled-clients
test = `actual_daemon_stalled_clients_expire_without_blocking_real_cli`; the
signals test =
`actual_daemon_signals_close_idle_partial_and_blocked_clients_before_restart`; and
the real-socket admission test =
`ipc::serving::tests::duplicate_and_excess_requests_close_real_socket_and_preserve_listener`.

| # | Gate | Exact test or procedure | Command | Result and limitation |
| --- | --- | --- | --- | --- |
| G1 | Two actual executables exchange a valid `system.status` on isolated XDG paths | `cli_process::actual_cli_queries_daemon_and_survives_same_path_restart` | `cargo build -p rigctl --bin rigctl --locked` then `cargo test -p rigctld --test cli_process --locked` | **Pass.** Both real binaries; result object validated; same-path restart. Isolated temporary XDG roots, never the developer's. |
| G2 | Human and JSON status are truthful; local version/help need no daemon | Test A human assertions; `actual_cli_local_commands_and_endpoint_errors_have_stable_exit_categories` | `cargo test -p rigctld --test cli_process --locked`; `cargo test -p rigctl --test cli_process --locked` | **Pass.** Human/JSON/verbose separation; local `version`, `--version`, root/command help exit 0; unknown JSON command exits 2. |
| G3 | Absent configuration yields defaults with no writes; valid configuration loads | Test A defaults; `actual_cli_reports_loaded_and_degraded_snapshots_without_writes` (`Loaded`); `startup_process` | `cargo test -p rigctld --test cli_process --test startup_process --locked` | **Pass.** Defaults have null/not-configured references; loaded mouse reference is `structurally_valid`; existing files retain contents/inode/mode/mtime. |
| G4 | Invalid global and missing/invalid mouse references stay diagnosable without writes | Test B scenarios `InvalidGlobal`, `MissingMouse`, `InvalidMouse` | same command | **Pass.** Degraded status exits 0 with `invalid_value` or `invalid_profile`, nullable/populated references and controlled human text; no files created. |
| G5 | Keyboard/EQ references remain inert; no hardware/state support invented | Test B reference states; `startup_process::deferred_namespaces_are_never_opened_by_the_daemon`; status subsystem strings | `cargo test -p rigctld --test cli_process --test startup_process --locked` | **Pass.** Keyboard/audio stay `deferred`/`not_configured`; inotify observes no open; subsystems remain `not_implemented`/`disabled_pending_research`. |
| G6 | Malformed/oversized/slow clients, invalid versions/IDs/params, duplicate IDs and excess connections do not kill or monopolize the daemon | `actual_daemon_protocol_failures_leave_real_cli_status_usable`; `actual_daemon_stalled_clients_expire_without_blocking_real_cli`; `daemon_process` exact-size/oversize/connection-cap; `ipc::serving::tests::duplicate_and_excess_requests_close_real_socket_and_preserve_listener` | `cargo test -p rigctld --test cli_process --test daemon_process --locked`; `cargo test -p rigctld --lib ipc::serving --locked` | **Pass.** Offenders close; CLI status succeeds after each failure; controlled `incomplete_frame_timeout`/`write_failed` diagnostics; real-socket duplicate-outstanding-ID and fifth-admission rejection preserve the listener. |
| G7 | Client queues/deadlines and version checks are exercised; no automatic retries or indefinite waits | `cargo test -p rigctl --lib`; `cargo test -p rigctl --test ipc_client`; `actual_daemon_stalled_clients_expire_without_blocking_real_cli` | `cargo test -p rigctl --lib --locked`; `cargo test -p rigctl --test ipc_client --locked`; `cargo test -p rigctld --test cli_process --locked` | **Pass.** Bounded admission/event caps, injected deadlines, version rejection and real frame/write expiry. The 300-second idle deadline remains covered with paused Tokio time, not a real wait. |
| G8 | Multiple clients and pipelined requests work with correct response IDs | `daemon_process::concurrent_persistent_clients_and_signal_shutdown_allow_restart`; `ipc::serving::tests::pipeline_completes_out_of_order_and_id_can_be_reused_after_write` | `cargo test -p rigctld --test daemon_process --locked`; `cargo test -p rigctld --lib ipc::serving --locked` | **Pass.** Eight concurrent persistent clients with pipelined IDs; out-of-order completion and ID reuse after write. |
| G9 | SIGINT/SIGTERM during idle, partial, blocked output or admitted handler terminates owned tasks and cleans only the owned socket | `actual_daemon_signals_close_idle_partial_and_blocked_clients_before_restart`; `ipc::cancellation_tests` | `cargo test -p rigctld --test cli_process --locked`; `cargo test -p rigctld --lib ipc::serving --locked` | **Pass.** Both signals, live idle/partial/blocked peers, exit 0 within five seconds, socket removed, runtime retained; controlled cancellation tests retain resource-ordering assertions. |
| G10 | Status and restart do not rewrite configuration/profiles or create persistent state | Test A and Test B file-state/tree assertions; `startup_process` | `cargo test -p rigctld --test cli_process --test startup_process --locked` | **Pass.** Contents, inode, mode and mtime preserved; tree gains only runtime directories; no state/cache/data/home roots; restart observes the same snapshot. |
| G11 | Development installation docs include both release binaries and a real status query; normal tests do not install or start services | [Development service guide](../../development/systemd.md); block syntax and refusal guards | `python3 /tmp/opencode/rigctl-f05-check-bash.py Docs/development/systemd.md Docs/tests/systemd.md`; guard exercise below | **Pass as procedure checking.** Both `$HOME/.local/bin/rigctld` and `.../rigctl` are built, inspected, installed, updated and removed; absolute CLI `version`/`status` commands distinguish active service from query readiness. Ordinary tests never install or start a service. |
| G12 | Unit syntax checks and the isolated service-plus-CLI procedure have recorded results or an identified gap | Fenced-block syntax, refusal guards, original-unit static verification, and the recorded live run | `bash -n` over 17 blocks; temp-HOME guards; `systemd-analyze --user verify packaging/systemd/rigctld.service` with a temporary HOME; the authorized isolated run of 2026-12-05 | **Pass.** Syntax, guards and static unit verification pass, and the isolated live service-plus-CLI smoke passed with full cleanup; see [Service smoke](#service-smoke). |
| G13 | Workspace tests, Clippy, format, link/anchor and tracked/untracked whitespace pass | Exact commands and results in [Verification runs](#verification-runs) | see below | **Pass.** 208 ordinary tests, 1 ignored journal probe; Clippy `-D warnings`, `cargo fmt --all --check`, `git diff --check`, local link/anchor and whitespace checks pass. |
| G14 | README, project plan, IPC reference, decisions and test inventory distinguish implemented, planned and deferred behavior consistently | [Documentation reconciliation](#documentation-reconciliation) | reviewed against actual results | **Pass.** Status, counts, exit behavior, startup loading, installation, service evidence and deferrals were reconciled from the recorded results. |

## Verification runs

### Pass 1 — acceptance suites

```text
cargo test -p rigctld --test cli_process --locked                 6 passed, 0 failed
cargo test -p rigctld --test daemon_process --locked             13 passed, 0 failed
cargo test -p rigctld --test startup_process --locked             3 passed, 0 failed
cargo test -p rigctld --test app_lifecycle --locked              16 passed, 0 failed
cargo test -p rigctld --lib ipc::serving --locked                20 passed, 0 failed
cargo test -p rigctl --test cli_process --locked                 10 passed, 0 failed
cargo test -p rigctl --test ipc_client --locked                  13 passed, 0 failed
```

Each acceptance criterion above was checked against the actual assertions, not the
test name alone.

### Pass 2 — correctness, ownership and cleanup

Three consecutive process-suite runs:

```text
run 1: cli_process 6 passed; daemon_process 13 passed; startup_process 3 passed
run 2: cli_process 6 passed; daemon_process 13 passed; startup_process 3 passed
run 3: cli_process 6 passed; daemon_process 13 passed; startup_process 3 passed
```

Focused concurrency reruns with `--test-threads=16`:

```text
cargo test -p rigctld --lib ipc::serving --locked -- --test-threads=16
    20 passed, 0 failed
cargo test -p rigctld --test app_lifecycle --test ipc_server --locked -- --test-threads=16
    app_lifecycle 16 passed; ipc_server 8 passed
cargo test -p rigctl --test ipc_client --test cli_process --locked -- --test-threads=16
    cli_process 10 passed; ipc_client 13 passed
git diff --check
    clean
```

Review confirmed absolute readiness/deadness deadlines, child kill/reap guards,
no detached peers, genuine blocked-output establishment through a ~900 KiB deferred
audio name (drained response shorter than the name and without its final newline),
duplicate-envelope-key versus duplicate-outstanding-ID separation, same-path
restart, retained replacement/error-precedence assertions, and no wire/API/dependency
changes.

### Pass 3 — final automated checks

```text
rm -rf /tmp/opencode/rigctl-f05-fresh-target
CARGO_TARGET_DIR=/tmp/opencode/rigctl-f05-fresh-target cargo test --workspace --locked
    208 passed, 0 failed, 1 ignored
    (no explicit sibling prebuild; workspace selection built both binaries)

cargo test --workspace --locked
    208 passed, 0 failed, 1 ignored

cargo clippy --workspace --all-targets --locked -- -D warnings
    clean

cargo fmt --all --check
    clean

git diff --check
    clean
```

The fresh-target run proves `cargo test --workspace --locked` builds the sibling
`rigctl` needed by the real-pair suite. The ordinary workspace run was repeated
after the documentation edits; documentation does not affect the Rust count.

Link/anchor and whitespace checks are recorded in the next two subsections. External
URLs were counted but not fetched.

### Local link and anchor check

```text
python3 /tmp/opencode/rigctl-f05-check-links.py
    markdown files: 32; local links checked: 438;
    external links not fetched: 19; failures: 0
```

The checker covers tracked and non-ignored untracked Markdown, ignores fenced code,
resolves inline and reference-style links, and matches GitHub-style heading slugs
plus explicit HTML anchors. External URLs are reported as not fetched.

### Tracked and untracked whitespace

```text
python3 /tmp/opencode/rigctl-f05-check-whitespace.py
    git diff --check: clean
    untracked text files checked: 1; failures: 0
```

The check covers whitespace introduced by this change — the tracked diff via
`git diff --check` — plus every non-ignored untracked text file, and allows the
intentional two-space Markdown hard breaks used by the roadmap. Files that
already lacked a final newline at the base commit are pre-existing repository
state and are deliberately not modified by this change.

### Ignored-test accounting

Exactly one ignored test remains, and it is the pre-existing real-journal probe:

```text
rigctld::logging::tests::real_journal_receives_structured_event
```

It is a separate opt-in journal check and is **not** the service smoke, not a
skipped executable test, and not evidence for any gate row above. The live service
smoke is tracked separately under [Service smoke](#service-smoke).

## Installation-procedure checking

This is procedure checking, not live installation evidence. The development guide
was extended to both binaries (`rigctld` and `rigctl`), two-binary update/removal,
absolute-path CLI queries, and a fresh-install refusal guard covering all binary and
unit destinations including dangling symlinks.

```text
python3 /tmp/opencode/rigctl-f05-check-bash.py Docs/development/systemd.md Docs/tests/systemd.md
    fenced bash blocks checked: 17; failures: 0

temporary-HOME guard exercise
    absent destinations accepted
    existing regular file refused for rigctld, rigctl and the unit
    dangling symlink refused for rigctld, rigctl and the unit
    (6 refusal cases)

temporary-HOME static unit validation
    cargo build -p rigctld --release --locked
    systemd-analyze --user verify packaging/systemd/rigctld.service
    STATIC_UNIT_VERIFY_OK
```

The static check uses the original unit and `%h` specifier with a temporary HOME.
It establishes unit syntax and executable-path validity, not service operation.

## Service smoke

**Status: PASS, recorded 2026-12-05.** Authorized by the user during F05
planning ("run the smoke"). Run by the orchestrator against the final working
tree, following [User-service verification](../../tests/systemd.md#separate-live-procedure)
exactly. Environment: systemd 260 (260.5), kernel 6.18.66, normal non-root
account, user manager running.

**Binaries** (release, `--locked`): `rigctld`
`81751f627224c59dd485be91ea0f755bdd79d1fb997a9190ed2e7d58b1ab7a47`, `rigctl`
`5f9d8f1ecfa5d91925c29261b2747daae46111ce3a09189c22f0e0773d3438eb`.

**Unit and isolation:** unique runtime-only unit `rigctl-i29-f05smoke-3.service`
under a unique `/tmp/opencode/rigctl-i29-*` root; unit-local `Environment=`
settings isolated the daemon's runtime, HOME, config, state, cache and data
trees. The invoking shell's real manager environment was unchanged; no
pre-existing installation, process or socket existed (verified before the run).

**Recorded results (2026-12-05T18:16:12+01:00):**

- `systemd-analyze --user verify` on the isolated unit: clean.
- Runtime enable/disable cycle: `is-enabled` reported `enabled-runtime`; the
  runtime-only `default.target.wants` symlink resolved to the temporary unit;
  disable removed it.
- `systemctl --user start`: active/running; `MainPID` owned by the current user
  with `/proc/<pid>/exe` resolving to the copied temporary binary.
- Isolated socket present with runtime directory `0700` and socket `0600`.
- **Readiness through the real CLI**: a bounded loop invoking the copied
  `rigctl status --json` exited `0` with a validated status whose configuration
  state is **`defaults`** (the isolated HOME has no configuration) and
  `protocol_version` 1.
- Human, JSON and verbose queries all exited `0`; success stayed on stdout,
  verbose diagnostics stayed on stderr (`requesting`/`received daemon status`),
  and no artifact contained the temporary root path.
- Journal: bounded wait found the native bind entry (`_TRANSPORT=journal`) with
  `"F_OPERATION":"bind"`, `"F_SUBSYSTEM":"ipc"`, `"F_BACKEND":"unix_socket"`,
  `SYSLOG_IDENTIFIER=rigctld`, `TARGET=rigctld::app`, and a matching
  `_SYSTEMD_USER_UNIT`; the formatted `_TRANSPORT=stdout` duplicate stream was
  present alongside it.
- Manager stop: `inactive`, `Result=success`, `ExecMainStatus=0`, `Daemon
  stopped` in both transports, owned socket removed, isolated runtime directory
  retained.
- Cleanup: unit `not-found`/`inactive`, no surviving process, no runtime unit
  links, no isolated socket, no temporary root. Journal records remain by
  design and are not purged.

**Harness iterations, recorded for honesty.** Two earlier same-day attempts
stopped mid-run on *verification-script* defects, not product failures: the
first used a grep pattern (`F_OPERATION=bind`) that never matches `journalctl
-o json` field rendering, and the second hit a `grep -q` SIGPIPE under
`pipefail`. Every product assertion up to each stop had passed (start,
ownership, permissions, CLI readiness, queries), and both failures exercised
the pre-armed cleanup exactly as designed: unit `not-found`, `Result=success`,
no surviving process, no socket, no links, no temporary root. The two earlier
iterations' cleanup states (unit not-found/inactive, `Result=success`, no
surviving process, no socket, no links, no temporary root) were observed
interactively immediately after each stop, and the smoke script resets its log
file per run, so only the final passing run's log is retained. Those attempts'
journal entries remain under the earlier unique unit names. The
`Docs/tests/systemd.md` procedure was corrected as a result: journal-field
assertions use the quoted JSON form and the bounded wait loop is
`pipefail`-safe.

The completion wording may now be recorded:

> v0.1 Foundation complete — automated core gates passed and isolated development
> service-plus-CLI verified. Login/logout, linger, and multiple-session behavior
> remain unverified; hardware and release integration remain deferred.

## Documentation reconciliation

Updated from actual results while preserving historical evidence:

- `README.md`: implementation/status wording, startup loading, completion evidence link.
- `Docs/plans/foundation/README.md`: status, current tables, 14 gate rows and recorded completion wording.
- `Docs/plans/foundation/f05-completion-audit.md`: implemented status and all 10 acceptance criteria.
- `Docs/design/project-plan.md`: Foundation boundary and separate session verification.
- `Docs/design/ipc.md`: current implementation/evidence and F05 test inventory.
- `Docs/design/technical-stack.md`: removed stale planned-only serving/CLI/startup claims.
- `Docs/development/README.md`: real configuration startup, remaining no-op stages, service and F05 status.
- `Docs/development/troubleshooting.md`: degraded status, exit categories, missing-sibling diagnostic, installed CLI path.
- `Docs/development/systemd.md`: two-binary installation, update, removal and procedure checking.
- `Docs/tests/systemd.md`: F05 isolated service-plus-CLI procedure; preserved the 2026-11-30 entry and noted it lacked CLI readiness.
- `Docs/tests/README.md`, `ipc.md`, `daemon-lifecycle.md`: scenario names/counts (6 executable tests, 14 serving tests, 208 total).
- `Docs/development/decisions.md`: D021, D016 status, index and open-work summary.
- `Docs/README.md`: completion-evidence link.

## Deferred capabilities and environment gaps

- **Login/logout, linger, multiple sessions:** unverified. No session, logout, reboot
  or manager-lifetime change is automated.
- **Isolated live service-plus-CLI smoke:** run and passed 2026-12-05 with full
  cleanup; two same-day harness iterations failed on verification-script defects
  and proved the cleanup discipline (recorded in [Service smoke](#service-smoke)).
- **Persistent installation and package-time enablement:** deferred; installed paths
  are development conventions.
- **Hardware:** mouse, keyboard, Crusher ANC 2 and PipeWire EQ behavior remain
  unimplemented or research-disabled. No hardware-in-the-loop suite exists.
- **Events/subscriptions, active-profile state, live reload and profile mutation
  commands:** deferred to their owning milestones.
- **Crash/stale-socket recovery, restart/backoff, hardening and release packaging:**
  deferred.
- **300-second idle deadline:** covered with paused Tokio time, not a real long wait.
- **Journal delivery under outage and logout-time manager shutdown:** not verified.
