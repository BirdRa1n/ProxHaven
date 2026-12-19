# ProxHaven: delivery 1 design

Date: 2026-12-17 · Status: **approved on 2026-12-17**

ProxHaven is the Rust rewrite of WG Manager: an alternative panel for Proxmox VE that also handles WireGuard, Cloudflare and the community scripts. The official panel stays installed and working on port 8006.

Independent project, not affiliated with Proxmox Server Solutions GmbH.

## 1. Overall plan

| Delivery | Content |
|---|---|
| **1. Foundation (this document)** | Sign-in, dashboard, machines, console, three languages and the migration preview |
| 2. Network | WireGuard, VPS, forwards, Cloudflare, Sites (Caddy) and the real data migration |
| 3. Scripts | community-scripts.org catalog with pinned versions, review and a live terminal |
| 4. Create and protect | Create and edit machines, backups, snapshots and storage |
| 5. Everything else | Cluster, firewall, users, permissions and the rest of the official panel |

Each delivery gets its own design and its own approval. WG Manager stays in use until the end of delivery 2.

## 2. Goals of delivery 1

At the end, it must be possible to use ProxHaven day to day to see and operate the machines that already exist.

**In scope:**
- sign-in with the Proxmox account, including a second factor;
- dashboard: server resources, alerts, 24-hour charts, machines table and external access;
- machine page: address, configuration, resources and charts;
- start, shut down, reboot and force stop;
- console for containers and VMs;
- tracking of tasks started from the panel;
- Brazilian Portuguese, English and Spanish;
- migration preview, without changing anything.

**Out of scope:** creating or deleting machines, backups, scripts, changing network rules and managing users. Their buttons appear only when the corresponding delivery is ready.

**It would be a failure if:**
- a limited Proxmox account could do more through ProxHaven than through the official panel;
- ProxHaven and WG Manager changed the same network rules;
- a ProxHaven failure affected the official panel or the machines.

## 3. Approaches considered

| Approach | Advantage | Drawback |
|---|---|---|
| **Official API + small root service (chosen)** | Permissions, locks and tasks stay in Proxmox; both panels stay consistent | Each operation takes as long as Proxmox itself |
| Directly on the system, without the API | Lower latency | Redoes permissions and locks; risk of corrupting configuration |
| Hybrid, with metrics read from the system | More frequent charts | Two data sources and an agent per node |

Since both panels coexist, Proxmox must be the single source of truth.

## 4. Architecture

```
Browser ──HTTPS──▶ proxhaven-web ──HTTPS──▶ Proxmox API (8006)
                   (regular user)
                        │
                        └─ Unix socket ──▶ proxhaven-helper (root)
```

**`proxhaven-web`** serves the interface and the API. It runs as an unprivileged system user and does not read `/etc/pve`, SSH keys or WG Manager's database.

**`proxhaven-helper`** does only what requires root. In delivery 1 there are three operations, all read-only:
1. report its own version and state;
2. provide the Proxmox certificate, so the panel can validate the connection;
3. read a copy of WG Manager's database and the host's NAT rules, for the preview and the "External access" card.

### Code organization

```
crates/
  pve-client/   Proxmox API client, with its own types
  protocol/     messages between web and helper
  web/          HTTP server, sessions and the panel API
  helper/       root service
  legacy/       reading WG Manager's database
frontend/       React + TypeScript, embedded in the binary
```

Technical base: Tokio and Axum on the server, rustls for TLS, SQLite for the panel's data, React with Vite for the interface, xterm.js and noVNC for the consoles.

## 5. Security

**Session**
- Sign-in is validated by Proxmox. The password is neither stored nor logged.
- The Proxmox ticket stays only in the server's memory. The browser receives a random identifier in an `HttpOnly`, `Secure`, `SameSite=Strict` cookie.
- The ticket is renewed while in use. The session expires after 8 hours or 1 hour without activity. Restarting the service ends the sessions.
- The limit is 8 failed sign-ins every 10 minutes, per address and per account.

**Permissions**
- Every call uses the user's own ticket. Proxmox decides what they may do.
- The interface hides actions without permission, but that is only a convenience: the API is the barrier.

**Root service**
- The socket accepts only the `proxhaven-web` user, checked by the operating system.
- Messages are a closed list of operations with typed fields. There is no "run command".
- For sensitive operations, the helper receives the ticket and **checks with Proxmox itself** that the user has `Sys.Modify` on `/`. Breaking into the web part is not enough to become root. Known limit: whoever controlled the web part could abuse an administrator's session while it was active.

**Network and browser**
- HTTPS always. Without a custom certificate, the installer generates one.
- The Proxmox certificate is validated. There will be no option to skip the check.
- Requests that change something require an anti-CSRF token. WebSockets check the origin.
- Restrictive content policy, no third-party resources: fonts and icons are embedded.
- The installer asks which address to listen on and suggests the private network one (e.g. Tailscale), never all interfaces without a warning.

**System**
- Both services use systemd isolation: protected file system, no new privileges and access only to the folders they need.
- Every action is logged with user, time, target and result.
- `unsafe` is forbidden in the project's code. CI runs `cargo audit` and `cargo deny`.

## 6. Interface

The visual reference is proposal 8, "Brasa", from the design proposals board. It replaced the lilac prototype of the first version.

