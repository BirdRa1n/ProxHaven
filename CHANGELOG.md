# Changelog

All notable changes to ProxHaven are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/). Until `1.0`, a minor version may change the HTTP API.

## [0.4.1] - 2026-12-19

A small release to exercise updating from the dashboard. The panel itself works exactly as in 0.4.0.

### Changed

- Development builds take far less disk space: the `target` folder went from more than 50 GB to about 2 GB.

## [0.4.0] - 2026-12-19

The first packaged release.

### Added

- **Light and dark themes** that follow the system setting.
- **Updates from the dashboard.** When a new version is published, the dashboard shows its release notes and asks whether to install it. `root@pam` installs it with one click; the package is checked against the SHA-256 published on GitHub. Turn the check off with `check_updates = false`.
- **Server terminal**, for `root@pam`.
- **File manager** on the server and inside unprivileged containers: upload by dragging, edit, rename, move, permissions, download, and a trash that also keeps previous versions.
- **Docker in containers**: containers with processor, memory and network use, logs, start, stop and restart; images with size and who uses them, download, update, remove and clean up.
- **Disk and network usage** of the server and of each container.
- **Server network interfaces**: fixed, automatic or disabled IPv4 and IPv6, and turning interfaces on or off. Changes are undone after 2 minutes unless confirmed.
- **Unlocking**: these actions ask for the password and a second-factor code again. An account without two-factor authentication cannot use them.
- **Recent sign-ins** on the new account page.
- `trusted_proxies` and `client_ip_header`, so the sign-in limit and the audit log use the visitor's real address behind a proxy or tunnel.
- Service `proxhaven-tools`, enabled when upgrading from an earlier version.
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

### Changed

- The sign-in limit per account is now 60 failures and does not apply to addresses that signed in recently, so a stranger cannot lock you out.

### Fixed

- An upgrade that `dpkg` gives up on starts the services of the previous version again.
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
