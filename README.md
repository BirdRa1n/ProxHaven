<p align="center">
  <img src="docs/assets/banner.svg" alt="ProxHaven, a fast and secure control panel for Proxmox VE" width="100%">
</p>

<p align="center">
  <a href="https://github.com/BirdRa1n/ProxHaven/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/BirdRa1n/ProxHaven/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <img alt="Version 0.4.0" src="https://img.shields.io/badge/version-0.4.0-ff6a2b?style=flat-square">
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-3ec5e6?style=flat-square"></a>
  <img alt="Rust 1.95 or newer" src="https://img.shields.io/badge/rust-1.95%2B-ff6a2b?style=flat-square&logo=rust&logoColor=white">
  <img alt="Proxmox VE 9" src="https://img.shields.io/badge/Proxmox%20VE-9-e57000?style=flat-square&logo=proxmox&logoColor=white">
  <img alt="Debian 13, amd64" src="https://img.shields.io/badge/Debian%2013-amd64-a80030?style=flat-square&logo=debian&logoColor=white">
  <img alt="Unsafe code forbidden" src="https://img.shields.io/badge/unsafe-forbidden-4ade9e?style=flat-square">
</p>

<p align="center">
  <a href="#-highlights">Highlights</a> ·
  <a href="#-quick-start">Quick start</a> ·
  <a href="#-networking">Networking</a> ·
  <a href="#-architecture">Architecture</a> ·
  <a href="#-security">Security</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="#-development">Development</a>
</p>

---

