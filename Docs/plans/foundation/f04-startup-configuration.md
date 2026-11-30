# F04 — Load configuration at startup and report reference diagnostics

**Status:** Issue draft; not implemented · **Milestone:** v0.1 Foundation

[Completion plan](./README.md) · [Previous](./f03-working-cli.md) · [Next](./f05-completion-audit.md)

## Problem and outcome

The daemon has working parsing/path/replacement libraries but never reads its
configuration. Load a read-only startup snapshot and expose its actual condition
through the existing status handler, without applying defaults to hardware.

## Dependencies and work

Depends on F02 and original #6/#7/#8. F03 is recommended first for diagnostics.
Implement the [startup contract](./README.md#startup-configuration-contract) and
the final [status states](./README.md#systemstatus-v1).

- Give `Application` explicit ownership of loaded global configuration and reference
  diagnostics. Inject paths/config-loading inputs in tests; never make runtime-only
  test constructors implicitly read real HOME/config/state.
- Preserve existing explicit parser/loader behavior. Add a typed startup outcome so
  genuine missing configuration is distinct from read, permission and parse failures;
  do not classify using strings or a pre-read `exists()` check.
- Add bounded startup document reads: at most 1 MiB each for global and referenced
  mouse documents, excluding no bytes (there is no JSONL newline allowance here).
  Larger documents are controlled document failures, not partial parses. Pure string
  parsers retain their existing contract; document this startup-specific policy.
- Accept regular files and symlinks whose opened referent is regular. Reject
  directories and special files with controlled errors; opening a FIFO must not
  indefinitely hang startup. This is input validation, not a claim to defeat hostile
  concurrent directory replacement. Never disclose resolved private paths.
- Only a genuinely absent global file uses in-memory absent defaults. A dangling
  final symlink is degraded, not an instruction to ignore an existing broken entry;
  typed open failure may be followed by metadata inspection to distinguish it.
- Validate only the configured mouse reference structurally; preserve disabled
  keyboard and deferred EQ references as names, without opening their documents.
- Log configuration source category/outcome and controlled errors, not full documents.
  A degraded daemon stays queryable; no implicit fallback or hardware writes occur.
- Publish immutable snapshot status without reopening files on every query. Restart
  loads changes. Do not add reload/subscription/mutation APIs to this package.

## Acceptance criteria

- [ ] Missing global file/parent yields `defaults`, absent references and no files
  created. A literal `schema_version = 1` file yields `loaded` with absent references.
- [ ] Valid global config is owned by the application and reflected through actual
  status. Modifying/deleting it after startup does not mutate the startup snapshot.
- [ ] Malformed, unknown-version/type/field, invalid-UTF-8, oversized, unreadable,
  nonregular and unresolvable-base cases yield degraded status with safe shared
  errors and no writes. D010 runtime-only availability is preserved.
- [ ] Missing/invalid/unreadable referenced mouse profile marks it `invalid`, retains
  the valid global snapshot and never silently substitutes another profile.
- [ ] A valid mouse reference is `structurally_valid`, not applied/active or verified
  against device limits. Missing optional references remain `not_configured`.
- [ ] Configured keyboard/audio references are `deferred`; deliberately malformed
  files in those namespaces are untouched and never parsed.
- [ ] Regular symlink reads work; dangling symlink, directory and FIFO cases terminate
  predictably without replacing entries. No unsafe path probing or automatic cleanup.
- [ ] New startup size caps have exact-limit/one-byte-over tests and are documented
  separately from existing pure parsing and IPC limits.
- [ ] Runtime remains responsive with unusable HOME/config/state, with explicit
  degraded diagnostics rather than fabricated loaded configuration.
- [ ] Repeated status and clean restart preserve contents/inodes/mode/mtime of all
  existing config/profile files and create no state/cache/data directory.
- [ ] Existing explicit library reads still fail on absent files as before; only the
  new startup policy treats truly optional absence as defaults.
- [ ] No source-error detail, arbitrary key or filesystem path leaks through the new
  startup status/logging boundary.

## Out of scope

Hardware initialization/application, semantic/device capability acceptance,
keyboard/EQ payloads, live reload, config/profile mutation or CRUD, state-file
schemas, migration, watch loops and automatic directory creation.

## Verification and handoff

Use injectable loaders for deterministic permission/read failures; use actual
temporary files for content preservation and process startup/status tests. Adjust
prior placeholder/quiet-output tests to assert the chosen real loading behavior,
not to conceal errors. Follow the [common workflow](./README.md#common-workflow-for-each-package).

**Done means:** production status never reports `not_loaded`, configuration
problems remain visible, and the foundation has no startup file-writing side effect.
