import type { GuestKind } from '../api/types';

export const isGuestKind = (kind: string): kind is GuestKind => kind === 'lxc' || kind === 'qemu';
