import type { GuestPage, GuestRow, Overview, Sample } from '../api/types';

const GB = 2 ** 30;

export function guestRow(over: Partial<GuestRow> = {}): GuestRow {
  return {
    node: 'pve', kind: 'lxc', vmid: 201, name: 'web-demo', running: true, cpu: 0.154, cores: 2, mem: GB, mem_max: 4 * GB,
    disk: 8 * GB, disk_max: 16 * GB, uptime: 2 * 86400, template: false, ip: '10.0.0.21', onboot: true, ...over,
  };
}

export function overview(over: Partial<Overview> = {}): Overview {
  return {
    nodes: [{ name: 'pve', online: true, cpu: 0.04, threads: 28, mem: 14 * GB, mem_max: 31 * GB, uptime: 19 * 86400, version: '9.3.1' }],
    guests: [guestRow(), guestRow({ vmid: 202, name: 'db-demo', running: false, ip: null, onboot: false })],
    storages: [{ node: 'pve', name: 'local', used: 50 * GB, total: 100 * GB, active: true }],
    alerts: [],
    external: {
      rules: [
        { port: 8080, protocols: ['tcp'], server: 'vps-demo', target: '10.0.0.21', target_port: 80, description: null, enabled: true, vmid: 201 },
        { port: 9090, protocols: ['tcp'], server: 'vps-demo', target: '10.0.0.21', target_port: 90, description: null, enabled: false, vmid: 201 },
      ],
      routes: [{ url: 'https://app.example.com', service: 'http://localhost:80', tunnel: 'web-demo', vmid: 201 }],
    },
    at: new Date(2026, 0, 1, 10, 30).getTime(),
    ...over,
  };
}

export function guestPage(over: Partial<GuestPage> = {}): GuestPage {
  return {
    guest: guestRow(),
    detail: { ip: '10.0.0.21', os: 'debian', storage: 'local', onboot: true },
    storages: overview().storages,
    can: { power: true, console: true },
    ...over,
  };
}

export const SAMPLES: Sample[] = [0, 1, 2, 3].map((i) => ({
  time: new Date(2026, 0, 1, 10, i * 5).getTime() / 1000,
  cpu: i === 2 ? null : 0.1 * (i + 1),
  mem: GB,
  net_in: 1000,
  net_out: 500,
}));
