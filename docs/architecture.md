<p align="center"><img src="assets/icons/chart.svg" width="56" alt=""></p>

<h1 align="center">Architecture</h1>

<p align="center">How ProxHaven is built, how data flows and why it is split the way it is.</p>

---

<p align="center">
  <img src="assets/architecture.svg" alt="Architecture diagram: browser, proxhaven-web, the Proxmox API, proxhaven-helper and the resources it manages" width="100%">
</p>

## Contents

- [Principles](#principles)
- [Components](#components)
- [Workspace](#workspace)
- [Sign-in and sessions](#sign-in-and-sessions)
- [Live updates](#live-updates)
- [Consoles](#consoles)
- [Power actions and tasks](#power-actions-and-tasks)
- [The helper protocol](#the-helper-protocol)
- [Network state](#network-state)
- [Interface](#interface)

## Principles

1. **Proxmox is the source of truth.** Machines, permissions, tasks and metric history are read from the Proxmox API every time. ProxHaven stores no metrics and keeps no copy of the inventory.
2. **The user's own identity.** Every Proxmox call is made with the ticket of whoever signed in. ProxHaven cannot show or do more than Proxmox allows that person.
3. **Privilege only where it is needed.** The web service has none. The part that needs root does a closed list of things and checks permissions on its own.
4. **Say what is real.** A port is never shown as active if its rule does not exist, a chart never draws a zero it did not receive, and stale data is labeled stale.

## Components

| | `proxhaven-web` | `proxhaven-helper` | `proxhaven-tools` |
|---|---|---|---|
| **Runs as** | `proxhaven`, no capabilities | `root`, bounding set `CAP_NET_ADMIN CAP_NET_RAW` | `root`, no mount sandbox |
| **Listens on** | HTTPS, `listen` from `config.toml` | Unix socket `/run/proxhaven/helper.sock`, user `proxhaven` only | Unix socket `/run/proxhaven-tools/tools.sock`, user `proxhaven` only |
| **Talks to** | Browser, Proxmox API, both sockets | Proxmox API, `iptables`, `wg`, `ip`, `ssh`, Cloudflare API, `systemctl` | Proxmox API, `pct`, `lxc-info`, `ifreload`, the file system, GitHub releases |
| **Stores** | `proxhaven.db`: language preferences and the audit log | Network database and encrypted secrets | Copies of the network files during a change |
| **Binary** | `/usr/bin/proxhaven-web`, interface embedded | `/usr/libexec/proxhaven-helper` | `/usr/libexec/proxhaven-tools` |

Another unit, `proxhaven-guest-task@.service`, runs one installation inside a container (WireGuard or `cloudflared`) with scripts shipped in the package. It is started by the helper and runs outside the helper's sandbox, because `pct exec` needs to enter the container's namespaces.

## Workspace

```text
crates/
├── pve-client   Typed Proxmox VE API client: auth, guests, metrics, tasks, consoles, certificate pinning
├── web          proxhaven-web: Axum server, sessions, live channel, console bridge, embedded interface
├── helper       proxhaven-helper: socket server, operations, vault, network area, takeover
├── tools        proxhaven-tools: files, Docker, usage, the server's own network and updates
├── files        File operations and the worker process that enters containers
├── protocol     Messages between web, helper and tools (length-prefixed JSON, closed enums)
├── network      Pure logic: rule generation and parsing, WireGuard, address following, state comparison
├── cloudflare   Cloudflare API client: tunnels, ingress, DNS
├── legacy       Read-only access to WG Manager's database and NAT rules
├── pve-mock     A simulated Proxmox API, for tests and the end-to-end suite
├── cf-mock      A simulated Cloudflare API
└── lab          Integration tests in network namespaces with real iptables, WireGuard and systemd
frontend/        React 18, TypeScript, Vite, react-router, i18next, xterm.js, noVNC
e2e/             Playwright and axe, against the real binaries and pve-mock
packaging/       systemd units, maintainer scripts, proxhaven-setup, guest task scripts
```

The workspace forbids `unsafe` code and denies every default Clippy lint. The `network` crate has no I/O at all: it turns state into rules and rules back into state, which makes the rule logic testable against real `iptables-save` output.

## Sign-in and sessions

```mermaid
sequenceDiagram
    autonumber
    participant B as Browser
    participant W as proxhaven-web
    participant P as Proxmox API
    B->>W: POST /api/auth/login {username, realm, password}
    W->>P: POST /access/ticket
    alt two-factor enabled
        P-->>W: partial ticket (TOTP required)
        W-->>B: {totp: true}
        B->>W: POST /api/auth/totp {code}
        W->>P: POST /access/ticket (second factor)
    end
    P-->>W: ticket + CSRFPreventionToken
    W-->>B: Set-Cookie __Host-proxhaven=<random id> · {totp: false}
    Note over W: Ticket kept in memory only
    B->>W: GET /api/auth/me
    W-->>B: {userid, csrf, language, capabilities}
```

- The browser never sees the Proxmox ticket. It gets a random session ID in a `__Host-proxhaven` cookie (`HttpOnly`, `Secure`, `SameSite=Strict`) and an anti-CSRF token for the `X-CSRF-Token` header.
- Sessions live in memory: at most 8 hours, ended after 1 hour without activity. The ticket is renewed with Proxmox after an hour of use. Automatic requests (`/api/live`, or any request with `X-Proxhaven-Background`) do not count as activity.
- Failed sign-ins are counted per address and per account: 8 failures in 10 minutes lock that address or account for the rest of the window.

## Live updates

`GET /api/live` is a Server-Sent Events stream shared by all tabs of one session.

- **On demand.** The server queries Proxmox every 5 seconds **only while at least one tab is open**. When the last tab closes, polling stops.
- **Per session.** Data is never shared between accounts: each session polls with its own ticket, so each person sees only what they may see.
- **Backoff.** If Proxmox stops answering, retries slow down to 10, 20 and 40 seconds, up to 60. The stream sends `stale` with the time of the last good data, and the interface says so instead of showing old numbers as current.
- **Expiry.** After three refusals in a row the session is treated as expired and the stream sends `expired`; the interface returns to the sign-in screen.

| Event | Data |
|---|---|
| `overview` | Nodes, guests, storages, alerts, external access, timestamp |
| `stale` | `{ "since": <unix seconds> }` |
| `expired` | none |

History charts (24 hours) come straight from Proxmox RRD data through `GET /api/nodes/{node}/history` and `GET /api/guests/.../history`.

## Consoles

```mermaid
sequenceDiagram
    autonumber
    participant B as Browser
    participant W as proxhaven-web
    participant P as Proxmox
    B->>W: POST /api/guests/{node}/{kind}/{vmid}/console
    W->>P: termproxy / vncproxy (user's ticket)
    P-->>W: port + ticket
    W-->>B: {id, type: term|vnc, password}
    B->>W: GET /api/console/{id} (WebSocket, same origin)
    W->>P: vncwebsocket (user's ticket)
    W-->>B: bytes both ways
```

- A console grant is valid **once**, for **30 seconds**, and only for the session that asked for it.
- The WebSocket checks `Origin` against the request host or the configured `origin`.
- The Proxmox console ticket never reaches the page. `proxhaven-web` authenticates the terminal itself, then relays bytes.
- Only keyboard and mouse input count as activity; terminal resize signals and VNC frame requests do not keep a session alive.

## Power actions and tasks

`POST .../power` starts a Proxmox task (`start`, `shutdown`, `reboot`, `stop`) and returns its UPID. A second request for the same machine while one is running returns `task.busy`, so a double click creates one task, not two. Every action is written to the audit log **before** it runs: if the log cannot be written, the action does not happen.

The task terminal on the dashboard reads `GET /api/nodes/{node}/tasks` (the 30 most recent) and streams a running task's log with `GET /api/tasks/{task}/log?start=N`, 500 lines at a time.

## The helper protocol

`proxhaven-web` and `proxhaven-helper` exchange one request and one response per connection, each framed as a big-endian `u32` length followed by JSON.

```rust
enum Request {
    Status,
    ProxmoxCertificate,
    LegacySnapshot { auth: TicketWire },
    Network { auth: TicketWire, request: NetworkRequest },
}
```

- **Closed list.** There is no "run this command" request, and no path or script fragment ever comes from the web side. Every `NetworkRequest` is one of about thirty typed operations (`save_forward`, `add_vps`, `rotate_keys`, `take`, `undo_takeover`, …).
- **Authorization on the helper side.** Requests that touch the network carry the user's ticket. The helper asks Proxmox whether that user has `Sys.Modify` on `/`, so a compromised web service cannot act as an administrator on its own.
- **Limits.** 64 KiB per request, 8 MiB per response, 30 seconds per call. Unknown fields are rejected.
- **Optimistic concurrency.** Each change carries the `revision` it was based on. If the network changed in the meantime, the helper refuses with `stale` and returns the current view.

## Server tools

`proxhaven-tools` answers five kinds of request: files, Docker, usage, the server's network and updates. Like the helper, it takes one request per connection and checks the user's ticket with Proxmox. File content follows the JSON frame as raw bytes, so a large file never sits in memory.

```mermaid
sequenceDiagram
    autonumber
    participant W as proxhaven-web
    participant T as proxhaven-tools
    participant P as Proxmox
    participant K as Worker process
    W->>T: {ticket, Files {place, op}} + content
    T->>P: who is this, and may they?
    T->>K: start, one per operation
    K->>K: join the container's namespaces
    K-->>T: reply + content
    T-->>W: reply + content
```

- **Uploads** arrive in parts of 8 MiB, written to a hidden file beside the destination. The last part renames it, so a half-sent file never appears under its name.
- **The trash** is a `.proxhaven-trash` folder on the same disk, so deleting is a rename. Saving a file keeps its 10 previous versions there.
- **Docker** output comes from `docker` inside the container, through `pct exec`. Image downloads run in the background, and the page asks for their progress.

### Updating ProxHaven

```mermaid
sequenceDiagram
    autonumber
    participant B as Browser
    participant T as proxhaven-tools
    participant G as GitHub
    participant U as proxhaven-update (systemd unit)
    B->>T: new versions?
    T->>G: list of releases, kept for 1 hour
    T-->>B: versions and release notes
    B->>T: install this version (root@pam, unlocked)
    T->>G: download the package
    T->>T: compare SHA-256, package name and version
    T->>U: start
    U->>U: apt-get install, which restarts the services
    B->>B: the session is gone: reload the page
```

The installation runs in a unit of its own because the package stops `proxhaven-tools` while it is replaced. A failure is kept in a file, so it survives that restart.

### Changing the server's address

```mermaid
stateDiagram-v2
    [*] --> Testing: apply, copy files, schedule undo, ifreload
    Testing --> Kept: confirm within 2 minutes
    Testing --> Restored: undo, or 2 minutes pass
    Testing --> Restored: server restarts (before the network starts)
    Kept --> [*]
    Restored --> [*]
```

Only the lines ProxHaven understands in `/etc/network/interfaces` are rewritten; comments and everything else stay as they were. The undo runs in its own systemd unit, independent of the panel. `proxhaven-network-restore.service` covers a restart in the middle. Interfaces that are not declared in that file are not shown.

## Network state

The helper owns the network area. It keeps a registry of VPS, forwards, Cloudflare accounts and tunnels, with secrets encrypted by a master key (`AES-256-GCM`, bound to the database row). On each refresh it reads the real state of the host and each VPS (`iptables-save`, `wg show`, routes) and compares it with the registry, rule by rule, using the `pxh:<id>` comment.

Shell scripts run by the helper are fixed strings compiled into the binary. Values reach them only as validated variables, never by string concatenation into the script body.

## Interface

A single-page React application, embedded in the binary and served with a strict Content Security Policy.

- **Routing:** `react-router`. Screens: sign-in, dashboard (with the task terminal), machines, machine detail (with files and Docker for containers), console, the server (usage, terminal, files, interfaces), the account, and the network area (ports, VPS, Cloudflare, switch).
- **Data:** a small typed client (`frontend/src/api`) with the same error codes as the server.
- **Charts:** hand-written SVG, with an accessible table view for every chart.
- **Languages:** `i18next` with `pt-BR`, `en` and `es`. A unit test fails if any key exists in one language and not the others.
- **Design:** the "Brasa" theme, light or dark following the system, with an ember-orange accent, tick gauges, a task terminal and layouts for desktop and phone. See [section 6 of the delivery 1 design](superpowers/specs/2026-12-17-proxhaven-delivery-1-design.md#6-interface).

---

<p align="center"><a href="networking.md">← Networking</a> · <a href="README.md">Documentation index</a> · <a href="security-model.md">Security model →</a></p>
