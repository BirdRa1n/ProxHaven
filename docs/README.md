<p align="center">
  <img src="assets/banner.svg" alt="ProxHaven" width="100%">
</p>

<h1 align="center">ProxHaven documentation</h1>

<p align="center">Everything you need to install, run, understand and extend ProxHaven.</p>

---

## Guides

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/icons/package.svg" width="36" alt=""><br>
      <a href="installation.md"><b>Installation</b></a><br>
      <sub>Requirements, install, choosing the address, first sign-in, TLS, reverse proxy, upgrade, removal and troubleshooting.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="assets/icons/key.svg" width="36" alt=""><br>
      <a href="configuration.md"><b>Configuration</b></a><br>
      <sub>Every option of <code>config.toml</code>, the helper environment, files, ports, limits and timeouts.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="assets/icons/network.svg" width="36" alt=""><br>
      <a href="networking.md"><b>Networking</b></a><br>
      <sub>VPS, WireGuard, port forwards, address following, Cloudflare, the switch from WG Manager and the firewall rules.</sub>
    </td>
    <td valign="top">
      <img src="assets/icons/chart.svg" width="36" alt=""><br>
      <a href="architecture.md"><b>Architecture</b></a><br>
      <sub>Components, workspace, sign-in, live updates, consoles, tasks, the helper protocol and the interface.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="assets/icons/shield.svg" width="36" alt=""><br>
      <a href="security-model.md"><b>Security model</b></a><br>
      <sub>Assets, trust boundaries, threats and protections, hardening and known limits.</sub>
    </td>
    <td valign="top">
      <img src="assets/icons/console.svg" width="36" alt=""><br>
      <a href="api.md"><b>HTTP API</b></a><br>
      <sub>Every endpoint, payload, event and error code.</sub>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="assets/icons/tasks.svg" width="36" alt=""><br>
      <a href="development.md"><b>Development</b></a><br>
      <sub>Prerequisites, running locally, tests, CI, building the package, releasing and conventions.</sub>
    </td>
    <td valign="top">
      <img src="assets/icons/rollback.svg" width="36" alt=""><br>
      <a href="../CHANGELOG.md"><b>Changelog</b></a><br>
      <sub>What changed in each version.</sub>
    </td>
  </tr>
</table>

## Design documents

Each delivery starts with a design that is approved before any code is written, followed by a step-by-step implementation plan. They are kept as a record of the decisions and their reasons.

| Delivery | Design | Plan |
|---|---|---|
| 1. Foundation | [Design](superpowers/specs/2026-12-17-proxhaven-delivery-1-design.md) | [Plan](superpowers/plans/2026-12-17-proxhaven-delivery-1.md) |
| 2. Network | [Design](superpowers/specs/2026-12-17-proxhaven-delivery-2-design.md) | [Plan](superpowers/plans/2026-12-17-proxhaven-delivery-2.md) |
| Server tools | [Design](superpowers/specs/2026-12-19-proxhaven-server-tools-design.md) | none |

The Brasa interface is described in [section 6 of the delivery 1 design](superpowers/specs/2026-12-17-proxhaven-delivery-1-design.md#6-interface).

## Reports

| Report | Summary |
|---|---|
| [Delivery 1 validation](validation-delivery-1.md) | Install, sign-in, power actions, consoles and memory on a real Proxmox VE 9.3 server. |
| [Delivery 2 validation](validation-delivery-2.md) | The switch from WG Manager on a real server with two VPS. |
| [WG Manager v1 audit](audit-wg-manager-v1.md) | The audit that started the rewrite: topology, security and functional findings. |

## Assets

Diagrams, icons and screenshots used across the documentation live in [`assets/`](assets). The SVG diagrams are animated and respect `prefers-reduced-motion`. Screenshots use fictional sample data.

---

<p align="center"><a href="../README.md">← Back to the project</a></p>
