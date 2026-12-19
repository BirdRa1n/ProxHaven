# Changelog

All notable changes to ProxHaven are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/). Until `1.0`, a minor version may change the HTTP API.

## [Unreleased]

### Added

- **Brasa interface.** A new dark design with an ember-orange accent: server indicators against their 24-hour average, processor of the six busiest machines on one chart, tick gauges for CPU, memory and storage, network traffic and a sortable machines table.
- **Task terminal** on the dashboard: the 30 most recent server tasks, with the log of the selected task streamed while it runs.
- API: `GET /api/nodes/{node}/tasks` and `GET /api/tasks/{task}/log?start=N`.
- **Full-window layout.** The panel fills the window with no outer frame. The sidebar can collapse to icons, lists the servers with their Proxmox VE version and shows a badge for network alerts. On phones it becomes a bottom tab bar.
- **Search** with `Ctrl K` (or `⌘ K`): jump to any machine, by name or ID, or to any screen.
- **Alerts menu** in the top bar, with a link to the screen that fixes each alert.
- **Chart period and style**: the processor-by-machine chart shows 24 hours, 7 days or 30 days, as lines or filled areas.
- **New sign-in screen**: the form on one side and what the panel does on the other; a single column on phones.
- API: `range=day|week|month` on the node and machine history endpoints.
- Documentation in English: installation, configuration, networking, architecture, security model, HTTP API and development guides, with diagrams.

### Fixed

- Entrance animations no longer fade text in, which briefly failed the contrast check.
- The trend chip shows `±0%` instead of a signed zero.
- Task times stay on one line in the task terminal.

## [0.2.0] - 2026-12-18

Delivery 2: the network. Validated on a real Proxmox VE 9.3 server with two VPS.

### Added

- **Network area** for administrators (`Sys.Modify` on `/`, checked by the helper on every request).
- **VPS:** add with a pinned SSH host key, detect existing setup, install WireGuard, connect the host, remove with an explicit list of affected ports.
- **Port forwards** through WireGuard, direct to a guest peer or through the host, with refusal of busy ports, real per-rule state and a public reachability test for TCP.
- **Address following:** rules follow a guest's address when two readings agree and the address is safe to use.
- **Peers:** add Proxmox machines or external devices, rotate keys with an automatic rollback after 30 seconds without a handshake.
- **Cloudflare:** accounts, tunnels, public hostnames, `cloudflared` in containers, with routes and DNS created elsewhere preserved.
- **Switch from WG Manager:** inspect, back up, stop, take over one machine at a time with a 2-minute rollback scheduled on the machine itself, finish. Undo for 30 days.
- Encrypted network store (AES-256-GCM) with a root-only master key.
- Isolated systemd tasks for installations inside containers.
- `lab` crate: network tests in Linux namespaces with real `iptables`, WireGuard and systemd.

## [0.1.0] - 2026-12-17

Delivery 1: the foundation. Validated on a real Proxmox VE 9.3 server with 11 containers and 1 VM.

### Added

- Sign-in with the Proxmox account, including TOTP, with sessions kept in server memory.
- Dashboard, machine page and 24-hour charts from Proxmox RRD data.
- Start, shut down, reboot and force stop, with confirmation and a single task per click.
- Consoles: xterm.js for containers and noVNC for VMs, without exposing the Proxmox ticket.
- Live updates over Server-Sent Events, polling Proxmox only while someone is looking.
- English, Brazilian Portuguese and Spanish.
- WG Manager migration preview, read-only.
- Root helper with a closed set of operations.
- Debian package and `proxhaven-setup`.

[Unreleased]: https://github.com/BirdRa1n/ProxHaven/commits/main
[0.2.0]: https://github.com/BirdRa1n/ProxHaven/commits/main
[0.1.0]: https://github.com/BirdRa1n/ProxHaven/commits/main
