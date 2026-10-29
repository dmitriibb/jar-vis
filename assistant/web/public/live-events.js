// One abortable stream, including its reconnect timer. Never retry prompts.
export function eventStream({ url, headers, credentials, authenticated, unauthorized, fetcher = fetch, retryDelay = attempt => Math.min(30000, 1000 * 2 ** attempt) + Math.random() * 500 }) {
  const controller = new AbortController(), listeners = new Map();
  const stream = { addEventListener(name, callback) { listeners.set(name, callback); }, close() { controller.abort(); }, onerror: null };
  stream.done = (async () => {
    let attempt = 0;
    while (!controller.signal.aborted && authenticated()) {
      try {
        const response = await fetcher(url, { redirect: 'error', headers, credentials, signal: controller.signal });
        if (response.status === 401) { unauthorized(); return; }
        if (!response.ok || !response.body) throw new Error('Live connection unavailable');
        let pending = ''; const decoder = new TextDecoder();
        const reader = response.body.getReader();
        try {
          while (!controller.signal.aborted) {
            const { done, value } = await reader.read(); if (done) break;
            pending += decoder.decode(value, { stream: true });
            if (pending.length > 1024 * 1024) throw new Error('Live event too large');
            let match;
            while ((match = /\r?\n\r?\n/.exec(pending))) {
              const frame = pending.slice(0, match.index); pending = pending.slice(match.index + match[0].length);
              const lines = frame.split(/\r?\n/);
              const kind = lines.find(line => line.startsWith('event:'))?.slice(6).trim();
              const data = lines.filter(line => line.startsWith('data:')).map(line => line.slice(5).trimStart()).join('\n');
              if (!controller.signal.aborted && kind && data) { attempt = 0; listeners.get(kind)?.({ data }); }
            }
          }
        } finally { await reader.cancel().catch(() => {}); }
      } catch { /* report once per failed connection below */ }
      if (controller.signal.aborted || !authenticated()) break;
      stream.onerror?.();
      await new Promise(resolve => {
        const done = () => { clearTimeout(timer); controller.signal.removeEventListener('abort', done); resolve(); };
        const timer = setTimeout(done, retryDelay(attempt++));
        controller.signal.addEventListener('abort', done, { once: true });
        if (controller.signal.aborted) done();
      });
    }
  })();
  return stream;
}
