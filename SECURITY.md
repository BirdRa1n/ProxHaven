# Security policy

ProxHaven runs next to Proxmox VE and manages firewall rules, SSH keys and API tokens. Security reports are taken seriously and handled first.

## Supported versions

| Version | Supported |
|---|---|
| `main` | ✅ |
| `0.2.x` | ✅ |
| Older | ❌ |

## Reporting a vulnerability

**Please do not open a public issue.** Report privately through [GitHub Security Advisories](https://github.com/BirdRa1n/ProxHaven/security/advisories/new).

Include, as far as you can:

- the version or commit;
- what an attacker needs (network access, a Proxmox account, a role);
- steps to reproduce, or a proof of concept;
- the impact you expect.

ProxHaven is maintained by one person, so there is no formal response time, but security reports are read first. Fixes are released as soon as they are ready, and you will be credited in the advisory unless you prefer otherwise.

## Scope

In scope:

- `proxhaven-web`, `proxhaven-helper`, the guest task scripts and `proxhaven-setup`;
- the Debian package and its systemd units;
- the interface served by the panel.

Out of scope:

- Proxmox VE itself, WireGuard, OpenSSH, `iptables` and Cloudflare: report those upstream;
- attacks that already require root on the host;
- denial of service by volume.

## How ProxHaven is protected

The full threat model, trust boundaries and every protection in place are described in [docs/security-model.md](docs/security-model.md).
