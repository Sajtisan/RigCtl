# F04 — Load configuration at startup and report reference diagnostics

**Status:** Implemented and verified in working tree · **Milestone:** v0.1 Foundation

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

- [x] Missing global file/parent yields `defaults`, absent references and no files
  created. A literal `schema_version = 1` file yields `loaded` with absent references.
- [x] Valid global config is owned by the application and reflected through actual
  status. Modifying/deleting it after startup does not mutate the startup snapshot.
- [x] Malformed, unknown-version/type/field, invalid-UTF-8, oversized, unreadable,
  nonregular and unresolvable-base cases yield degraded status with safe shared
  errors and no writes. D010 runtime-only availability is preserved.
- [x] Missing/invalid/unreadable referenced mouse profile marks it `invalid`, retains
  the valid global snapshot and never silently substitutes another profile.
- [x] A valid mouse reference is `structurally_valid`, not applied/active or verified
  against device limits. Missing optional references remain `not_configured`.
- [x] Configured keyboard/audio references are `deferred`; deliberately malformed
  files in those namespaces are untouched and never parsed.
- [x] Regular symlink reads work; dangling symlink, directory and FIFO cases terminate
  predictably without replacing entries. No unsafe path probing or automatic cleanup.
- [x] New startup size caps have exact-limit/one-byte-over tests and are documented
  separately from existing pure parsing and IPC limits.
- [x] Runtime remains responsive with unusable HOME/config/state, with explicit
  degraded diagnostics rather than fabricated loaded configuration.
- [x] Repeated status and clean restart preserve contents/inodes/mode/mtime of all
  existing config/profile files and create no state/cache/data directory.
- [x] Existing explicit library reads still fail on absent files as before; only the
  new startup policy treats truly optional absence as defaults.
- [x] No source-error detail, arbitrary key or filesystem path leaks through the new
  startup status/logging boundary.

## Verification evidence

Each numbered criterion above maps to an executed test. Full listings live in the
[test inventories](../../tests/README.md); the workspace run is 202 ordinary tests
plus one ignored journal probe. The startup outcome is the closed sum type
`StartupConfiguration` from [decision D020](../../development/decisions.md#d020-read-only-startup-configuration-snapshot),
and the daemon binary reaches only loading constructors.

1. **Absence means defaults; a minimal document means loaded.**
   `rigctld/tests/startup.rs::absent_global_configuration_is_defaults_with_absent_references_and_no_files`
   and `valid_documents_are_loaded_with_classified_references`. The real binary
   reports `defaults` in `rigctld/tests/daemon_process.rs` and
   `rigctld/tests/cli_process.rs`, whose isolated environments contain no
   configuration.

2. **Application ownership and snapshot immutability.**
   `Application` owns `StartupConfiguration` (`crates/rigctld/src/app.rs`); the
   serving closure publishes `status()` and no query reopens a file.
   `rigctld/tests/startup_process.rs::startup_snapshot_survives_edits_and_restart_observes_them`
   edits the document between queries and restarts, and
   `repeated_status_and_clean_restart_preserve_existing_files` restarts in place.

3. **Every unusable document degrades with a controlled error.**
   `unusable_global_documents_degrade_without_knowable_references` (malformed,
   unknown version, wrong type, unknown field),
   `invalid_utf8_documents_degrade_without_exposing_contents`,
   `startup_reads_fail_exactly_one_byte_over_the_document_limit` (oversized),
   `injected_failures_classify_without_filesystem_assumptions` (permission and
   read failures injected without filesystem assumptions),
   `nonregular_entries_fail_controlled_and_cannot_hang_startup`,
   `unresolvable_bases_degrade_without_requiring_home`, and the extended
   `daemon_process.rs::socket_startup_does_not_require_config_or_state_bases`
   for the D010 binary path.

4. **A failing mouse reference degrades while retaining the global snapshot.**
   `startup.rs::failing_mouse_references_degrade_but_retain_the_global_snapshot`
   covers the absent, structurally invalid and malformed cases, and the process
   test above observes the same classification after an edit and restart.

5. **Structural validation only.**
   `valid_documents_are_loaded_with_classified_references` asserts
   `structurally_valid` for a validated profile; no code path exists that applies
   a profile, and the missing-reference cases assert `not_configured`.

6. **Deferred namespaces are never opened.**
   `startup.rs::deferred_namespaces_are_never_read_even_when_malformed` proves no
   degradation from deliberately malformed keyboard/audio documents, and
   `startup_process.rs::deferred_namespaces_are_never_opened_by_the_daemon`
   places inotify `IN_ACCESS`/`IN_OPEN` watches on those directories across
   queries and a restart.

7. **Symlinks, directories and FIFOs.**
   `regular_symlinks_to_documents_load`,
   `dangling_final_symlinks_degrade_rather_than_read_as_absent`, and
   `nonregular_entries_fail_controlled_and_cannot_hang_startup`; opening is
   non-blocking and the opened referent is classified after open, so no entry
   is replaced or cleaned up.

8. **The startup size cap is a separate boundary.**
   `startup_reads_fail_exactly_one_byte_over_the_document_limit` proves exactly
   1 MiB still reaches parsing while one byte over is a controlled failure, for
   the global document and an oversized referenced mouse profile. D020 records
   the boundary separately from the equal-sized IPC frame limit.

9. **Usable runtime without usable bases.**
   `unresolvable_bases_degrade_without_requiring_home` at loader level and the
   extended `socket_startup_does_not_require_config_or_state_bases`, which now
   also asserts a degraded yet queryable status over the socket.

10. **Files and directories are preserved.**
    `startup_process.rs::repeated_status_and_clean_restart_preserve_existing_files`
    compares contents, inode, mode and mtime of every pre-existing file across
    repeated queries and a clean restart, and compares the whole temporary tree
    before and after: only the daemon's own runtime directory appears.

11. **Explicit reads keep their failures.**
    `rigctld/tests/config.rs` already asserts `read_config` and
    `read_mouse_profile` fail on absent files; those suites are unchanged, and
    only the startup loader maps genuine absence to defaults.

12. **No leaks through the new boundary.**
    Controlled messages and `document`/`reason` details only
    (`startup.rs::reason` helper); `invalid_utf8_documents_degrade_without_exposing_contents`;
    `logging.rs::startup_configuration_events_report_outcome_without_documents_or_paths`
    asserts the structured outcome events contain neither paths nor document
    contents; the existing `daemon_process.rs` SECRET assertions are unchanged.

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
