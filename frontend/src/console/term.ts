import '@xterm/xterm/css/xterm.css';
import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';
import { type ConsoleHandle, type ConsoleOptions, input, PING, resize } from './protocol';

const PING_MS = 30_000;

/** Terminal de um container. */
export function open(target: HTMLElement, { url, onOpen, onClose }: ConsoleOptions): ConsoleHandle {
  const terminal = new Terminal({ cursorBlink: true, fontSize: 14, screenReaderMode: true, theme: { background: '#000000' } });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  terminal.open(target);
  fit.fit();

  const socket = new WebSocket(url, 'binary');
  socket.binaryType = 'arraybuffer';
  const send = (message: string) => {
    if (socket.readyState === WebSocket.OPEN) socket.send(message);
  };
  const observer = new ResizeObserver(() => fit.fit());
  observer.observe(target);
  const ping = setInterval(() => send(PING), PING_MS);

  terminal.onData((text) => send(input(text)));
  terminal.onResize(({ cols, rows }) => send(resize(cols, rows)));
  socket.onopen = () => {
    send(resize(terminal.cols, terminal.rows));
    terminal.focus();
    onOpen();
  };
  socket.onmessage = ({ data }: MessageEvent<string | ArrayBuffer>) =>
    terminal.write(typeof data === 'string' ? data : new Uint8Array(data));
  socket.onclose = () => {
    clearInterval(ping);
    onClose();
  };

  return {
    close() {
      clearInterval(ping);
      observer.disconnect();
      socket.onclose = null;
      socket.close();
      terminal.dispose();
    },
  };
}