**ProxHaven** is an alternative web panel for [Proxmox VE](https://www.proxmox.com/en/proxmox-virtual-environment/overview), written in Rust. It runs next to the official panel on its own port and goes through the Proxmox API with **your own account and permissions**, so it can never do more than Proxmox allows. On top of everyday machine management, it runs the network around your server: port forwards through WireGuard on one or more VPS, and Cloudflare tunnels.

It replaces **WG Manager**, its predecessor. A guided switch takes over the existing network rules, rolls back on its own if you lose access, and can be undone for 30 days.

> [!NOTE]
> ProxHaven is under active development. Deliveries 1 and 2 have been validated on a real Proxmox VE 9.3 server: see the [validation reports](docs/README.md#reports). It is an independent project, not affiliated with Proxmox Server Solutions GmbH.

<p align="center">
  <img src="docs/assets/screenshots/dashboard.png" alt="The ProxHaven dashboard: indicators, processor per machine, server usage gauges and alerts" width="100%">
</p>
<p align="center"><sub>The dashboard with sample data. Every number on screen comes from Proxmox, refreshed live.</sub></p>

## ✨ Highlights

<table>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/assets/icons/dashboard.svg" width="40" alt=""><br>
      <b>Live dashboard</b><br>
      <sub>Server indicators against their 24-hour average, processor per machine on one chart, tick gauges for CPU, memory and storage, and alerts that link to the problem.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/icons/power.svg" width="40" alt=""><br>
      <b>Machine control</b><br>
      <sub>Start, shut down, reboot and force stop containers and VMs. Destructive actions ask for confirmation and name the machine. A double click creates one task, not two.</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/assets/icons/console.svg" width="40" alt=""><br>
      <b>Consoles</b><br>
      <sub>xterm.js for containers and noVNC for VMs, in the browser. The Proxmox ticket never reaches the page: the server authenticates the console for you.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/tasks.svg" width="40" alt=""><br>
      <b>Task terminal</b><br>
      <sub>Recent server tasks (backups, power actions, updates) in a terminal view, with the log of the running task streamed line by line.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/network.svg" width="40" alt=""><br>
      <b>Port forwarding</b><br>
      <sub>Expose a machine through a VPS over WireGuard. The path is picked for you, busy ports are refused with the reason, and each rule shows its real state.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/cloud.svg" width="40" alt=""><br>
      <b>Cloudflare tunnels</b><br>
      <sub>Accounts, tunnels and public hostnames. Only what you change is written; routes created elsewhere are kept and DNS is never overwritten without asking.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/rollback.svg" width="40" alt=""><br>
      <b>Safe switch</b><br>
      <sub>Takes over from WG Manager one machine at a time, with an automatic rollback after 2 minutes unless you confirm, and a one-click undo for 30 days.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/shield.svg" width="40" alt=""><br>
      <b>Least privilege</b><br>
      <sub>The web service has no privileges at all. A small root helper accepts only a closed list of operations and checks administrator rights with Proxmox on every request.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/languages.svg" width="40" alt=""><br>
      <b>Three languages</b><br>
      <sub>English, Brazilian Portuguese and Spanish, with local number, date and plural rules. CI fails if a translation is missing.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/live.svg" width="40" alt=""><br>
      <b>Real time, on demand</b><br>
      <sub>Proxmox is polled every 5 seconds only while someone has the panel open. Data is never shared between accounts. History comes from Proxmox itself.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/keyboard.svg" width="40" alt=""><br>
      <b>Accessible</b><br>
      <sub>Full keyboard use, charts that read out their values with a table view, 44 px touch targets, color never the only cue, and reduced motion respected.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/package.svg" width="40" alt=""><br>
      <b>One package</b><br>
      <sub>A single <code>.deb</code> for Proxmox VE 9. No Rust, Node or Python on the server, under 50 MB of memory at rest, hardened systemd units.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/console.svg" width="40" alt=""><br>
      <b>Server tools</b><br>
      <sub>Terminal, disks and network interfaces of the Proxmox host itself. An address change undoes itself after 2 minutes unless you confirm.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/tasks.svg" width="40" alt=""><br>
      <b>File manager</b><br>
      <sub>Drop, edit, move and download files on the server and inside containers, with a trash and previous versions.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/package.svg" width="40" alt=""><br>
      <b>Docker in containers</b><br>
      <sub>Containers, logs and resource use; images with their size, updates and clean-up.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/dashboard.svg" width="40" alt=""><br>
      <b>Light and dark</b><br>
      <sub>The theme follows your system, with contrast checked on every screen in both.</sub>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/package.svg" width="40" alt=""><br>
      <b>Updates from the dashboard</b><br>
      <sub>A new version shows its release notes and installs when <code>root@pam</code> accepts, after its SHA-256 is verified.</sub>
    </td>
    <td></td>
  </tr>
</table>

## 📋 Contents

- [Quick start](#-quick-start)
- [Networking](#-networking)
- [Switching from WG Manager](#-switching-from-wg-manager)
- [Architecture](#-architecture)
- [Security](#-security)
- [Screenshots](#-screenshots)
- [Roadmap](#-roadmap)
- [Development](#-development)
- [Documentation](#-documentation)
- [Contributing](#-contributing)
- [License](#-license)

## 🚀 Quick start

**Requirements:** Proxmox VE 9 on Debian 13 (trixie), amd64, and a root shell on the server.

1. Download `proxhaven_<version>_amd64.deb` and `SHA256SUMS` from the [releases page](https://github.com/BirdRa1n/ProxHaven/releases), or [build the package yourself](docs/development.md#building-the-package).
2. Verify and install, as root:

   ```bash
   sha256sum -c SHA256SUMS
   apt install ./proxhaven_*_amd64.deb
   proxhaven-setup
   ```

3. `proxhaven-setup` lists the server's addresses, suggests the Tailscale one when there is one (then private, then public addresses), writes the configuration and starts the services. Listening on every interface (`0.0.0.0`) needs an explicit confirmation.
4. Open `https://<address>:8787` and sign in with your Proxmox account, including two-factor authentication if you use it. The official panel keeps running on port 8006.

The package also installs `wireguard-tools`, `openssh-client` and `iptables`, and recommends `iptables-persistent`, which restores the rules after a reboot.

| What | Where |
|---|---|
| Configuration | `/etc/proxhaven/config.toml` |
| Panel data (sessions are in memory only) | `/var/lib/proxhaven` |
| Network database, master key and switch backups (root only) | `/var/lib/proxhaven-helper` |
| Logs | `journalctl -u proxhaven-web -u proxhaven-helper -u proxhaven-tools` |
| Update | From the dashboard as `root@pam`, or `apt install` the new package |
| Change the address | `proxhaven-setup` (or `proxhaven-setup --listen 100.64.0.10:8787`) |
| Remove, keeping data | `apt remove proxhaven` |
| Remove everything | `apt purge proxhaven` |

> [!IMPORTANT]
> **Back up the master key.** `/var/lib/proxhaven-helper/network.key` encrypts the SSH keys, WireGuard keys and Cloudflare tokens with AES-256-GCM. A copy of the database without the key cannot be restored.

<details>
<summary><b>Configuration options</b></summary>

All options in `/etc/proxhaven/config.toml` are optional. Unknown keys are rejected so a typo never goes unnoticed.

| Option | Default | Purpose |
|---|---|---|
| `listen` | `127.0.0.1:8787` | Address and port the panel listens on. `proxhaven-setup` writes it. |
| `origin` | none | Public URL, when a reverse proxy sits in front. Used to check the request origin. |
| `tls_cert`, `tls_key` | generated | Your own certificate and key. Without them, a self-signed certificate is created in `data_dir`. |
| `pve_url` | `https://127.0.0.1:8006` | Proxmox API. Its certificate is always verified; there is no option to skip it. |
| `helper_socket` | `/run/proxhaven/helper.sock` | Unix socket of the root helper. |
| `data_dir` | `/var/lib/proxhaven` | Panel database and generated certificate. |
| `check_updates` | `true` | Look for new versions on GitHub when an administrator opens the dashboard. |
| `tools_socket` | `/run/proxhaven-tools/tools.sock` | Unix socket of the server tools. |
| `trusted_proxies`, `client_ip_header` | none | Where a proxy connects from and the header with the visitor's address. Set both when the panel is behind a proxy or tunnel. |

See the [configuration reference](docs/configuration.md) for examples, including a reverse proxy setup.
</details>

<details>
<summary><b>What <code>apt purge</code> keeps</b></summary>

`apt purge` never deletes `/etc/wireguard` or WG Manager's files. While `PXH-*` rules are active it also keeps `/var/lib/proxhaven-helper`, because those rules cannot be managed without the master key. The backups made during the switch are always kept.
</details>

## 🌐 Networking

The **Network** area is for administrators only (`Sys.Modify` on `/` in Proxmox). It manages three things:

- **VPS:** add a VPS with the SSH key of a user with passwordless `sudo` (or `root`), confirm the SSH host fingerprint on screen, install WireGuard if needed and connect the server. The host key is pinned: if it ever changes, ProxHaven stops and tells you.
- **Ports:** choose the VPS, public port, protocol, **machine** and target port. ProxHaven follows the machine if its address changes, refuses ports that are already in use and tells you by whom, and tests TCP ports from the public address.
- **Cloudflare:** accounts, tunnels and public hostnames, with `cloudflared` installed in a container when you ask.

<p align="center">
  <img src="docs/assets/port-paths.svg" alt="Diagram: a port is forwarded from the VPS either directly to a guest with its own WireGuard peer, or through the Proxmox host to a guest on the local network" width="100%">
</p>

The path is automatic: **direct** when the machine has its own WireGuard peer on that VPS, **through the host** otherwise. Rules live in their own chains, `PXH-PRE`, `PXH-POST` and `PXH-FWD`, on the server and on each VPS. Every change rebuilds them atomically and saves them for the next boot. Rules from other programs are never touched, and nothing is installed on a VPS except WireGuard, when you ask for it.

Read the [networking guide](docs/networking.md) for the full walkthrough.

## 🔁 Switching from WG Manager

While WG Manager is installed, the Network area is read-only and a guided switch screen takes its place. Nothing changes on the network until the **Take over** step, and each step needs your confirmation.

<p align="center">
  <img src="docs/assets/takeover.svg" alt="The switch in five steps: inspect, back up, stop WG Manager, take over with a 2-minute automatic rollback, finish. Undo is available for 30 days." width="100%">
</p>

The rollback is scheduled **on the machine itself**, so it fires even if your connection drops mid-switch. WireGuard tunnels are never restarted. WG Manager stays installed but stopped, and **Back to WG Manager** brings it back for 30 days. Its source code remains on the [`feature/v2-redesign`](https://github.com/BirdRa1n/ProxHaven/tree/feature/v2-redesign) branch.

## 🏗️ Architecture

<p align="center">
  <img src="docs/assets/architecture.svg" alt="Architecture diagram: browser, proxhaven-web, the Proxmox API, proxhaven-helper and the resources it manages" width="100%">
</p>

| Component | Runs as | Role |
|---|---|---|
| **`proxhaven-web`** | `proxhaven`, no capabilities | Serves the interface and the API. Calls Proxmox with the session of whoever signed in, so each person sees and does only what Proxmox allows. Streams live data (SSE) and consoles (WebSocket). |
| **`proxhaven-helper`** | `root`, only `CAP_NET_ADMIN` and `CAP_NET_RAW` | Owns the network. Keeps the registry and secrets, applies rules, talks to each VPS over `ssh` and to the Cloudflare API. Accepts a closed list of typed requests on a local socket and checks `Sys.Modify` with Proxmox for each one. |
| **`proxhaven-tools`** | `root` | Files, Docker, usage and the server's interfaces. Works inside the container's own namespaces, and checks the account with Proxmox on every request. |
| **Proxmox VE** | — | The single source of truth for machines, permissions, tasks and metric history. ProxHaven stores no metrics. |

The workspace is split into focused crates: `pve-client` (typed Proxmox API client), `web`, `helper`, `tools`, `files`, `protocol` (socket messages), `network` (pure rule generation and parsing), `cloudflare`, `legacy` (WG Manager reader), plus `pve-mock`, `cf-mock` and `lab` for testing. The React interface is embedded in the `proxhaven-web` binary. Details in the [architecture guide](docs/architecture.md).

## 🔒 Security

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/lock.svg" width="32" alt=""> <b>Sessions</b>
      <ul>
        <li>Login is checked by Proxmox; the password is never stored or logged.</li>
        <li>The Proxmox ticket stays in server memory. The browser gets a random ID in a <code>__Host-</code> cookie, <code>HttpOnly</code>, <code>Secure</code>, <code>SameSite=Strict</code>.</li>
        <li>Sessions end after 8 hours, or 1 hour idle. 8 failed logins per address lock for 10 minutes.</li>
        <li>Server tools ask for the password and a second-factor code again, and lock after 15 minutes.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/shield.svg" width="32" alt=""> <b>Requests</b>
      <ul>
        <li>Anti-CSRF token on every write; WebSockets check the origin.</li>
        <li>Strict Content Security Policy, no third-party resources, fonts and icons embedded.</li>
        <li>HTTPS always. The Proxmox certificate is verified, with no option to skip it.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/key.svg" width="32" alt=""> <b>Secrets</b>
      <ul>
        <li>Encrypted with AES-256-GCM, bound to their database row, key readable only by root.</li>
        <li>Secrets go in but never come out: the interface only shows "present". A new device's WireGuard config is shown once.</li>
      </ul>
    </td>
    <td valign="top">
      <img src="docs/assets/icons/package.svg" width="32" alt=""> <b>System</b>
      <ul>
        <li>Hardened systemd units: <code>ProtectSystem=strict</code>, <code>NoNewPrivileges</code>, system call filters, write access only where needed.</li>
        <li><code>unsafe</code> is forbidden in the codebase. CI runs <code>cargo audit</code>, <code>cargo deny</code> and <code>npm audit</code>.</li>
      </ul>
    </td>
  </tr>
</table>

Found a vulnerability? Please follow the [security policy](SECURITY.md). The full threat model is in [docs/security-model.md](docs/security-model.md).

## 📸 Screenshots

<table>
  <tr>
    <td width="68%" valign="top"><img src="docs/assets/screenshots/machine.png" alt="Machine page with address, configuration, power actions and resources"></td>
    <td width="32%" valign="top"><img src="docs/assets/screenshots/mobile.png" alt="The dashboard on a phone"></td>
  </tr>
  <tr>
    <td align="center"><sub>Machine page: address, exposure, configuration and power actions</sub></td>
    <td align="center"><sub>The same dashboard on a phone, with the bottom tab bar</sub></td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="docs/assets/screenshots/login.png" alt="Sign-in screen: the form on the left and what the panel does on the right"></td>
    <td width="50%" valign="top"><img src="docs/assets/screenshots/search.png" alt="Search opened with Ctrl K, listing pages and machines"></td>
  </tr>
  <tr>
    <td align="center"><sub>Sign in with your Proxmox account</sub></td>
    <td align="center"><sub>Search with <kbd>Ctrl</kbd> <kbd>K</kbd>: any machine or screen</sub></td>
  </tr>
</table>

<details>
<summary><b>Full dashboard</b></summary>
<br>
<img src="docs/assets/screenshots/dashboard-full.png" alt="The whole dashboard: indicators, charts, gauges, alerts, task terminal, network traffic, machines table and external access">
</details>

## 🗺️ Roadmap

| Delivery | Scope | Status |
|---|---|---|
| **1. Foundation** | Login with 2FA, dashboard, machine page, 24-hour charts, power actions, consoles, three languages, migration preview | ✅ Done, validated on a real server |
| **2. Network** | VPS, WireGuard, port forwards, Cloudflare, the switch from WG Manager with rollback | ✅ Done as `0.2.0`, validated on a real server |
| **Server tools** | Terminal, files, Docker in containers, usage and server interfaces | ✅ In `0.4.0`. Files and usage checked on a real server; changing a server address not yet |
| **Brasa interface** | New visual design, task terminal, processor per machine, sortable tables, light theme | ✅ In `0.4.0` |
| 3. Scripts | Community scripts catalog with pinned versions, review and a live terminal | 🔜 Planned |
| 4. Create and protect | Create and edit machines, backups, snapshots and storage | 🔜 Planned |
| 5. Everything else | Cluster, firewall, users, permissions and the rest of the official panel | 🔜 Planned |

Sites (several HTTPS hostnames on one port with Caddy) was postponed: see the [delivery 2 design](docs/superpowers/specs/2026-12-17-proxhaven-delivery-2-design.md#9-sites-postponed). The full history is in the [changelog](CHANGELOG.md).

## 🛠️ Development

```bash
# Interface: lint, unit tests and build
npm ci --prefix frontend && npm test --prefix frontend && npm run build --prefix frontend

# Rust: format, lints and tests (Linux)
cargo fmt --check && cargo clippy --locked --all-targets && cargo test --locked

# End to end: the real binaries against a simulated Proxmox, in 3 languages and 2 screen sizes
npm ci --prefix e2e && e2e/run.sh
```

`e2e/run.sh` starts the panel against `pve-mock`. With `E2E_CHANNEL=chrome` it uses the installed Chrome instead of Playwright's Chromium. Network scripts are tested against real `iptables`, WireGuard and systemd in network namespaces by the `lab` crate (`PROXHAVEN_LAB=1`, root).

See the [development guide](docs/development.md) for the repository layout, test strategy, CI jobs and conventions.

## 📚 Documentation

| Guide | What it covers |
|---|---|
| [Installation](docs/installation.md) | Requirements, install, first sign-in, TLS, reverse proxy, upgrade, removal, troubleshooting |
| [Configuration](docs/configuration.md) | Every option of `config.toml`, the helper environment, files and ports |
| [Networking](docs/networking.md) | VPS, WireGuard, ports, address following, Cloudflare and the switch in depth |
| [Architecture](docs/architecture.md) | Components, data flow, live updates, sessions and the helper protocol |
| [Security model](docs/security-model.md) | Threat model, trust boundaries and every protection in place |
| [HTTP API](docs/api.md) | Every endpoint, its payloads and error codes |
| [Development](docs/development.md) | Building, testing, CI and conventions |

Design documents, implementation plans and validation reports are listed in the [documentation index](docs/README.md).

## 🤝 Contributing

Issues and pull requests are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) first: it explains the checks every change must pass and the conventions the codebase follows.

## 📄 License

[MIT](LICENSE) © 2026 Dário Jr.

Proxmox® is a registered trademark of Proxmox Server Solutions GmbH. ProxHaven is not affiliated with or endorsed by Proxmox Server Solutions GmbH.
