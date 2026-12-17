/** Mensagens do terminal do Proxmox. O tamanho é em bytes, não em letras. */
const encoder = new TextEncoder();

export const input = (text: string) => `0:${encoder.encode(text).length}:${text}`;
export const resize = (columns: number, rows: number) => `1:${columns}:${rows}:`;
export const PING = '2';

export interface ConsoleOptions {
  url: string;
  password: string | null;
  onOpen: () => void;
  onClose: () => void;
}

export interface ConsoleHandle {
  close: () => void;
  /** Só existe em VMs. */
  sendCtrlAltDel?: () => void;
}
