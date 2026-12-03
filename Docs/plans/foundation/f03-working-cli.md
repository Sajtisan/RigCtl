# F03 — Implement the initial CLI and daemon status command

**Status:** Implemented and verified in working tree · **Milestone:** v0.1 Foundation

[Completion plan](./README.md) · [Previous](./f02-serving-daemon.md) · [Next](./f04-startup-configuration.md)

## Problem and outcome

At the issue baseline the executable printed a placeholder even though transport
and output helpers existed.
Use clap to implement the [chosen command contract](./README.md#cli-contract),
including real `rigctl status` against the daemon and local-only version/help.

## Dependencies and work

Depends on F01/F02. Reuse the existing client and output/error helpers. Keep
hardware logic and config/profile parsing entirely out of the CLI.

- Add `status`, local `version`, global JSON/verbose flags and normal help/version.
- Remove the successful no-command placeholder; missing/invalid command is usage.
- Use the deadline-bounded standard-XDG client path; never start the daemon or
  retry a request. Human status must clearly show degraded configuration.
- Validate status result shape instead of printing malformed peer data as success.
- Preserve machine stdout and structured stderr, and distinguish local usage from
  daemon `invalid_request`. Handle non-UTF-8 OS arguments without panic.
- Add only necessary clap/runtime features and review lockfile changes; do not
  install wrappers, change the daemon unit or introduce a new shared core crate.

## Acceptance criteria

- [x] Actual client and daemon executables exchange `system.status` in isolated
  XDG environments; JSON stdout equals the result object, excluding the IPC envelope.
- [x] `status --json` and `--json status` work; verbose combinations change only
  safe stderr diagnostics, never result schema or exit mapping.
- [x] `version`/`version --json`, `--version`, and all help paths work without any
  runtime directory or daemon. Help lists only implemented commands.
- [x] Help/version text plus JSON follows the explicit conventional-text exception
  in the plan. JSON usage errors stay structured and on stderr.
- [x] Missing command, unknown option/command, malformed combinations and invalid
  OS input fail with exit 2, not panic or successful placeholder output.
- [x] Missing/refused/disconnected daemon is exit 3; timeout, permission, protocol,
  malformed result and output failures are exit 1; success is exit 0.
- [x] Unknown daemon error codes/details are preserved; no private transport text,
  payloads, source configuration or paths leak into diagnostics.
- [x] Stalled/malformed fake peers demonstrate actual process timeout/error behavior,
  while a real-daemon process test proves the successful path.
- [x] Tests prove the CLI does not spawn/manage a daemon or open config/profile files.
- [x] Startup/command examples distinguish development operation from future
  mouse, keyboard, EQ, Crusher and profile commands.

## Verification evidence

Each numbered criterion above maps to an executed test. Full listings live in the
[test inventories](../../tests/README.md); the workspace run is 184 ordinary tests
plus one ignored journal probe.

1. **Real client/daemon exchange.**
   `rigctld/tests/cli_process.rs::actual_cli_queries_daemon_and_survives_same_path_restart`
   runs the real `rigctl` against the real `rigctld` in a parent-owned `TempDir`
   with child-only XDG variables. Its `assert_status` parses stdout as
   `rigctl_ipc::SystemStatus` and compares it with the bare result object after
   normalizing `uptime_ms`, so no envelope key reaches stdout.

2. **Flag order and verbose combinations.**
   `rigctl/tests/cli_process.rs::status_json_preserves_result_and_global_flags`
   runs four `--json`/`--verbose` orders, asserting exit 0, byte-identical
   stdout, empty stderr unless `--verbose`, and no fixture path in stderr. The
   same four orders run against the real daemon in
   `actual_cli_queries_daemon_and_survives_same_path_restart`, where
   `assert_status(.., verbose)` shows that only stderr changes.

3. **Local version and help.**
   `rigctl/tests/cli_process.rs::local_version_and_help_do_not_need_runtime_directory`
   removes or invalidates `XDG_RUNTIME_DIR`, then runs nine help/version vectors
   asserting exit 0 with text stdout, and parses the `Commands:` section as
   exactly `["status", "version"]`.

4. **Conventional-text exception and structured JSON usage errors.**
   `rigctl/src/cli.rs::tests::help_and_version_are_text_even_in_json_mode`;
   `local_version_and_help_do_not_need_runtime_directory` additionally asserts
   `serde_json::from_slice(stdout).is_err()` for `--json --help` and
   `--json --version`;
   `rigctl/tests/cli_process.rs::usage_flags_and_non_utf8_are_classified_without_panics`
   asserts the structured `invalid_request` object on stderr with empty stdout.

5. **Exit 2 for usage and invalid OS input.**
   `usage_flags_and_non_utf8_are_classified_without_panics` covers twelve
   malformed argument vectors and six non-UTF-8 vectors, all exit 2 with empty
   stdout and no panic; `rigctl/tests/errors.rs::executable_usage_keeps_streams_separate`
   repeats the stream separation at the errors harness;
   `rigctl/src/cli.rs::tests::parser_definition_is_consistent` checks the clap
   definition itself.

6. **Exit 0/1/2/3 mapping.**
   Exit 3: `missing_and_refused_daemon_do_not_create_socket`,
   `errors_protocol_disconnect_and_timeout_are_sanitized` (disconnected), and
   `rigctl/tests/errors.rs::unavailable_transport_renders_with_exit_three`.
   Exit 1: the stalled timeout in `errors_protocol_disconnect_and_timeout_are_sanitized`,
   `daemon_public_error_codes_are_operation_failures_with_details` for
   `permission_denied`/`timeout`/`invalid_request`, the malformed and
   protocol-mismatch replies, `rigctl/tests/errors.rs::output_write_and_flush_failures_are_reported`,
   and `rigctl/src/cli.rs::tests::output_failures_include_help_and_verbose_diagnostics`.
   Exit 0: `status_json_preserves_result_and_global_flags` and
   `degraded_status_is_success_and_renders_error`.

7. **Error preservation and diagnostic hygiene.**
   `errors_protocol_disconnect_and_timeout_are_sanitized` asserts that an unknown
   `future_code` with `details` is echoed verbatim while `SECRET` payloads and the
   fixture path never appear in stderr.
   `rigctl/tests/errors.rs::transport_errors_are_sanitized_and_classified` and
   `human_and_json_errors_go_only_to_stderr` cover transport-to-public mapping,
   and `rigctl/src/cli.rs::tests::human_peer_text_cannot_inject_terminal_controls`
   covers peer text.

8. **Stalled and malformed peers, plus the real success path.**
   `Fixture::exchange(…, stall = true)` inside
   `errors_protocol_disconnect_and_timeout_are_sanitized` waits up to eight seconds,
   asserts exit 1 with a structured `timeout` error, and confirms the CLI closed the
   socket. The five-reply loop covers bad JSON, wrong version/id/status and a
   missing result. The real success path is
   `actual_cli_queries_daemon_and_survives_same_path_restart`.

9. **No daemon spawning and no config/profile reads.**
   `rigctl/tests/cli_process.rs::unavailable_status_does_not_invoke_daemon_or_service_commands`
   installs PATH shims for `rigctld`, `systemctl` and `service` that would leave a
   marker; none is written.
   `local_and_status_commands_do_not_open_config_or_profile_files` places inotify
   `IN_ACCESS`/`IN_OPEN` watches on config and profile paths and observes no events.
   `missing_and_refused_daemon_do_not_create_socket` shows the CLI never creates
   the socket itself.

10. **Examples distinguish development operation from future commands.**
    `Docs/design/project-plan.md` splits the CLI example block into implemented
    (`status`, `version`) and planned hardware commands;
    `Docs/design/technical-stack.md` marks the remaining examples "planned, not
    implemented"; `Docs/development/README.md` documents the development
    `cargo run` flow; and `Docs/development/troubleshooting.md` states that
    hardware-command examples remain future work.

## Out of scope

Hardware commands, arbitrary IPC/raw payload commands, public socket flags,
profile/config CRUD, watch/subscription commands, shell completion generation,
daemon lifecycle management and release packaging.

## Verification and handoff

Use the shared process guard; parent-owned TempDirs and child-only environments
isolate both binaries. Add bounded test peers for failure paths, not installed
services. Follow the [common workflow](./README.md#common-workflow-for-each-package).

**Done means:** a user can finally query the actual daemon from `rigctl` and rely
on its machine output and process status in scripts.
