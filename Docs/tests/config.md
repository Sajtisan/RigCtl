# Configuration structural tests

Run `cargo test -p rigctld --test config --locked` (13 tests).
Profile-name tests are described in [XDG paths](./paths.md#profile-filenames-issue-7).

| Test | Contract |
| --- | --- |
| `valid_global_document_keeps_subsystem_references_separate` | All three default references, including the same name across kinds |
| `absent_optional_tables_and_references_mean_no_default` | Only documented in-memory defaults, including empty tables |
| `mouse_identity_comes_from_filename_and_integer_fields_are_preserved` | Filename identity and required integer values; structural success is not hardware validation |
| `malformed_toml_is_rejected_in_each_defined_schema` | Broken syntax, repeated keys/tables |
| `versions_are_required_integer_one_before_structure_validation` | Missing/unsupported versions and invalid types |
| `unknown_and_embedded_payload_fields_are_rejected` | Unknown root/nested fields, duplicate identity, embedded subsystem content |
| `mouse_fields_are_required_and_never_defaulted` | Missing DPI and polling rate |
| `invalid_types_are_rejected_without_coercion` | String, float, boolean, array, table and date values |
| `references_require_valid_profile_names_and_string_types` | All subsystem references follow name/type rules |
| `profile_parser_rejects_paths_extensions_and_duplicate_identity` | Single lowercase `.toml` filename; no duplicate name field |
| `deferred_subsystem_references_do_not_load_or_modify_profiles` | Keyboard/audio references remain inert even when target files contain invalid data |
| `public_errors_have_controlled_context_and_round_trip` | Shared error JSON and controlled context without source values/keys |
| `reads_preserve_files_and_defaults_never_create_missing_profiles` | Temporary injected XDG paths; no creation on missing files; content, inode, mode and modification-time preservation; invalid UTF-8/document preservation |

Tests use in-memory strings and temporary directories, never actual user config,
hardware, OpenRazer, or PipeWire. Reference existence is not checked by structural
parsing, and no loader creates missing references. The daemon startup loader
wires these APIs read-only; see [Startup loading](#startup-loading-issue-28).
Keyboard profile parsing is disabled pending device
mapping. PipeWire EQ profile parsing, loading, and application are deferred to a
separate prototype and schema definition; audio references belong to EQ, not
Crusher ANC 2 control. Crusher control is separately disabled. Only the
keyboard/EQ path namespaces and global references are available in this change.
No version-only audio profiles are accepted.

Issue #7's foundation acceptance covers the implemented global/mouse parsing,
version/type/field checks, documented optional defaults, profile identity/name
rules, separate subsystem paths, shared errors, and read-only behavior. The tests
above and the profile-name suite cover those requirements. Deferred subsystem
parsers are not gaps in that foundation scope. The future
[EQ prototype](../design/project-plan.md#future-work--separate-pipewire-eq-prototype)
does not block foundation completion.

## Safe replacement (issue #8)

Run `cargo test -p rigctld --test persistence --locked` (6 public API tests)
and `cargo test -p rigctld --lib persistence::tests --locked` (4 private tests).
All filesystem access uses isolated temporary directories and injected XDG bases.
Controlled I/O failures require no special user identity or permission assumptions.

| Test | Contract |
| --- | --- |
| `complete_global_and_mouse_replacements_round_trip_with_private_permissions` | Exact complete bytes, schema round trips, fresh inode, private replacement modes, independent mouse namespace, no temporary leftovers |
| `intentional_replacement_can_create_a_missing_target_in_an_existing_parent` | Explicit creation for both defined schemas |
| `validation_failures_never_touch_existing_or_missing_targets` | Syntax/version/type/field errors before I/O; required mouse fields and filename identity; no target or directory creation on invalid input |
| `missing_parent_is_reported_without_creating_directories` | Real temporary creation error with safe operation details |
| `real_rename_failure_preserves_destination_and_removes_temporary` | Nonempty destination directory survives failed OS rename; temporary cleanup |
| `replacement_replaces_symlink_entry_and_leaves_old_hardlinks_unchanged` | Deliberate Linux directory-entry replacement behavior |
| `replacement_orders_all_stages_before_changing_target` | Successful create/write/flush/close/rename order; old contents at every stage; complete temporary bytes before rename |
| `each_failed_stage_preserves_target_and_cleans_temporary_files` | Controlled creation, partial write, flush/sync, close, rename errors; later stages never run; old bytes/inode/mode/mtime survive; temporary files removed |
| `temporary_creation_is_exclusive_and_names_are_not_profiles` | Two live distinct sibling files, dot prefix and `.tmp` suffix, profile-name rejection, cleanup on drop |
| `persistence_errors_keep_shared_codes_and_safe_context` | Permission/timeout/internal mappings, JSON round trip, no raw diagnostics/paths |

The existing 13 parsing/loader tests above remain unchanged and verify that reads,
missing-file handling, defaults, unsupported versions, and deferred references
perform no writes. These operations never call the replacement module. Together
the suites cover every issue #8 acceptance criterion for the finalized global and
mouse schemas. The mechanism remains private and reusable for future schema-owning
entry points; no keyboard/EQ schema or mutation command is introduced.

Tests establish synchronous failure preservation and cleanup in ordinary process
execution. They do not simulate power loss, kernel close failure, failed cleanup,
network-filesystem ambiguity, or hostile directory races. Close failures are
injected after actually consuming/closing the descriptor; flush failures use the
same operation boundary as `flush`/`sync_all`. Real write and sync success run in
both private and public tests. These are not power-loss durability tests.

## Startup loading (issue #28)

Run `cargo test -p rigctld --test startup --locked` (13 tests). The loader is
[`rigctld::startup`](../../crates/rigctld/src/startup.rs): it builds one
immutable `StartupConfiguration` before the listener accepts requests, reads at
most 1 MiB per document, classifies a genuine absence as in-memory defaults and
every other failure as degradation with controlled errors, per
[D020](../development/decisions.md#d020-read-only-startup-configuration-snapshot).
Real binary behavior is covered in
[Daemon lifecycle](./daemon-lifecycle.md#startup-process-evidence-issue-28).

| Test | Contract |
| --- | --- |
| `absent_global_configuration_is_defaults_with_absent_references_and_no_files` | Genuine absence means `defaults` with populated `not_configured` references (`name: null`) and no created files |
| `valid_documents_are_loaded_with_classified_references` | A literal minimal document is `loaded` with absent references; configured references classify as `structurally_valid`, `deferred` or `not_configured` |
| `failing_mouse_references_degrade_but_retain_the_global_snapshot` | Absent, structurally invalid or malformed mouse profiles mark the reference `invalid`, degrade configuration and retain the parsed global snapshot; no substitution |
| `unusable_global_documents_degrade_without_knowable_references` | Malformed, unknown-version, wrong-type and unknown-field documents degrade with `null` references, because the configured names are unknowable |
| `invalid_utf8_documents_degrade_without_exposing_contents` | Non-UTF-8 bytes degrade with a controlled `invalid_utf8` reason |
| `unresolvable_bases_degrade_without_requiring_home` | No XDG values and no HOME degrade with `internal_error` and no knowable references |
| `startup_reads_fail_exactly_one_byte_over_the_document_limit` | Exactly 1 MiB still reaches parsing; one byte over is `oversized_document`; the global document reports `invalid_value`, and an oversized referenced mouse profile reports `invalid_profile` |
| `nonregular_entries_fail_controlled_and_cannot_hang_startup` | Directories and FIFOs degrade as `nonregular_file` without hanging startup or replacing entries |
| `dangling_final_symlinks_degrade_rather_than_read_as_absent` | A broken final symlink degrades instead of reading as absence |
| `regular_symlinks_to_documents_load` | Symlinks whose opened referent is regular load normally |
| `deferred_namespaces_are_never_read_even_when_malformed` | Keyboard/audio documents stay unread even when deliberately malformed; the status stays `loaded` |
| `injected_failures_classify_without_filesystem_assumptions` | Injected permission/timeout/other opens and mid-read failures map to their stable codes; an injected `NotFound` open still means defaults |
| `runtime_only_snapshots_report_not_loaded_with_null_references` | The runtime-only constructor never reads files and reports `not_loaded` |

All cases use injected XDG bases and temporary directories. Injected
`DocumentIo` failures make permission and read classification deterministic
without special user identity or permission assumptions. Loading and the daemon
never create, replace or rewrite a configuration or profile document; the
fixtures deliberately create and rewrite documents precisely to prove that
read-only behavior. The explicit `read_config`/`read_mouse_profile` absent-file
failures in the 13 structural tests above are unchanged, so only the startup
policy treats genuine absence as defaults. The 1 MiB startup cap is a separate
boundary from the equal-sized IPC frame limit.
