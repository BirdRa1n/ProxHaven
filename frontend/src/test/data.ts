import type { ForwardView, NetworkView, RouteView, TakeoverView, TunnelView, VpsView } from '../api/network-types';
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

const key = (letter: string) => `${letter.repeat(43)}=`;
export const HOST_KEY = key('A');
export const DEVICE_KEY = key('B');

export function vps(over: Partial<VpsView> = {}): VpsView {
  return {
    id: 1, name: 'vps-demo', host: 'vps.example.com', port: 22, user: 'root', state: 'ready', seen_host_key: null,
    address: '203.0.113.5', gateway: '10.8.0.2', public: 'ens3', checked_at: Date.now() / 1000,
    peers: [
      { key: HOST_KEY, name: null, address: '10.8.0.2', role: { kind: 'host' }, last_seen: Date.now() / 1000 - 20, rx: GB, tx: GB },
      { key: DEVICE_KEY, name: 'celular', address: '10.8.0.3', role: { kind: 'device' }, last_seen: null, rx: 0, tx: 0 },
    ],
    ...over,
  };
}

export function forward(over: Partial<ForwardView> = {}): ForwardView {
  return {
    id: 15, vps: 1, port: 8080, protocol: 'tcp', target: { kind: 'guest', vmid: 201 }, target_port: 80, path: 'host',
    path_fixed: false, description: null, enabled: true, address: '10.0.0.21', on_vps: 'active', on_host: 'active', reach: 'open',
    ...over,
  };
}

export function route(over: Partial<RouteView> = {}): RouteView {
  return {
    host: 'app.example.com', service: 'http://localhost:80', editable: { scheme: 'http', host: 'localhost', port: 80 },
    outside: false, dns: { state: 'ok' }, shadowed: false, ...over,
  };
}

export function tunnel(over: Partial<TunnelView> = {}): TunnelView {
  return {
    id: 3, account: 1, tunnel: '00000000-0000-4000-8000-000000000003', name: 'tunel-web',
    place: { kind: 'guest', vmid: 201 }, state: 'healthy', routes: [route()], ...over,
  };
}

export function takeover(over: Partial<TakeoverView> = {}): TakeoverView {
  return { stage: { stage: 'not_needed' }, findings: [], places: [], changes_since: [], ...over };
}

export function network(over: Partial<NetworkView> = {}): NetworkView {
  return {
    revision: 7, editable: true, vps: [vps()], forwards: [forward()], accounts: [{ id: 1, name: 'conta-demo', missing: [] }],
    tunnels: [tunnel()], issues: [], takeover: takeover(), ...over,
  };
}
