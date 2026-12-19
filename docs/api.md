<p align="center"><img src="assets/icons/console.svg" width="56" alt=""></p>

<h1 align="center">HTTP API</h1>

<p align="center">The API behind the ProxHaven interface: every endpoint, payload and error code.</p>

---

> [!IMPORTANT]
> This API is built for ProxHaven's own interface and **is not yet a stable public API**. It may change between versions; the changelog lists breaking changes. For automation, prefer the [Proxmox VE API](https://pve.proxmox.com/pve-docs/api-viewer/) directly.

## Contents

- [Conventions](#conventions)
- [Errors](#errors)
- [Authentication](#authentication)
- [Dashboard and live data](#dashboard-and-live-data)
- [Machines](#machines)
- [Tasks](#tasks)
- [Consoles](#consoles)
- [Files](#files)
- [Docker](#docker)
- [Usage](#usage)
- [Server network](#server-network)
- [Updates](#updates)
- [Network](#network)
- [Preferences](#preferences)

## Conventions

| | |
|---|---|
| **Base path** | `/api` |
| **Format** | JSON in and out (`Content-Type: application/json`), UTF-8 |
| **Authentication** | `__Host-proxhaven` session cookie, set by sign-in |
| **Writes** | Every method other than `GET` and `HEAD` needs the `X-CSRF-Token` header, with the `csrf` value from `GET /api/auth/me` |
| **Background requests** | Send `X-Proxhaven-Background: 1` on automatic refreshes so they do not keep an idle session alive |
| **Body size** | 64 KiB at most; 8 MiB for file content |
| **Times** | Unix seconds |
| **Bytes** | Raw byte counts; CPU as a fraction of the machine's cores (`0.25` = 25 %) |
| **Caching** | Every API response has `Cache-Control: no-store` |
| **Unknown routes** | `404` with a JSON error, never the interface's HTML |

Path parameters:

| Parameter | Values |
|---|---|
| `{node}` | A Proxmox node name. Only valid host names are accepted. |
| `{kind}` | `lxc` (container) or `qemu` (VM) |
| `{vmid}` | Machine number |
| `{task}` | A Proxmox UPID, URL-encoded |

## Errors

Failures behind the panel are `503`, never `502` or `504`, because Cloudflare replaces the body of those two with its own page. Every error has the same shape. `code` is stable and translated by the interface; `detail`, when present, carries Proxmox's original message.

```json
{ "code": "pve.forbidden", "detail": "Permission check failed (/vms/101, VM.PowerMgmt)" }
```

| Status | Code | Meaning |
|---|---|---|
| `401` | `auth.expired` | No session, or it ended. Sign in again. |
| `401` | `auth.invalid` | Wrong user, password or realm. |
| `401` | `auth.totp_invalid` | Wrong second-factor code. |
| `429` | `auth.rate_limited` | Too many failed sign-ins for this address or account. |
| `403` | `auth.locked` | The session is locked. Call `POST /api/auth/unlock` and repeat. |
| `403` | `auth.tfa_required` | The account has no second factor, so it cannot unlock. |
| `403` | `tools.root_only` | Only `root@pam` may do this. |
| `503` | `tools.offline` | `proxhaven-tools` did not answer. |
| `403` | `csrf.invalid` | Missing or wrong `X-CSRF-Token`, or a console request from another origin. |
| `403` | `pve.forbidden` | Proxmox refused: the account lacks the permission. |
| `404` | `not_found` | Unknown route. |
| `404` | `guest.not_found` | The machine does not exist or is not visible to this account. |
| `404` | `migration.not_installed` | WG Manager is not installed. |
| `409` | `migration.unsupported` | WG Manager's database has a schema ProxHaven does not know. |
| `409` | `task.busy` | A power action for this machine is still running. |
| `422` | `request.invalid` | The body or a parameter is malformed. |
| `503` | `pve.unreachable` | Proxmox did not answer. |
| `503` | `pve.certificate` | Proxmox served a certificate other than the one it uses on disk. |
| `503` | `pve.error` | Any other Proxmox error; see `detail`. |
| `500` | `internal` | Unexpected failure. The log has the details. |

Network requests have their own codes; see [Network errors](#network-errors). So do the server tools; see [Tool errors](#tool-errors).

## Authentication

### `GET /api/auth/realms`

Sign-in realms offered by Proxmox. No session needed.

```json
[{ "id": "pam", "comment": "Linux PAM standard authentication", "default": true },
 { "id": "pve", "comment": "Proxmox VE authentication server", "default": false }]
```

### `POST /api/auth/login`

```json
{ "username": "alice", "realm": "pve", "password": "…" }
```

Sets the session cookie. `totp: true` means a second factor is required: the session is pending for 5 minutes until `POST /api/auth/totp` succeeds.

```json
{ "totp": false }
```

### `POST /api/auth/totp`

```json
{ "code": "123456" }
```

### `POST /api/auth/unlock`

```json
{ "password": "…", "code": "123456" }
```

Unlocks the session for 15 minutes, renewed by each protected request that does not carry `X-Proxhaven-Background`. Failures count towards the sign-in limit. Signing in with a TOTP code also unlocks.

### `GET /api/auth/logins`

Recent sign-ins of the account.

```json
[{ "at": "2026-12-19T12:00:00Z", "ip": "203.0.113.7" }]
```

### `POST /api/auth/logout`

Ends the session and clears the cookie. Needs `X-CSRF-Token`.

### `GET /api/auth/me`

```json
{
  "userid": "alice@pve",
  "csrf": "4f0c…",
  "language": "en",
  "capabilities": { "admin": false, "root": false, "updates": false }
}
```

`language` is `null` until the user picks one. `admin` is `true` when the account has `Sys.Modify` on `/`, and controls whether the interface shows the network area. `root` is `true` for `root@pam`. `updates` is `true` for administrators, unless `check_updates` is off.

## Dashboard and live data

### `GET /api/overview`

Everything the dashboard shows, filtered by the account's permissions.

```jsonc
{
  "nodes":    [{ "name": "pve", "online": true, "cpu": 0.18, "threads": 16, "mem": 21474836480, "mem_max": 68719476736, "uptime": 864000, "version": "9.3.2" }],
  "guests":   [{ "node": "pve", "kind": "lxc", "vmid": 101, "name": "web", "running": true, "cpu": 0.04, "cores": 2,
                 "mem": 536870912, "mem_max": 2147483648, "disk": 3221225472, "disk_max": 8589934592,
                 "uptime": 86400, "template": false, "ip": "192.168.1.21", "onboot": true }],
  "storages": [{ "node": "pve", "name": "local-lvm", "used": 107374182400, "total": 498216206336, "active": true }],
  "alerts":   [{ "code": "guest.disk_high", "subject": "web", "value": 0.86, "guest": { "node": "pve", "kind": "lxc", "vmid": 101 } }],
  "external": { "rules": [], "routes": [] },
  "at": 1797640000
}
```

`disk` is `null` when Proxmox reports no usage, which is the case for VMs.

**Alert codes**

| Code | When |
|---|---|
| `guest.disk_high` | A container's disk is above 80 %. |
| `storage.high` | A storage is above 80 %. |
| `guest.should_run` | A machine set to start on boot is stopped. |
| `migration.issues` | The switch inspection found differences to review. |
| `network.rule_missing` | A forward is recorded but its rule is missing. |
| `network.vps_silent` | A VPS does not respond. |
| `network.tunnel_down` | A WireGuard or Cloudflare tunnel is down. |
| `network.address_taken` | A machine's new address belongs to something else; its rule was kept. |
| `network.address_outside_lan` | A machine's new address is outside the LAN; its rule was kept. |
| `network.legacy_running` | WG Manager was started again after the switch. |

### `GET /api/live`

`text/event-stream`. The same data as `/api/overview`, pushed every 5 seconds while at least one tab of the session is open.

```text
event: overview
data: {"nodes":[…],"guests":[…],"storages":[…],"alerts":[…],"external":null,"at":1797640005}

event: stale
data: {"since":1797640005}

event: expired
data: {}
```

### `GET /api/nodes/{node}/history`

Node samples from Proxmox RRD data, at most 288 points (5-minute averages for one day).

| Query | Values | Default |
|---|---|---|
| `range` | `day`, `week`, `month` | `day` (the last 24 hours) |

Any other `range` is refused with `422 request.invalid` before Proxmox is called.

```json
[{ "time": 1797553600, "cpu": 0.12, "mem": 19327352832, "net_in": 120400, "net_out": 80210 }]
```

Fields are `null` where Proxmox has no value; the interface leaves a gap instead of drawing a zero.

### `GET /api/migration`

The switch inspection report, read-only. Needs `Sys.Modify` on `/`.

## Machines

### `GET /api/guests/{node}/{kind}/{vmid}`

```json
{
  "guest":   { "node": "pve", "kind": "lxc", "vmid": 101, "name": "web", "running": true, "…": "…" },
  "detail":  { "ip": "192.168.1.21", "os": "debian", "storage": "local-lvm", "onboot": true },
  "storages": [ … ],
  "can":     { "power": true, "console": true }
}
```

`can` reflects the account's Proxmox permissions on this machine (`VM.PowerMgmt`, `VM.Console`).

### `GET /api/guests/{node}/{kind}/{vmid}/history`

Samples for one machine, same shape and same `range` parameter as node history. The dashboard uses it for the **Processor by machine** chart (24 h, 7 days or 30 days).

### `POST /api/guests/{node}/{kind}/{vmid}/power`

```json
{ "action": "shutdown" }
```

`action` is `start`, `shutdown`, `reboot` or `stop` (force). Returns the Proxmox task:

```json
{ "task": "UPID:pve:0003A1B2:01F4C3D5:67E1A2B3:vzshutdown:101:alice@pve:" }
```

The action is written to the audit log before it starts. A second request for the same machine while the first is running gets `409 task.busy`.

## Tasks

### `GET /api/nodes/{node}/tasks`

The 30 most recent tasks on the node, newest first, filtered by Proxmox for the account.

```json
[{ "id": "UPID:pve:…:vzdump:101:root@pam:", "type": "vzdump", "target": "101", "user": "root@pam",
   "start": 1797639900, "end": null, "running": true, "ok": null, "message": null }]
```

### `GET /api/tasks/{task}`

```json
{ "running": false, "ok": true, "message": "OK" }
```

### `GET /api/tasks/{task}/log?start=N`

Up to 500 log lines starting after line `N` (default `0`). Poll with the last `n` you received to stream a running task.

```json
[{ "n": 1, "t": "INFO: starting new backup job: vzdump 101 --mode snapshot" },
 { "n": 2, "t": "INFO: Starting Backup of VM 101 (lxc)" }]
```

## Consoles

### `POST /api/guests/{node}/{kind}/{vmid}/console`

Creates a one-time console grant, valid for 30 seconds.

```json
{ "id": "b3f1…", "type": "term", "password": null }
```

`type` is `term` for containers (xterm.js) and `vnc` for VMs (noVNC). `password` is the VNC password, when there is one.

### `POST /api/nodes/{node}/console`

The same for a terminal on the server itself. Only `root@pam`, with the session unlocked.

### `GET /api/console/{id}`

WebSocket upgrade. The `Origin` header must match the request host or the configured `origin`. The grant is consumed on connect. The connection closes when the session ends.

## Files

`{place}` is `host` (only `root@pam`) or the number of a container (`Sys.Modify` on `/`). Every request needs an unlocked session.

### `POST /api/files/{place}`

One operation, named by `op`:

| `op` | Fields | Reply (`type`) |
|---|---|---|
| `list` | `path` | `folder`: `path`, `entries`, `truncated`, `read_only`, `free`, `total` |
| `disks` | | `disks` |
| `read` | `path` | `text`: `path`, `text`, `version`, `mode`, `read_only` |
| `create_folder` | `path` | `done` |
| `move` | `from`, `to` | `done` |
| `permissions` | `path`, `mode` (decimal: `420` is `0644`) | `done` |
| `trash` | `path` | `done` |
| `trash_list` | `path`, any path on the disk | `trash`: `entries` |
| `restore` | `path`, `id` | `done` |
| `purge` | `path`, `id` (`null` empties the trash) | `done` |
| `cancel_upload` | `dir`, `upload` | `done` |

### `PUT /api/files/{place}/content`

The body is the raw content. The operation goes in the `X-Proxhaven-Op` header as JSON, with every non-ASCII character escaped (`\u00e7`).

| `op` | Fields | Reply |
|---|---|---|
| `write` | `path`, `version` from `read`, or `null` for a new file | `saved`: `version` |
| `upload` | `dir`, `name`, `upload` (an identifier you choose), `offset`, `size` (whole file), `replace` | `uploaded`: `received`, `done` |

### `POST /api/files/{place}/download`

`{ "path": "/etc/hosts" }` returns `{ "id": "…" }`, a single-use identifier for `GET /api/download/{id}`, which sends the file.

## Docker

### `POST /api/docker/{vmid}`

Docker inside a container. Needs `Sys.Modify` on `/`; the operations that change something also need an unlocked session.

| `op` | Fields | Unlock | Reply (`type`) |
|---|---|---|---|
| `show` | | no | `overview`: `version`, `containers`, `images`, `disk` |
| `stats` | | no | `stats`: processor, memory, network and disk per container. Takes about 2 seconds. |
| `logs` | `id` | no | `logs`: `text` |
| `progress` | | no | `progress`: `pull`, the last image download |
| `start`, `stop`, `restart` | `id` | yes | `done` |
| `pull` | `image` | yes | `done`; the download goes on in the background |
| `remove_image` | `id` | yes | `done` |
| `prune` | | yes | `pruned`: `freed` |

Sizes, dates and status texts are the ones Docker prints, in English.

## Usage

### `GET /api/usage/{place}`

Disks and network interfaces of the server or of a container. Needs the same account as [Files](#files), but not an unlocked session.

## Server network

### `POST /api/host-network`

Only `root@pam`, with the session unlocked. Every operation replies with the current state: `revision`, `interfaces`, `undo_at`, `trying`, `pending_elsewhere`.

```json
{ "op": "apply", "revision": "…", "name": "vmbr0", "enabled": true,
  "v4": { "mode": "static", "address": "192.0.2.10/24", "gateway": "192.0.2.1" },
  "v6": { "mode": "auto" } }
```

- `v4.mode`: `off`, `dhcp` or `static`. `v6.mode`: `off`, `auto`, `dhcp` or `static`.
- After `apply`, send `{ "op": "confirm" }` before `undo_at`, or the previous configuration returns. `{ "op": "undo" }` returns at once.
- `{ "op": "show" }` only reads.

## Updates

Both endpoints answer `404` when `check_updates` is `false`.

### `GET /api/updates`

Requires `Sys.Modify` on `/`. The answer from GitHub is kept for 1 hour.

```json
{
  "current": "1.0.0",
  "releases": [{ "version": "1.1.0", "notes": "### Added\n\n- …", "published": "2030-01-01T00:00:00Z" }],
  "installing": null,
  "failed": null
}
```

`releases` holds only versions newer than `current`, newest first, with notes in Markdown. `installing` is the version being installed. `failed` is `{ "version", "detail" }` after an attempt that did not work.

### `POST /api/updates`

Only `root@pam`, with the session unlocked. Body: `{ "version": "1.1.0" }`, which must be the newest one. Replies at once with the same object; poll `GET` for the progress. At the end the panel restarts and every session ends.

### Tool errors

| Status | Code | Meaning |
|---|---|---|
| `409` | `tools.guest_stopped` | The container is off or on another server. |
| `409` | `tools.privileged` | Files of privileged containers are refused. |
| `422` | `files.invalid_path` | The path is malformed. |
| `404` | `files.not_found` | It does not exist. |
| `403` | `files.denied` | The system refused, or the path belongs to ProxHaven. |
| `409` | `files.exists`, `files.not_folder`, `files.is_folder`, `files.special`, `files.binary`, `files.read_only` | The item does not allow the operation. |
| `409` | `files.changed` | The file changed since `version`. |
| `409` | `files.other_disk` | Moving between disks is not supported. |
| `413` | `files.too_large` | Too large for the editor or for one part. |
| `507` | `files.no_space` | The disk is full. |
| `500` | `files.failed` | Any other failure; see `detail`. |
| `409` | `docker.missing` | Docker is not installed in the container. |
| `409` | `docker.busy` | An image is already being downloaded there. |
| `503` | `docker.failed` | Docker refused; `detail` has its message. |
| `422` | `hostnet.invalid` | An address or combination is not valid. |
| `409` | `hostnet.changed` | The configuration changed since `revision`. |
| `409` | `hostnet.pending` | A change is waiting, here or in the official panel. |
| `409` | `hostnet.expired` | It had already been undone when you confirmed. |
| `409` | `hostnet.unsupported` | The interface uses something the panel does not edit. |
| `503` | `hostnet.failed` | The system did not apply it. |
| `503` | `update.offline` | GitHub did not answer. |
| `409` | `update.busy` | An update is already being installed. |
| `409` | `update.changed` | That is not the newest version. |

## Network

All network operations go through one endpoint and require `Sys.Modify` on `/`, verified by the root helper on every call.

### `GET /api/network`

The current `NetworkView`: `revision`, `editable`, `vps`, `forwards`, `accounts`, `tunnels`, `issues` and `takeover`.

### `POST /api/network`

```json
{ "revision": 42, "op": { "op": "save_forward", "forward": { … } } }
```

`revision` is the one the change is based on. If the network changed since then, the request is refused with `network.stale`.

The reply is one of:

| `reply` | Contents |
|---|---|
| `view` | `{ "reply": "view", "view": NetworkView }` |
| `device` | The new device's WireGuard configuration, shown once, plus the view |
| `task` | A container task that is still running; poll it with `show_task` |

<details>
<summary><b>Operations</b></summary>

| Group | `op` | Fields |
|---|---|---|
| Read | `show` | |
| Ports | `save_forward` | `forward` |
| | `remove_forward` | `id` |
| | `reapply` | `vps` (or `null` for all) |
| VPS | `add_vps` | `name`, `host`, `port`, `user`, `key` |
| | `trust_host_key` | `id`, `key` |
| | `detect_vps` | `id` |
| | `install_wireguard` | `id` |
| | `connect_host` | `id` |
| | `remove_vps` | `id`, `forwards` (the list you confirmed) |
| WireGuard | `add_device` | `vps`, `name` |
| | `remove_peer` | `vps`, `key` |
| | `rotate_keys` | `id` |
| Containers | `run_guest_task` | `vmid`, `task` |
| | `show_task` | `id` |
| Cloudflare | `add_account` | `name`, `account`, `token` |
| | `remove_account` | `id` |
| | `create_tunnel` | `account`, `name`, `vmid` |
| | `adopt_tunnel` | `account`, `tunnel`, `place` |
| | `remove_tunnel` | `id` |
| | `save_route` | `route` |
| | `remove_route` | `tunnel`, `host` |
| Switch | `inspect` | |
| | `decide` | `finding`, `choice` |
| | `back_up` | |
| | `stop_legacy` | |
| | `take`, `keep`, `give_back` | `place` |
| | `undo_takeover` | |
| | `remove_leftovers` | `findings` |
| | `clean_up` | |

</details>

### Network errors

A refused network request returns a `network.*` code, with `detail` when there is more to say (for example, which program holds a port). A request from an account without `Sys.Modify` on `/` gets `403 pve.forbidden`.

<details>
<summary><b>All network codes</b></summary>

| Status | Code | Meaning |
|---|---|---|
| `404` | `network.not_found` | The item no longer exists; someone else may have removed it. |
| `409` | `network.stale` | The network changed since `revision`. Reload with `GET /api/network` and try again. |
| `409` | `network.busy` | Another change is in progress. |
| `409` | `network.legacy_active` | WG Manager still owns the network. Do the switch first. |
| `409` | `network.port_in_use` | The port is already used on the VPS; `detail` says by whom. |
| `409` | `network.no_gateway` | The Proxmox server is not in this VPS's tunnel yet. Connect it first. |
| `409` | `network.host_key_unknown` | The VPS host key has not been confirmed yet. |
| `409` | `network.host_key_changed` | The VPS presented a different host key; access is stopped. |
| `409` | `network.guest_stopped` | The machine is off. |
| `409` | `network.other_tunnel` | The machine already uses another Cloudflare tunnel. |
| `409` | `network.dns_elsewhere` | The DNS record points elsewhere; `detail` shows where. |
| `409` | `network.tunnel_in_use` | The tunnel is still in use. |
| `409` | `network.confirmation_mismatch` | The list changed after you saw it. Confirm the current list. |
| `409` | `network.takeover_order` | Switch steps must follow the order shown. |
| `409` | `network.rollback_unavailable` | The automatic rollback could not be prepared on that machine, so nothing was changed. |
| `409` | `network.expired` | The time ran out. Check the current state before trying again. |
| `422` | `network.invalid_target` | The destination cannot receive ports (the host itself, or the tunnel). |
| `422` | `network.address_unknown` | The machine's address is unknown: it is off, or it is a VM without the QEMU agent. |
| `422` | `network.guest_unsupported` | Automatic installation needs a Debian or Ubuntu container. |
| `503` | `network.unreachable` | The VPS did not answer. Nothing was changed. |
| `503` | `network.denied` | The VPS refused SSH access. Check the user and key. |
| `503` | `network.cloudflare_denied` | Cloudflare refused the token, or it lacks a permission. |
| `503` | `network.cloudflare_unreachable` | The Cloudflare API did not answer. |
| `503` | `network.cloudflare_failed` | Cloudflare refused the change. |
| `500` | `network.failed` | The change failed on the machine. Check the current state. |

</details>

## Preferences

### `PUT /api/prefs`

```json
{ "language": "en" }
```

`language` is `en`, `pt-BR` or `es`. Saved per account.

---

<p align="center"><a href="security-model.md">← Security model</a> · <a href="README.md">Documentation index</a> · <a href="development.md">Development →</a></p>