- Near-black dark theme with a single orange accent (#ff6a2b). The panel fills the whole window, with no outer frame. The light theme is not part of this delivery.
- A fixed sidebar on the left, split into sections: the main menu (with the machine count and a badge for network alerts), the servers with their Proxmox VE version, and the account with its role and sign out. It collapses to icons, and stays as icons on tablets. On phones it becomes a bottom tab bar, like an app.
- A top bar with search (`Ctrl K`), the live channel state, the alerts menu and the language.
- From top to bottom the dashboard shows: greeting and server, with shortcuts to the alerts and the machines; indicators with the difference from the last 24 h average; the processor of each running machine on one chart (the 6 most active), for 24 hours, 7 days or 30 days, as lines or areas; server usage in tick gauges, ending with the points that need attention; the task terminal and network traffic; the machines table, sortable by column; and external access.
- The sign-in screen has the form on one side and what the panel does on the other, over an animated sketch of the dashboard. On phones it is the form alone.
- The task terminal lists the server's recent tasks, which Proxmox filters by the account's permissions, and shows the selected one's log, read bit by bit while it runs.
- Each metric has a fixed color: processor in orange, memory in cyan, disk in violet and network in green. Gauges and table levels turn amber from 70% and red from 85%.
- Color is never the only signal: states and alerts always have text or an icon, and the number appears next to every gauge.
- Works on phones, with touch targets of at least 44 px. Full keyboard navigation. Animations go away when the system asks for less motion.
- Shut down, reboot and force stop ask for confirmation and name the machine.

**Delivery 1 alerts:** machine or storage disk above 80%, machine set to start with the server but stopped, and differences found by the migration preview.

### Languages

- Brazilian Portuguese, English and Spanish from the first version, with the same texts in all three.
- On the first visit the browser's language applies; if it is not one of the three, English. A manual choice is saved per user.
- Texts live in per-language files, never loose in the code. CI fails if a key is missing from any of them.
- Numbers, dates and plurals follow each language's rules.
- The API returns error codes and the interface translates them. Technical Proxmox messages appear as they are, in the details.

## 7. Live data

- The server queries Proxmox every 5 seconds, **only while someone has the panel open**, and pushes changes to the browser over a continuous channel (SSE).
- Queries use each user's permission, and the cache is never shared between different accounts.
- Chart history comes from Proxmox itself. ProxHaven stores no metrics.
- If Proxmox does not respond, the screen keeps the last data, says since when it has been stale and retries at growing intervals.

## 8. Migration preview

The real import belongs to delivery 2. The preview comes now to find problems early.

1. The helper makes a consistent copy of WG Manager's database. The original is opened read-only.
2. The reader checks the schema version and refuses versions it does not know.
3. The report shows, per type, how many records will be imported and which have problems.
4. Keys and tokens appear only as "present" or "absent".

The reference is the `feature/v2-redesign` branch, which is the code installed today. It includes Sites and "Connect to host", which are missing from `main`.

| Type | Records on 2026-12-17 |
|---|---|
| VPS servers | 2 |
| Forwards | 17 (11 enabled, 6 disabled) |
| Registered containers | 6 |
| Cloudflare tunnels and routes | 5 and 8 |
| Credentials | 1 |
| Sites | 0 |

The report must flag at least the cases already known: rules disabled in the panel but still active on the host, rules on the host with no record in the database, destinations that belong to no registered machine, and a tunnel without a container.

**Rules for delivery 2**, recorded here because they affect the foundation:
- secrets will be stored encrypted, with the key outside the database. This protects copies and backups of the database, not a server already compromised as root;
- ProxHaven takes over the network rules only after WG Manager is stopped, and the process can be undone;
- no old rule is removed without confirmation.

## 9. Installation

- `.deb` package for Debian 13 / Proxmox VE 9, amd64, with a published checksum.
- The server needs no Rust, Node or Python.
- Configuration in `/etc/proxhaven`, data in `/var/lib/proxhaven`.
- Default port **8787**, to coexist with the official panel (8006) and WG Manager (8765).
- Upgrading keeps the data and backs up the database first. Removing the package does not touch Proxmox.

## 10. Tests

- **Proxmox client:** against a simulated server, with real recorded responses and no sensitive data.
- **Security:** an account without permission is refused; the helper refuses another system user, an invalid ticket and an unknown operation; a request without the anti-CSRF token fails.
- **Migration:** sample databases with each known problem; proof that the original does not change.
- **Interface:** sign-in, start, shut down and console flows in all three languages, on desktop and phone.
- **On the real server:** read-only first. Start and shut down will be tested on a machine you choose.

## 11. Done when

1. An account with a second factor signs in, and a limited account sees only what it can see in the official panel.
2. A machine started by ProxHaven shows as running in the official panel, and vice versa, within 10 seconds.
3. The console works on a container and on a VM.
4. No text is left untranslated in the three languages.
5. The preview matches the table in section 8, or explains each difference.
6. At rest, both services together use less than 50 MB of memory. It is a target, to be measured on the server.

## 12. Decisions I made that you can change

- Continue in this repository, on its own branch, and rename it when delivery 2 replaces WG Manager.
- Port 8787.
- 8-hour session, signed out after 1 hour without activity.
- Disk alert from 80%.
- Dark theme only at first.
- English as the default language when the browser's is not one of the three.
