# RigCtl

**RigCtl** is a lightweight, CLI-first Linux hardware and system-control project written primarily in Rust.

It is designed around a single user-level daemon (`rigctld`) and a small command-line client (`rigctl`), with Linux-native integrations for hardware control, configuration, logging, and IPC.

> **Status:** Early development. v0.1 Foundation is complete — automated core
> gates pass and the isolated development service-plus-CLI smoke passed on
> 2026-12-05. Hardware support listed below is planned unless
> explicitly marked otherwise.

Issues #25–#28 delivered typed status contracts, bounded client/server
communication, bounded production serving, the initial CLI, and read-only startup
configuration loading. Issue #29 / F05 adds full-executable evidence, real-socket
admission evidence, two-binary installation documentation, and the completion
evidence record. The [Foundation completion plan](./Docs/plans/foundation/README.md)
and [completion evidence](./Docs/plans/foundation/completion-evidence.md) define
the boundary and record actual results. Login/logout, linger, multiple-session
behavior, hardware, and release packaging remain unverified or deferred.

## Goals

RigCtl focuses on:

- low resource usage;
- one lightweight background daemon;
- direct Linux-native hardware integration;
- predictable, versioned IPC;
- strict and safe configuration handling;
- hardware capability validation before writes;
- reusable protocol work where it is useful to the wider Linux community.

RigCtl is **not** intended to be a generic plugin or module framework.

## Planned initial support

| Subsystem | Target | Backend / approach |
| --- | --- | --- |
| Mouse | Razer Viper V3 HyperSpeed | OpenRazer over D-Bus |
| Keyboard | Ajazz AK820 MAX | USB / HID, including protocol reverse engineering |
| Audio EQ | Linux audio output | PipeWire parametric EQ |
| Headset control | Skullcandy Crusher ANC 2 | Noise-control protocol research and implementation |

Planned Crusher ANC 2 noise-control states are:

- ANC
- Off
- Stay-Aware

Fan control through Linux `hwmon` / sysfs is part of the longer-term roadmap, but is intentionally deferred until the initial daemon, IPC, configuration, mouse, keyboard, and audio foundations are stable.

## Architecture

```text
                         rigctl
                           CLI
                            │
                            │ Unix socket + JSONL
                            ▼
                         rigctld
                          Daemon
                            │
             ┌──────────────┼──────────────┐
             ▼              ▼              ▼
           Mouse         Keyboard         Audio
```

Backend integrations are planned as:

```text
Mouse       → OpenRazer / D-Bus
Keyboard    → USB / HID
Audio EQ    → PipeWire / parametric EQ
Crusher     → headset control protocol
Fans        → hwmon / sysfs (later)
```

RigCtl's internal IPC uses a Unix domain stream socket with UTF-8 newline-delimited JSON messages.

The initial Rust workspace is intentionally small:

```text
crates/
├── rigctl/       # CLI client
├── rigctld/      # daemon and subsystem implementations
└── rigctl-ipc/   # shared IPC data contracts
```

The CLI does not contain hardware logic. Configuration, state, hardware validation, subsystem behavior, and IPC serving belong to `rigctld`.

## Linux integration

The initial target environment is **NixOS**.

Planned Linux integration includes:

- `systemd --user` for `rigctld` (initial development unit implemented);
- `journald` for daemon logging (implemented with tracing and stderr diagnostics);
- XDG Base Directory conventions;
- D-Bus for OpenRazer;
- USB/HID for keyboard communication;
- PipeWire for audio EQ;
- udev where device permissions require it.

The daemon is intended to run as a normal user process. Future fan-control requirements must not force the entire daemon to run as root.

## Configuration

RigCtl uses TOML with schema versioning.

```text
$XDG_CONFIG_HOME/rigctl/config.toml
$XDG_CONFIG_HOME/rigctl/profiles/mouse/
$XDG_CONFIG_HOME/rigctl/profiles/keyboard/
$XDG_CONFIG_HOME/rigctl/profiles/audio/
```

Persistent daemon state is kept separately under:

```text
$XDG_STATE_HOME/rigctl/
```

Transient runtime files, including the IPC socket, live under:

```text
$XDG_RUNTIME_DIR/rigctl/
```

`rigctld` is the authoritative reader and writer for configuration and profiles.
The daemon now provides read-only [XDG path resolution](./Docs/development/README.md#xdg-path-resolution);
read-only global and mouse [schema parsing](./Docs/development/README.md#configuration-parsing)
and intentional [safe replacement](./Docs/development/README.md#intentional-configuration-replacement)
are available in the daemon library, and startup integration loads one read-only
snapshot (no writes or reload). Empty or relative config/state
bases use the defaults `$HOME/.config/rigctl/` and `$HOME/.local/state/rigctl/`.
Runtime paths require an absolute `XDG_RUNTIME_DIR`.

## Roadmap

The current development milestones are:

- **v0.1 — Foundation**  
  Rust workspace, IPC contracts and transport, daemon lifecycle, shared errors, XDG configuration infrastructure, logging, systemd integration, and automated test foundations.

- **v0.2 — Mouse**  
  Razer Viper V3 HyperSpeed support through OpenRazer, including verified DPI, polling-rate, battery, and named RigCtl profiles.

- **v0.3 — Keyboard**  
  Ajazz AK820 MAX protocol research and Linux control for verified features.

- **v0.4 — Audio**  
  PipeWire parametric EQ and Skullcandy Crusher ANC 2 noise-control integration.

- **v1.0 — Initial Release**  
  Cross-subsystem integration, packaging, documentation, permissions, testing, hardening, and release validation.

Fan control and Quickshell integration are planned for later work.

## Documentation

The README is intentionally kept high-level. The full architecture, protocol decisions, configuration rules, subsystem design, and development plan are documented here:

- [Technical Stack](./Docs/design/technical-stack.md)
- [Project Plan](./Docs/design/project-plan.md)

These documents are the main source of truth while RigCtl is under active development.

The [documentation index](./Docs/README.md) also links development guides,
architectural decisions, hardware research, troubleshooting, and test coverage.

## Development

RigCtl is currently under active development. The initial
[development user-service guide](./Docs/development/systemd.md) covers building,
installation, lifecycle management, logs, updates, and removal. The daemon serves
read-only `system.status` over IPC. The local CLI provides `status`, `version`,
help and version flags; see the [developer guide](./Docs/development/README.md)
for Cargo examples. The daemon loads a read-only startup configuration snapshot
and reports `defaults`, `loaded`, or `degraded`; see the developer guide. The
[completion evidence record](./Docs/plans/foundation/completion-evidence.md)
lists the exact automated gates and the isolated service smoke that passed on
2026-12-05 with full cleanup.

The project is designed so most daemon, IPC, configuration, and error-handling behavior can be tested without physical hardware. Hardware-in-the-loop testing is reserved for behavior that genuinely requires the target devices.

## License

[MIT](./LICENSE)
