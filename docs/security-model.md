<p align="center"><img src="assets/icons/shield.svg" width="56" alt=""></p>

<h1 align="center">Security model</h1>

<p align="center">What ProxHaven protects, against whom, and how.</p>

---

> [!NOTE]
> To report a vulnerability, follow the [security policy](../SECURITY.md). Do not open a public issue.

## Contents

- [Assets](#assets)
- [Trust boundaries](#trust-boundaries)
- [Threats and protections](#threats-and-protections)
- [Sessions](#sessions)
- [Permissions](#permissions)
- [The root helper](#the-root-helper)
- [Server tools](#server-tools)
- [Secrets](#secrets)
- [Browser and transport](#browser-and-transport)
- [Proxmox certificate](#proxmox-certificate)
- [System hardening](#system-hardening)
- [Supply chain](#supply-chain)
- [Known limits](#known-limits)

## Assets

| Asset | Where it lives | Why it matters |
|---|---|---|
| Proxmox tickets | `proxhaven-web` memory | Act as the user on the whole cluster. |
| SSH keys of each VPS | Helper database, encrypted | Root on the VPS. |
| WireGuard private keys | Helper database (encrypted) and `/etc/wireguard` (`0600`) | Impersonate a tunnel end. |
| Cloudflare API tokens | Helper database, encrypted | Change DNS and tunnels of your zones. |
| Master key | `/var/lib/proxhaven-helper/network.key`, root only | Decrypts all of the above. |
| Files, terminal and network of the server | The host itself | Whoever controls them controls everything else in this table. |
| Firewall rules | Host and VPS kernels | Decide what is exposed to the internet. |

## Trust boundaries

```mermaid
flowchart LR
    subgraph Untrusted
      I[Internet]
      B[Browser]
    end
    subgraph Host["Proxmox VE host"]
      W["proxhaven-web<br/>no privileges"]
      H["proxhaven-helper<br/>root, CAP_NET_ADMIN"]
      T["proxhaven-tools<br/>root, enters containers"]
      P["Proxmox API"]
    end
    subgraph Remote
      V[VPS]
      C[Cloudflare]
    end
    B -- "HTTPS, cookie + CSRF" --> W
    W -- "user's ticket" --> P
    W -- "Unix socket, typed requests" --> H
    H -- "Sys.Modify check" --> P
    W -- "Unix socket, typed requests" --> T
    T -- "account and permission check" --> P
    H -- "SSH, pinned host key" --> V
    H -- "HTTPS, token" --> C
    I -. "forwarded ports only" .-> V
```

1. **Browser → web.** Anyone who can reach the port. Nothing is trusted until Proxmox accepts the credentials.
2. **Web → helper and tools.** The web service is treated as potentially compromised. Both root services accept only typed requests and check rights with Proxmox themselves.
3. **Tools → containers.** A container is treated as hostile. Work on its files happens inside it, with its own rights.
4. **Helper → VPS and Cloudflare.** Remote systems are authenticated (pinned SSH host key, TLS) and touched only through ProxHaven's own chains and the routes you change.

## Threats and protections

| Threat | Protection |
|---|---|
| Password guessing | Proxmox validates every attempt. 8 failures in 10 minutes lock the address (the /64 in IPv6). |
| Locking the owner out on purpose | The account-wide limit (60 failures) does not apply to addresses that signed in to that account in the last 30 days. |
| A forged visitor address | The address header is read only on connections from `trusted_proxies`. |
| A stolen password or session reaching the server | Terminal, files, server network and Docker changes need the password and a second-factor code again, and lock 15 minutes after the last use. |
| A container reaching the server through a file name | The worker enters the container before touching any path, so links resolve inside it. Privileged containers are refused. |
| A network change that cuts the server off | The previous files come back after 2 minutes without confirmation, even if the panel stops or the server restarts. |
| Stolen session cookie | `HttpOnly`, `Secure`, `SameSite=Strict`, `__Host-` prefix. 1-hour idle timeout, 8-hour maximum. |
| Cross-site request forgery | `X-CSRF-Token` header on every non-`GET` request, compared in constant time. WebSockets check `Origin`. |
| Cross-site scripting | No inline scripts allowed by the CSP. React escapes output. No third-party resources. |
| Clickjacking | `frame-ancestors 'none'`. |
| A user doing more than allowed | Every call uses the user's own Proxmox ticket. The interface hides actions, but the API is the barrier. |
| A compromised web service | No capabilities, strict sandbox. Cannot open the network database. Cannot ask the helper for anything without a valid administrator ticket. |
| Command injection through the helper | No "run command" operation. Scripts are fixed strings; values pass as validated variables. Each text field has injection tests. |
| A stolen database backup | Secrets are AES-256-GCM encrypted with a key stored separately. |
| VPS impersonation | SSH host keys are pinned. A changed key stops every operation until reviewed. |
| Lockout during the switch | Automatic rollback scheduled on each machine, independent of your connection. |
| Accidental exposure of the panel | `proxhaven-setup` never suggests a public address and asks before `0.0.0.0`. |

## Sessions

- The password is sent to Proxmox and never written or logged.
- The Proxmox ticket stays in the server's memory. The browser receives a random identifier.
- The ticket is renewed while the session is in use. Sessions end after 8 hours, or after 1 hour without user activity. Restarting `proxhaven-web` ends every session.
- Automatic traffic (the live stream and background refreshes) does not extend a session.

## Permissions

- Proxmox decides what each user may see and do. ProxHaven has no permission model of its own and no "superuser" account.
- The network area requires `Sys.Modify` on `/`, checked by the helper on **every** request, including reads.
- The server's terminal, files and network interfaces are for `root@pam` only. Files, Docker and usage of containers need `Sys.Modify` on `/`. `proxhaven-tools` checks both on every request.
- Task lists and task logs are filtered by Proxmox according to the account.

## The root helper

The helper is, by necessity, as powerful as root: it edits firewall rules and holds SSH keys to every VPS. Its defense is therefore not what it *can* do but what it *accepts* to do.

- The socket accepts only the `proxhaven-web` user, checked with `SO_PEERCRED` by the kernel.
- Requests are a closed set of typed operations. Unknown fields are rejected. Sizes are bounded.
- Network requests carry the user's ticket, and the helper verifies `Sys.Modify` on `/` with Proxmox before acting.
- On its own, without a user, the helper only reads state and updates the address of rules that were already authorized.
- Every change is written to the audit log: who, when, what. Never the value of a secret.

## Server tools

`proxhaven-tools` is a third service, separate from the helper so that the helper can keep its sandbox. It runs as root without a mount sandbox, because it has to show the real disk and enter containers.

**Unlocking.** A session starts locked, unless you signed in with a TOTP code. Unlocking repeats the sign-in with Proxmox, password and code, because Proxmox has no call that checks only the code. An account without a second factor cannot unlock. The web service enforces the lock; reading Docker and usage does not need it.

**Requests.** The socket accepts only the `proxhaven-web` user. Each request carries the user's ticket, the account is read from the ticket Proxmox signed and not from what the web service says, and operations are a closed list. There is no "run command" request.

**Files.** Each operation runs in its own short-lived process. For a container, that process first joins its user and mount namespaces and takes the identity of the container's root. On the server:

- `/etc/pve`, `/proc`, `/sys` and `/dev` are read-only;
- `/etc/pve/priv` and ProxHaven's own databases, keys and sockets are not shown at all;
- saving compares the version you opened, so nobody's change is overwritten silently, and keeps the previous version in the trash.

This protects against accidents and against a bug in the panel's file screen. It is not a barrier against `root@pam` itself, who also has a terminal.

**Docker.** Fixed scripts run through `pct exec`. Names and identifiers are validated and passed as arguments, never joined into a script.

**Updates.** The request only names a version. The repository and the file name are fixed in the code, downloads are HTTPS only, and the package is installed only if it is newer than the running version, its SHA-256 matches the one GitHub computed when it was published, and it identifies itself as that version of ProxHaven. Only `root@pam`, with the session unlocked, can install. Release notes are shown as text, never as HTML.

**Audit log.** Reading a file, every change, every Docker action, every network change and every update are recorded with account and address. Listing folders is not.

## Secrets

- SSH keys, WireGuard keys and Cloudflare tokens are encrypted with AES-256-GCM. The ciphertext is bound to its database row, so it cannot be moved to another record.
- The master key is a separate file readable only by root. This protects copies of the database, not a server already compromised as root.
- Secrets go in but never come out: the API only reports that a secret is present. The one exception is a new device's WireGuard configuration, shown once at creation.
- `ssh` receives its key through a file in a root-only runtime directory, deleted after use.
- Container tasks delete their secrets on exit, even after `SIGKILL` (`ExecStopPost`).

## Browser and transport

- HTTPS always, with a generated certificate when none is configured.
- Response headers on every request:

  ```http
  Content-Security-Policy: default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'
  X-Content-Type-Options: nosniff
  Referrer-Policy: no-referrer
  Cache-Control: no-store          (API responses only)
  ```

  `style-src` allows inline styles because xterm.js creates them. Scripts are never inline.
- Fonts and icons are embedded. The interface makes no request to any other host.

## Proxmox certificate

ProxHaven does not trust the system CA store for the Proxmox API, and there is no option to disable verification. Instead, the helper reads the certificate Proxmox actually serves from `/etc/pve/local` (`pveproxy-ssl.pem`, then `pve-ssl.pem`), and the web service accepts **exactly that certificate** and no other. This works with both the default self-signed certificate and a custom one. A mismatch returns `pve.certificate`.

## System hardening

| | `proxhaven-web` | `proxhaven-helper` |
|---|---|---|
| User | `proxhaven` | `root` |
| Capabilities | none | `CAP_NET_ADMIN`, `CAP_NET_RAW` |
| `NoNewPrivileges` | yes | yes |
| `ProtectSystem` | `strict` | `strict` |
| Writable paths | its state directory | `/etc/wireguard`, `/etc/iptables`, `/etc/sysctl.d`, `/proc/sys/net/ipv4/ip_forward`, `/run/xtables.lock`, its state and runtime directories |
| Hidden or read-only | `/etc/pve` and WG Manager inaccessible | `/etc/pve` and WG Manager read-only |
| Address families | `AF_UNIX AF_INET AF_INET6` | plus `AF_NETLINK` |
| System calls | `@system-service` minus `@privileged @resources` | `@system-service` |
| Other | `MemoryDenyWriteExecute`, `ProtectProc=invisible`, `PrivateDevices`, `PrivateTmp`, `ProtectKernel*`, `RestrictNamespaces`, `RestrictSUIDSGID`, `LockPersonality` | same |

Both services use `UMask=0077`.

`proxhaven-tools` has almost none of these protections, and cannot: a private mount namespace would hide the real disk, and `NoNewPrivileges`, system call filters or `RestrictNamespaces` stop it from entering containers. Its unit file explains each omission. If you do not need the server tools, turn it off with `systemctl disable --now proxhaven-tools`; the rest of the panel keeps working.

## Supply chain

- `unsafe` code is forbidden in every crate (`unsafe_code = "forbid"`), and Clippy runs with every default lint denied.
- CI runs `cargo audit`, `cargo deny` (licenses, advisories, sources) and `npm audit` on every push.
- Releases are built in CI from a tag, in a clean `debian:trixie` container, and published with `SHA256SUMS`.
- Lock files (`Cargo.lock`, `package-lock.json`) are committed and builds use `--locked` / `npm ci`.

## Known limits

- **A compromised web service can ride an active administrator session.** It cannot become root on its own, but while an administrator is signed in it holds that ticket and could send network requests with it. The unlock is enforced by the web service, so with the ticket of `root@pam` it could also use the server tools.
- **Updates trust the GitHub repository.** Packages are not signed with a separate key, so someone who controls the repository or its releases could publish a malicious version. It is never installed on its own: `root@pam` has to accept it.
- **Root on the host defeats encryption at rest.** The master key is on the same machine.
- **Cloud firewalls are out of scope.** ProxHaven reminds you when a TCP port is not reachable but cannot open it for you.
- **A container's own console does not need unlocking.** It goes through Proxmox with the same rights as in the official panel.
- **An open terminal is not closed when the session locks.** It closes when the session ends.
- **Going from a fixed address to DHCP does not update `/etc/hosts`**, where Proxmox keeps the server's address. Reserve the same address on the router, or edit the file.
- **IPv6 forwarding is not supported yet.**

---

<p align="center"><a href="architecture.md">← Architecture</a> · <a href="README.md">Documentation index</a> · <a href="api.md">HTTP API →</a></p>
