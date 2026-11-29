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
parsing, and no loader creates missing references. The daemon startup stage is
not wired to these APIs. Keyboard profile parsing is disabled pending device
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
