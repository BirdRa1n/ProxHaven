import type { Updates } from '../api/updates';
import type { DockerOverview, Entry, Folder, HostInterface, HostNet, Usage } from '../api/tools-types';

const GB = 2 ** 30;

export const entry = (over: Partial<Entry> = {}): Entry => ({
  name: 'app.conf', kind: 'file', folder: false, size: 120, modified: 1_760_000_000, mode: 0o644, owner: 'root', group: 'root', target: null, ...over,
});

export const folder = (over: Partial<Folder> = {}): Folder => ({
  type: 'folder', path: '/', truncated: false, read_only: false, free: 60 * GB, total: 100 * GB,
  entries: [entry({ name: 'item10.txt' }), entry({ name: 'item2.txt' }), entry({ name: 'etc', kind: 'folder', folder: true, mode: 0o755 })],
  ...over,
});

export const docker = (over: Partial<DockerOverview> = {}): DockerOverview => ({
  version: '29.0.1',
  containers: [
    { id: 'aaaaaaaaaaaa', name: 'web', image: 'nginx:latest', state: 'running', status: 'Up 2 hours', health: null, ports: '0.0.0.0:80->80/tcp', networks: 'bridge', project: 'site' },
    { id: 'bbbbbbbbbbbb', name: 'job', image: 'busybox', state: 'exited', status: 'Exited (0) 3 days ago', health: null, ports: '', networks: 'bridge', project: null },
  ],
  images: [
    { id: 'cccccccccccc', name: 'nginx:latest', size: '192MB', created: '2 weeks ago', used_by: 1 },
    { id: 'dddddddddddd', name: null, size: '80MB', created: '3 months ago', used_by: 0 },
  ],
  disk: [{ kind: 'Images', size: '272MB', reclaimable: '80MB (29%)' }],
  ...over,
});

export const usage = (): Usage => ({
  disks: [{ path: '/', kind: 'ext4', used: 8 * GB, free: 24 * GB }],
  interfaces: [{ name: 'eth0', up: true, mac: '02:00:00:00:00:01', addresses: ['10.0.0.21/24'], received: 3 * GB, sent: GB }],
});

export const hostInterface = (over: Partial<HostInterface> = {}): HostInterface => ({
  name: 'vmbr0', kind: 'bridge', ports: ['nic0'], enabled: true, v4: { mode: 'static', address: '192.0.2.10/24', gateway: '192.0.2.1' },
  v6: { mode: 'off' }, up: true, addresses: ['192.0.2.10/24'], main: true, ...over,
});

export const hostNet = (over: Partial<HostNet> = {}): HostNet => ({
  revision: 'abc', interfaces: [hostInterface()], undo_at: null, trying: null, pending_elsewhere: false, ...over,
});

export const updates = (over: Partial<Updates> = {}): Updates => ({
  current: '1.0.0',
  releases: [
    { version: '99.1.0', published: '2030-02-01T00:00:00Z', notes: '### Added\n\n- Light theme that follows the system.\n- **Updater** on the dashboard, with `SHA-256` checked.\n\n### Fixed\n\n- The Docker tab behind a tunnel.' },
    { version: '99.0.0', published: '2030-01-01T00:00:00Z', notes: '### Changed\n\n- Faster start.' },
  ],
  installing: null,
  failed: null,
  ...over,
});
