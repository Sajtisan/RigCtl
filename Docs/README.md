# RigCtl documentation

Start with the [developer guide](./development/README.md) to build, run, and
validate the project. The documents below distinguish implemented behavior from
planned features and research that still needs evidence.

## Design

- [Project plan](./design/project-plan.md): product scope, milestones, and roadmap.
- [Technical stack](./design/technical-stack.md): architecture, ownership, and contracts.
- [IPC reference](./design/ipc.md): wire format, error mappings, and implementation status.

## Implementation plans

- [Finish v0.1 Foundation](./plans/foundation/README.md): selected integration
  contracts, five ordered issue drafts, dependencies, source audit and completion gate.
- [Foundation completion evidence](./plans/foundation/completion-evidence.md):
  working-tree fingerprint, gate rows, recorded check results and the isolated
  service smoke that passed on 2026-12-05 with full cleanup.

## Development

- [Developer guide](./development/README.md): setup, code navigation, XDG paths, and checks.
- [Decision log](./development/decisions.md): accepted choices, reasoning, and deferred questions.
- [Development user service](./development/systemd.md): installation, lifecycle, logs, and removal.
- [Troubleshooting](./development/troubleshooting.md): symptoms, diagnostics, and recovery.

## Hardware research

The [hardware research guide](./hardware/README.md) links target-device notes and
provides an experiment template. Planned capabilities are not verified support.

## Tests

The [test guide](./tests/README.md) lists suites, commands, and coverage limits:

- [Protocol and transport](./tests/ipc.md)
- [Daemon lifecycle](./tests/daemon-lifecycle.md)
- [Shared errors](./tests/errors.md)
- [XDG paths](./tests/paths.md)
- [Configuration parsing](./tests/config.md)
- [Logging](./tests/logging.md)
- [User service](./tests/systemd.md)
