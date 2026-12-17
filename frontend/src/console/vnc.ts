import RFB from '@novnc/novnc';
import type { ConsoleHandle, ConsoleOptions } from './protocol';

/** Tela de uma VM. */
export function open(target: HTMLElement, { url, password, onOpen, onClose }: ConsoleOptions): ConsoleHandle {
  const rfb = new RFB(target, url, { credentials: { password: password ?? '' }, wsProtocols: ['binary'] });
  rfb.scaleViewport = true;
  rfb.background = '#000';
  rfb.addEventListener('connect', () => {
    rfb.focus();
    onOpen();
  });
  rfb.addEventListener('disconnect', onClose);
  return {
    close() {
      rfb.removeEventListener('disconnect', onClose);
      rfb.disconnect();
    },
    sendCtrlAltDel: () => rfb.sendCtrlAltDel(),
  };
}
