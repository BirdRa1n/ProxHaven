import type { GuestKind } from '../api/types';

export const isGuestKind = (kind: string): kind is GuestKind => kind === 'lxc' || kind === 'qemu';

/** Como o Proxmox abrevia: CT para container, VM para máquina virtual. */
export const kindLabel = (kind: GuestKind) => (kind === 'lxc' ? 'CT' : 'VM');
