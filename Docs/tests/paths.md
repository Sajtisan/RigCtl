# XDG path tests

Run `cargo test -p rigctld --test paths`. The nine public-API tests inject environment
lookups into `RigCtlPaths::from_env`; none modifies the process environment.

| Scenario | Contract |
| --- | --- |
| Explicit XDG bases | Config/state/runtime roots, config file, and socket respect absolute overrides without usable HOME |
| Unset, empty, relative and tilde config/state bases | Use absolute HOME and documented defaults |
| Missing, empty or relative HOME | Required fallback fails with shared `internal_error`; runtime still resolves |
| Missing, empty or relative runtime | Shared error with no persistent fallback; config/state still resolve |
| Independent config/state | One absolute override works even when the other cannot resolve |
| Profile directories | Mouse, keyboard, audio under the config root for explicit and default bases |
| Explicit runtime injection | Socket filename appended to RigCtl directory, with no extra `rigctl` segment |
| Non-UTF-8 | Absolute Unix path bytes are preserved |
| Read-only resolution | Nonexistent and regular-file bases resolve lexically without creating directories or changing existing contents/permissions |

The client unit test `runtime_endpoint_requires_an_absolute_base` injects runtime
values and checks the standard socket and `daemon_unavailable` mapping for unusable
bases. It exercises no configuration/state logic. The child-process test
`socket_startup_does_not_require_config_or_state_bases` verifies production startup
with valid runtime but unusable config/state environment. Existing listener and
lifecycle suites verify unchanged permissions, ownership, and cleanup.

Resolution does not validate existence, access, runtime-base security, or session
lifetime. Those are not guarantees of these tests. Global/mouse parsing and
profile filenames now have separate tests; state persistence remains unimplemented.
F02 request dispatch and status are covered by the [IPC suites](./ipc.md#bounded-production-serving-f02).

## Profile filenames (issue #7)

Run `cargo test -p rigctld --test profile_names --locked`.

| Test | Contract |
| --- | --- |
| `valid_names_follow_the_exact_character_contract` | Documented names, single-character names, numeric names, and internal repeated hyphens |
| `invalid_names_are_rejected_without_echoing_input` | Empty names, case, whitespace, traversal, both separators, extension, Unicode, NUL, and newlines return shared `invalid_profile` |
| `filenames_have_independent_subsystem_namespaces_without_io` | The same stem resolves separately under mouse, keyboard, and audio; resolution creates nothing in an injected temporary base |

These tests do not establish document parsing or profile application. Filenames
are unique lexically within each subsystem directory; no registry or directory
scanner is implemented.
