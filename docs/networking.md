<p align="center"><img src="assets/icons/network.svg" width="56" alt=""></p>

<h1 align="center">Networking</h1>

<p align="center">VPS, WireGuard, port forwards, Cloudflare tunnels and the switch from WG Manager.</p>

---

## Contents

- [Who can use it](#who-can-use-it)
- [How a forwarded port travels](#how-a-forwarded-port-travels)
- [VPS and WireGuard](#vps-and-wireguard)
- [Ports](#ports)
- [Following a machine's address](#following-a-machines-address)
- [Cloudflare](#cloudflare)
- [Switching from WG Manager](#switching-from-wg-manager)
- [Firewall rules in detail](#firewall-rules-in-detail)
- [When something fails](#when-something-fails)

## Who can use it

The **Network** area is for administrators only: accounts with `Sys.Modify` on `/` in Proxmox. The root helper asks Proxmox for this permission **on every request**, including requests that only read, using the signed-in user's own ticket. A non-administrator never sees the menu item, and calling the API directly returns `pve.forbidden`.

Only one panel changes the network at a time. While WG Manager is installed and in charge, the Network area is read-only and shows the switch screen instead.

## How a forwarded port travels

<p align="center">
  <img src="assets/port-paths.svg" alt="A port is forwarded from the VPS either directly to a guest with its own WireGuard peer, or through the Proxmox host to a guest on the local network" width="100%">
</p>

A client connects to a public port on the VPS. The VPS rewrites the destination in its `PXH-PRE` chain and sends the packet into the WireGuard tunnel. From there it takes one of two paths:

| Path | When | How |
|---|---|---|
| **Direct** | The target machine runs its own WireGuard peer on that VPS. | VPS → WireGuard → machine. |
| **Through the host** | Any other machine, or a plain LAN address. | VPS → WireGuard → Proxmox host (`wgN`) → second DNAT in the host's `PXH-PRE` → bridge → machine. |

ProxHaven picks the path for you. You can override it under **Advanced** in the port form.

## VPS and WireGuard

### Adding a VPS

1. **Network → VPS → Add.** Give a name, the address, the SSH port, a user and its private key. The user must be `root` or have passwordless `sudo`.
2. ProxHaven connects and shows the **SSH host key fingerprint**. Compare it with the one your provider shows, then confirm. The key is pinned from then on: if it ever changes, every operation on that VPS stops with `network.host_key_changed` until you review it.
3. **Detect** reads what already exists: WireGuard interfaces, peers, ports in use and firewall mode (`iptables-legacy` or `nf_tables`).
4. **Install WireGuard**, if missing. This is the only thing ProxHaven ever installs on a VPS, and only when you click it.
5. **Connect the host.** Creates the tunnel between the VPS and the Proxmox server, on port `51820/udp` of the VPS.

Your cloud provider's firewall is not managed by ProxHaven. Allow the WireGuard port, and the public ports you forward, in the provider's console.

### Peers

For each tunnel the panel shows every peer with its last handshake and traffic. You can add:

- **A Proxmox machine.** WireGuard is installed inside the container by an isolated systemd task, and the machine gets its own peer. Ports to it then take the direct path.
- **An external device** (phone, laptop). The configuration, with its private key, is shown **once**, at creation. ProxHaven does not keep a readable copy.

### Rotating keys

A button per tunnel, never automatic. New keys are installed on both ends; if the handshake does not come back within 30 seconds, the previous keys are restored.

### Removing a VPS

Removing a VPS with active ports asks you to confirm the exact list of forwards that will stop working. The VPS itself is left as it is, except for the `PXH-*` chains.

> [!NOTE]
> Before any change to a WireGuard file, on the host or on a VPS, a copy is saved next to it.

## Ports

**Network → Ports → New**: choose the VPS, the public port, the protocol (TCP, UDP or both), the **machine** and its port.

- **A machine, not an address.** You pick a container or VM, and ProxHaven finds its address. A plain IP is also accepted, for devices on the local network that are not Proxmox guests.
- **Busy ports are refused, with the reason.** A port already used by a program on the VPS (for example `nginx` on 80 and 443, `sshd` on 22) or by another rule, including rules not created by ProxHaven, is refused, and the message says by whom (`network.port_in_use`).
- **Real state.** Each rule is compared with what actually exists on the VPS and on the host:

  | State | Meaning |
  |---|---|
  | **Active** | Present everywhere it should be. |
  | **Partial** | Present on one side only. **Try again** re-applies it. |
  | **Missing** | Recorded, but not present anywhere. |
  | **No response** | The VPS cannot be reached. Never shown as active. |

- **Reachability test.** After creating a TCP port, ProxHaven connects to the public address. If that fails, it reminds you to open the port in the provider's firewall. UDP cannot be confirmed this way, and the screen says so.

## Following a machine's address

Machines that get their address by DHCP may change it. For every machine with rules, the helper reads its address every 30 seconds and changes the rules only when **all** of these hold:

- two consecutive readings agree;
- the new address is inside the host's LAN;
- it does not belong to the host, the gateway or another machine.

When in doubt, the rule is kept and an alert appears on the dashboard (`network.address_taken`, `network.address_outside_lan`). VMs need the QEMU guest agent for their address to be known; without it, the rule keeps a fixed address.

## Cloudflare

**Network → Cloudflare** manages accounts, tunnels and public hostnames.

1. **Add an account** with an API token that can edit Cloudflare Tunnel and DNS for your zones. The token is encrypted at rest and never shown again.
2. **Create a tunnel** for a container, or **adopt** an existing one: tunnels without a machine and the host's own tunnel are listed and can be linked. `cloudflared` can be installed in the container by an isolated task.
3. **Add public hostnames**: hostname, service and target.

ProxHaven is careful with what it did not create:

- Before writing, it reads the current tunnel configuration and changes only what you changed. Routes created elsewhere are kept and labeled "created outside the panel".
- A DNS record is written only if it does not exist or already points at the tunnel. If it points elsewhere, you are asked first (`network.dns_elsewhere`). It is deleted only if it still points at the tunnel.
- Two identical hostnames on one tunnel get a warning, because only the first one is used.

## Switching from WG Manager

<p align="center">
  <img src="assets/takeover.svg" alt="The switch in five steps with a 2-minute rollback and 30-day undo" width="100%">
</p>

The switch takes over WG Manager's rules **in place**: tunnels and machines are not touched, and there is no interruption, or a few seconds at most. Each step needs your confirmation, and nothing changes on the network until step 4.

1. **Inspect.** Compares WG Manager's database with the rules actually present on the host and on each VPS. Every difference becomes a finding that asks for a decision: **bring it**, **leave it as it is** (the default) or **remove it later**. It recognizes WireGuard addresses inside VMs, rules that use the same port with another destination, and routes without a tunnel.
2. **Back up.** Copies WG Manager's database, the WireGuard files and the firewall rules of the host and every VPS into root-only folders in `/var/lib/proxhaven-helper/backups`. The switch does not continue until the copies are verified.
3. **Stop WG Manager.** The service is stopped and disabled. Its program and data stay where they are.
4. **Take over**, one VPS at a time and the host last. For each machine:
   1. build the new `PXH-*` chains, still unused, and check their content;
   2. schedule an **automatic rollback in 2 minutes, on the machine itself** (a transient `proxhaven-rollback` unit started with `systemd-run`), so it fires even if your connection drops;
   3. swap the old chains for the new ones in a single operation per table, with no moment where neither applies;
   4. compare with the reachability test taken before the switch. A service that already did not respond does not count as a failure;
   5. ask for your confirmation and cancel the rollback.
5. **Finish.** Removing the leftovers marked in step 1 is a separate action, with the exact list and another confirmation.

WireGuard tunnels are never restarted during the switch. If the server reboots in the middle, the old rules apply, because the new ones are saved only after you confirm.

### Undo

The old `WGM-*` chains are kept, unused, for **30 days**. **Back to WG Manager** re-links them and starts the service again. Changes made in ProxHaven after the switch stop applying, and the screen lists them before you confirm. New Cloudflare tunnels and hostnames are not undone. After 30 days the panel offers to clean up; it never deletes on its own.

If someone starts WG Manager again from the shell after the switch, the dashboard shows `network.legacy_running`.

## Firewall rules in detail

ProxHaven keeps its rules in its own chains, on the host and on each VPS:

| Chain | Table | Hooked from | Purpose |
|---|---|---|---|
| `PXH-PRE` | `nat` | `PREROUTING` | Destination rewrite (DNAT) of forwarded ports. |
| `PXH-POST` | `nat` | `POSTROUTING` | Source rewrite, so replies return through the tunnel. |
| `PXH-FWD` | `filter` | `FORWARD` | Accepts the forwarded traffic. |

- Every rule carries a comment `pxh:<id>` that ties it to its record, so the real state can be compared rule by rule.
- Every change rebuilds the chains **atomically** with `iptables-restore` and saves them for the next boot (`/etc/iptables`, `iptables-persistent`).
- Both `iptables-legacy` and `nf_tables` are supported; the mode is detected per machine.
- Rules of other programs are never modified.

```text
# On a VPS: public port 8080/tcp, sent through the tunnel to the host (10.10.0.2)
-A PXH-PRE -i eth0 -p tcp -m tcp --dport 8080 -m comment --comment "pxh:12" -j DNAT --to-destination 10.10.0.2:8080
-A PXH-POST -d 10.10.0.2/32 -o wg0 -p tcp -m tcp --dport 8080 -m comment --comment "pxh:12" -j MASQUERADE
-A PXH-FWD -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT
-A PXH-FWD -d 10.10.0.2/32 -i eth0 -o wg0 -p tcp -m tcp --dport 8080 -m comment --comment "pxh:12" -j ACCEPT
```

<sub>Illustrative: interface names and addresses depend on your setup.</sub>

## When something fails

| Situation | What happens |
|---|---|
| The VPS does not respond when you save | Nothing is saved. A rule never exists only in the records. |
| The VPS applied the rule and the host failed | The VPS is rolled back. If that is not possible, the rule shows **Partial** with **Try again**. |
| Your connection drops during the switch | The machine rolls itself back after 2 minutes. |
| The server reboots during the switch | The old rules apply. |
| Someone changes rules from the shell | The state shows the difference. The panel does not rewrite anything unless asked. |
| Two administrators at the same time | Changes are queued. The second is refused with `network.stale` if it was based on old data; what you typed is kept. |

---

<p align="center"><a href="configuration.md">← Configuration</a> · <a href="README.md">Documentation index</a> · <a href="architecture.md">Architecture →</a></p>
