const native = globalThis.window?.__TAURI__;
export const desktop = Boolean(native?.core?.invoke);
const invoke = (command, args, options) => native.core.invoke(command, args, options);
export const platform = {
  async initialize({ visibility, open }) {
    if (!desktop) return;
    await native.event.listen('light-visibility', event => visibility(event.payload));
    await native.event.listen('light-open-panel', () => open());
    return invoke('get_top');
  },
  setPanel(open) { return desktop ? invoke('set_panel', { open }) : Promise.resolve(); },
  hide() { return invoke('hide_window'); },
  drag() { return invoke('drag_window'); },
  toggleTop() { return invoke('toggle_top'); },
};
// Only bytes cross IPC. Network credentials never enter a file dialog or URL.
export async function saveDownload(response, filename) {
  const MAX = 20 * 1024 * 1024;
  if (Number(response.headers.get('content-length')) > MAX) { await response.body?.cancel(); throw new Error('Download exceeds the 20 MiB client limit.'); }
  const reader = response.body.getReader(), chunks = []; let length = 0;
  try {
    while (true) {
      const { done, value } = await reader.read(); if (done) break;
      length += value.byteLength;
      if (length > MAX) throw new Error('Download exceeds the 20 MiB client limit.');
      chunks.push(value);
    }
  } finally { await reader.cancel().catch(() => {}); }
  const blob = new Blob(chunks);
  if (desktop) return invoke('save_download', new Uint8Array(await blob.arrayBuffer()), { headers: { 'x-jarvis-filename': encodeURIComponent(filename || 'download') } });
  const url = URL.createObjectURL(blob), link = document.createElement('a');
  link.href = url; link.download = filename || 'download'; link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  return true;
}
