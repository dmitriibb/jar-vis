import http from 'node:http';
import { randomBytes } from 'node:crypto';
import { HttpError } from './opencode.mjs';

// Only these speech operations are exposed. The worker is private to Compose.
export function speechBridge(config, authorized) {
  const tickets = new Map(), sockets = new Set();
  const target = config.speechURL ? new URL(config.speechURL) : null;
  if (target && target.protocol !== 'http:') throw new Error('Speech worker must use private HTTP.');
  const key = config.token;
  async function request(route, method, value) {
    if (!target) throw new HttpError(503, 'Speech worker is not configured.');
    let response;
    try {
      response = await fetch(new URL(route, target), { method, redirect: 'error',
        headers: { 'X-Speech-Key': key, 'Content-Type': 'application/json' },
        body: value === undefined ? undefined : JSON.stringify(value), signal: AbortSignal.timeout(15000) });
    } catch { throw new HttpError(503, 'Speech worker is offline.'); }
    const result = await response.json().catch(() => ({}));
    if (!response.ok) throw new HttpError([400,404,409,422].includes(response.status) ? response.status : 502,
      typeof result.detail === 'string' ? result.detail : 'Speech request failed.');
    return result;
  }
  return {
    request,
    ticket(kind) {
      if (!target) throw new HttpError(503, 'Speech worker is not configured.');
      if (!['stt','tts','wake'].includes(kind)) throw new HttpError(400, 'Unknown speech engine.');
      for (const [id, value] of tickets) if (value.expiry < Date.now()) tickets.delete(id);
      if (tickets.size >= 64) throw new HttpError(429, 'Too many pending speech connections.');
      const ticket = randomBytes(32).toString('hex');
      tickets.set(ticket, { kind, expiry: Date.now() + 15000 });
      return { ticket };
    },
    upgrade(req, socket, head) {
      const reject = status => { socket.end(`HTTP/1.1 ${status} Rejected\r\nConnection: close\r\n\r\n`); };
      socket.on('error', () => socket.destroy());
      const url = new URL(req.url, 'http://jarvis.invalid');
      const match = url.pathname.match(/^\/api\/speech\/stream\/(stt|tts|wake)$/);
      const token = url.searchParams.get('ticket'), value = tickets.get(token);
      tickets.delete(token);
      // Browser WebSockets cannot set Authorization. Short-lived single-use tickets
      // are obtained over the normal authenticated API; the long-lived secret never enters a URL.
      if (!match || !target || (!authorized(req) && (!value || value.kind !== match[1] || value.expiry < Date.now()))) return reject(401);
      if (req.headers.origin && !config.origins.includes(req.headers.origin)) return reject(403);
      if (req.headers.upgrade?.toLowerCase() !== 'websocket' || sockets.size >= 8) return reject(429);
      sockets.add(socket);
      const headers = { ...req.headers, host: target.host, 'x-speech-key': key };
      for (const name of ['authorization','cookie','origin','referer']) delete headers[name];
      const proxy = http.request(new URL(`/stream/${match[1]}`, target), { headers });
      let upstream;
      const timer = setTimeout(() => { socket.destroy(); upstream?.destroy(); proxy.destroy(); }, 120000).unref();
      proxy.on('upgrade', (res, remote, initial) => {
        upstream = remote;
        socket.write(`HTTP/1.1 101 Switching Protocols\r\n${Object.entries(res.headers).map(([k,v]) => `${k}: ${v}`).join('\r\n')}\r\n\r\n`);
        if (initial.length) socket.write(initial);
        if (head.length) remote.write(head);
        remote.on('error', () => socket.destroy());
        remote.on('close', () => socket.destroy());
        socket.pipe(remote).pipe(socket);
      });
      proxy.on('response', res => { res.resume(); reject(502); });
      proxy.on('error', () => socket.destroy());
      socket.on('close', () => { clearTimeout(timer); sockets.delete(socket); upstream?.destroy(); proxy.destroy(); });
      proxy.end();
    },
    close() { for (const socket of sockets) socket.destroy(); tickets.clear(); },
  };
}
