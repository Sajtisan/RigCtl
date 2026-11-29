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
lifetime. Those are not guarantees of these tests. Configuration parsing, profile
filenames, state persistence, and request dispatch remain unimplemented.
