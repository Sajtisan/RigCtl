# Daemon logging tests

[Back to the test guide](./README.md)

Issue #9's [logging policy](../development/README.md#daemon-logging) is implemented
only in `rigctld`. Ordinary tests need no running journal or hardware.

```bash
cargo test -p rigctld --lib logging::tests --locked
cargo test -p rigctld --test scoped_lifecycle_logging --locked
cargo test -p rigctld --test daemon_process --locked
```

## Isolated subscriber tests

**Source:** [logging.rs](../../crates/rigctld/src/logging.rs)

Thirteen ordinary unit tests inject journal setup failure and capture the production
subscriber's formatted output, including named event fields. They do not replace
the test runner's global subscriber. The global-installation test launches its own
test executable as a child invocation; the child injects journal failure
and installs twice, proving the original subscriber still emits after rejection.
The child uses the same five-second, kill-and-reap guard and temporary-file output
captures as the daemon process suite; timeout diagnostics include both streams.

| Test | Coverage |
| --- | --- |
| `default_filter_is_info_and_unavailable_journal_keeps_diagnostics` | Missing filter defaults to INFO; DEBUG/TRACE excluded; journal setup failure warns and events remain available |
| `global_and_targeted_filters_control_debug_and_trace` | Global DEBUG/TRACE, module TRACE, targeted IPC DEBUG, target-only fallback, unrelated module isolation |
| `empty_and_invalid_filters_use_info_without_echoing_input` | Empty filter, invalid syntax/level and non-Unicode input; INFO fallback, fixed warning, no input echo |
| `off_filters_events_but_not_unavailable_journal_warning` | Explicit OFF suppresses events while the bootstrap warning remains visible |
| `lifecycle_events_are_structured_and_do_not_claim_placeholder_success` | Real temporary listener and orderly cleanup; operation/subsystem/backend fields; no paths or false configuration/hardware success; finite event count |
| `failures_preserve_returns_cleanup_and_sensitive_source_data` | Bind conflict, shutdown timeout; error codes emitted while source error/kind are returned unchanged, socket removed, secret source/path data excluded even at TRACE |
| `diagnostic_write_failure_preserves_operation_error_and_cleanup` | Broken diagnostic writers and unavailable journal do not panic, alter the original operation error, or prevent socket cleanup |
| `simultaneous_shutdown_and_cleanup_failures_are_logged_without_changing_precedence` | Both failures visible, shutdown error retains precedence; no success event or raw secret |
| `global_initialization_is_isolated_and_repeated_installation_is_nonfatal` | Child installs the production subscriber with unavailable journal, warns without panicking on second install, retains first subscriber and stderr stream |
| `scoped_subscriber_receives_shutdown_failure_without_private_data` | Task-scoped subscriber receives controlled shutdown failure while original error and socket cleanup remain intact |
| `scoped_subscriber_receives_cleanup_failure_and_preserves_primary_error` | Task-scoped subscriber receives shutdown and cleanup failures without leaking private data or changing error precedence |
| `scoped_subscriber_survives_caller_cancellation_through_cleanup` | Subscriber remains attached to the lifecycle supervisor after the caller is aborted; shutdown completion and socket cleanup remain observable |
| `startup_configuration_events_report_outcome_without_documents_or_paths` | Full path injection through `start_with_paths`: absent/loaded/degraded outcomes emit one structured event each, degraded carries only a controlled error code, and no path, document contents or field value is echoed |

The two [public scoped lifecycle tests](../../crates/rigctld/tests/scoped_lifecycle_logging.rs)
wrap lifecycle futures with task-scoped subscribers on current-thread and
multithread runtimes. Both require bind, shutdown-start, and completion events,
without installing a global subscriber or holding a thread-local guard across
runtime scheduling.

Synthetic level probes test TRACE filtering without introducing protocol capture.
No raw HID/Bluetooth logger exists. Sensitive-data tests exercise avoidance, not a
universal redactor: future event sites must still deliberately select safe fields.
Signal-registration failures have no injection seam; existing error mapping tests
cover their shared kind-to-code policy. Post-initialization journal delivery errors
cannot be injected through the upstream layer; stderr is always composed alongside
it to retain a separate diagnostic path. Successful global initialization and real
signals are also exercised by the daemon process suite.

## Process and stream behavior

The [daemon process tests](./daemon-lifecycle.md#executable-behavior) retain
the original signal/socket assertions and now expect INFO diagnostics on stderr.
They remove inherited `RUST_LOG` unless explicitly testing an override. New cases
verify OFF cannot suppress the final returned startup error, invalid filters warn
without echoing input or breaking cleanup, and actual global/targeted verbosity
controls implementation events without writing stdout. Existing
[CLI error/output tests](./errors.md) continue to verify result/error stream and
exit contracts. No logging dependency was added to CLI or shared IPC crates.

## Separate real-journal check

One test is ignored by default:

```bash
cargo test -p rigctld --lib logging::tests::real_journal_receives_structured_event --locked -- --ignored --exact --nocapture
```

This requires an accessible journal socket, `journalctl`, and permission to read
the current process's journal entries. It emits one fixed harmless probe through
the real production layer and polls for up to five seconds for MESSAGE,
F_OPERATION and F_SUBSYSTEM using SYSLOG_IDENTIFIER and PID selection. It does not
create or start a systemd unit, and does not verify `--user -u rigctld` or live
following under an installed service. Run separately and report its result rather
than treating the ordinary suite as proof of journal delivery.

On 2026-11-29 the separate check was performed successfully in the implementation
environment: the native fields were read back from the real journal. Issue #10
adds a separate [service verification inventory](./systemd.md) for unit association,
live following, stderr duplication, and lifecycle checks.
