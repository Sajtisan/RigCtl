# F03 — Implement the initial CLI and daemon status command

**Status:** Issue draft; not implemented · **Milestone:** v0.1 Foundation

[Completion plan](./README.md) · [Previous](./f02-serving-daemon.md) · [Next](./f04-startup-configuration.md)

## Problem and outcome

The executable prints a placeholder even though transport and output helpers exist.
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

- [ ] Actual client and daemon executables exchange `system.status` in isolated
  XDG environments; JSON stdout equals the result object, excluding the IPC envelope.
- [ ] `status --json` and `--json status` work; verbose combinations change only
  safe stderr diagnostics, never result schema or exit mapping.
- [ ] `version`/`version --json`, `--version`, and all help paths work without any
  runtime directory or daemon. Help lists only implemented commands.
- [ ] Help/version text plus JSON follows the explicit conventional-text exception
  in the plan. JSON usage errors stay structured and on stderr.
- [ ] Missing command, unknown option/command, malformed combinations and invalid
  OS input fail with exit 2, not panic or successful placeholder output.
- [ ] Missing/refused/disconnected daemon is exit 3; timeout, permission, protocol,
  malformed result and output failures are exit 1; success is exit 0.
- [ ] Unknown daemon error codes/details are preserved; no private transport text,
  payloads, source configuration or paths leak into diagnostics.
- [ ] Stalled/malformed fake peers demonstrate actual process timeout/error behavior,
  while a real-daemon process test proves the successful path.
- [ ] Tests prove the CLI does not spawn/manage a daemon or open config/profile files.
- [ ] Startup/command examples distinguish development operation from future
  mouse, keyboard, EQ, Crusher and profile commands.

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
