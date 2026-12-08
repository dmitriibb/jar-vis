import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { once } from 'node:events';
import { createHash } from 'node:crypto';
import { createServer } from '../src/server.mjs';
import { webServer } from '../../../assistant/web/dev.mjs';

for (const origin of ['http://localhost:47833', 'https://tauri.localhost']) {
test(`speech management and WebSocket tickets preserve authentication across both proxies (${origin})`, async t => {
  const token = 'speech-test-'.repeat(4);
  let header, path;
  const worker = http.createServer((req,res) => {
    assert.equal(req.headers['x-speech-key'], token); path = req.url;
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ stt: { enabled: true, loaded: null } }));
  });
  worker.on('upgrade', (req,socket) => {
    header = req.headers;
    const accept = createHash('sha1').update(req.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    socket.on('error', () => {}); socket.on('end', () => socket.end());
  });
  worker.listen(0,'127.0.0.1'); await once(worker,'listening');
  const gateway = createServer({ token, origins: [origin], speechURL: `http://127.0.0.1:${worker.address().port}` }, {});
  gateway.listen(0,'127.0.0.1'); await once(gateway,'listening');
  const web = webServer({ serverURL: `http://127.0.0.1:${gateway.address().port}` });
  web.listen(0,'127.0.0.1'); await once(web,'listening');
  t.after(() => { for (const server of [web,gateway,worker]) { server.close(); server.closeAllConnections(); } });
  const base = `http://127.0.0.1:${web.address().port}`;
  assert.equal((await fetch(base+'/api/speech')).status,401);
  const auth = { Authorization: `Bearer ${token}`, Origin: origin, 'Content-Type': 'application/json' };
  const preflight = await fetch(base+'/api/speech/ticket',{method:'OPTIONS',headers:{Origin:origin,'Access-Control-Request-Method':'POST','Access-Control-Request-Headers':'authorization,content-type'}});
  assert.equal(preflight.status,204); assert.equal(preflight.headers.get('access-control-allow-origin'),origin);
  assert.equal((await fetch(base+'/api/speech',{headers:auth})).status,200); assert.equal(path,'/settings');
  const ticketResponse = await fetch(base+'/api/speech/ticket',{method:'POST',headers:auth,body:'{"kind":"stt"}'});
  const { ticket } = await ticketResponse.json(); assert.equal(ticket.length,64);
  async function upgrade(ticket, requestOrigin = origin, kind = 'stt') {
    return new Promise(resolve => {
      const req = http.request(base + `/api/speech/stream/${kind}?ticket=`+ticket, { headers: {
        Connection:'Upgrade', Upgrade:'websocket', Origin:requestOrigin, 'Sec-WebSocket-Version':'13', 'Sec-WebSocket-Key':Buffer.alloc(16).toString('base64'),
      } });
      req.on('upgrade',(res,socket) => { socket.destroy(); resolve(res.statusCode); });
      req.on('response', res => { res.resume(); resolve(res.statusCode); }); req.end();
    });
  }
  assert.equal(await upgrade(ticket),101); assert.equal(header['x-speech-key'],token);
  assert.equal(header.authorization,undefined); assert.equal(header.cookie,undefined);
  assert.equal(await upgrade(ticket),401);
  const next = await (await fetch(base+'/api/speech/ticket',{method:'POST',headers:auth,body:'{"kind":"stt"}'})).json();
  assert.equal(await upgrade(next.ticket,'http://evil.example'),403);
  assert.equal((await fetch(base+'/api/speech/ticket',{method:'POST',headers:auth,body:'{"kind":"shell"}'})).status,400);
  // "Hey Jarvis" listening has its own ticket kind: a wake ticket opens only the wake stream.
  const wake = async () => (await (await fetch(base+'/api/speech/ticket',{method:'POST',headers:auth,body:'{"kind":"wake"}'})).json()).ticket;
  assert.equal(await upgrade(await wake(), origin, 'stt'),401);
  assert.equal(await upgrade(await wake(), origin, 'wake'),101); assert.equal(path,'/settings');
  assert.equal(header['x-speech-key'],token);
});
}
