// Opt-in LAN integration check. Credentials stay in memory; no prompts are sent.
// The browser uses synthetic microphone input and an isolated temporary profile.
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright-core';
const { LIGHT_TEST_HOST: host, LIGHT_TEST_IP: ip, LIGHT_TEST_SSH: ssh } = process.env;
if (!host || !ip || !ssh) {
  throw new Error('Set LIGHT_TEST_HOST, LIGHT_TEST_IP and LIGHT_TEST_SSH for your LAN deployment.');
}
const base = `https://${host}/jarvis-light/api/`;
let token;
try {
  token = execFileSync('ssh', ['-o', 'BatchMode=yes', ssh, "cd ~/jarvis && docker compose -f deploy/compose.yaml --env-file deploy/.env exec -T server node -e 'process.stdout.write(process.env.JARVIS_SERVER_TOKEN)'"], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
} catch { throw new Error('Could not obtain LAN test authentication over SSH; details suppressed.'); }
const browser = await chromium.launch({ channel: 'msedge', headless: true, args: [`--host-resolver-rules=MAP ${host} ${ip}`, '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] });
try {
  const page = await browser.newPage({ viewport: { width: 444, height: 760 } });
  await page.context().grantPermissions(['local-network-access', 'microphone'], { origin: 'https://tauri.localhost' });
  const failures = [], sockets = [], network = [];
  page.on('console', message => { if (message.type() === 'error') network.push({ console: message.text().replaceAll(token, '[redacted]').replace(/ticket=[^&\s]+/g, 'ticket=[redacted]').slice(0, 800) }); });
  page.on('requestfailed', request => network.push({ path: new URL(request.url()).pathname, failed: request.failure()?.errorText }));
  page.on('response', response => { if (response.url().startsWith(base)) network.push({ path: new URL(response.url()).pathname, status: response.status() }); });
  page.on('pageerror', () => failures.push('Uncaught UI error'));
  page.on('websocket', socket => {
    const entry = { kind: socket.url().includes('/stt?') ? 'stt' : 'tts', receivedPCM: 0, sentPCM: 0, ready: false, done: false };
    sockets.push(entry);
    socket.on('framereceived', event => {
      if (Buffer.isBuffer(event.payload)) entry.receivedPCM += event.payload.length;
      else { try { const value = JSON.parse(event.payload); if (value.type === 'ready') entry.ready = true; if (value.type === 'done') entry.done = true; } catch {} }
    });
    socket.on('framesent', event => { if (Buffer.isBuffer(event.payload)) entry.sentPCM += event.payload.length; });
  });
  const types = { html: 'text/html', js: 'text/javascript', css: 'text/css', svg: 'image/svg+xml' };
  await page.context().route('https://tauri.localhost/**', async route => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'index.html';
    if (!/^[a-z-]+\.(html|js|css|svg)$/.test(name)) return route.fulfill({ status: 404 });
    const bytes = await readFile(new URL('../../web/public/' + name, import.meta.url));
    await route.fulfill({ contentType: types[name.split('.').at(-1)], body: bytes });
  });
  // An accidental synthetic STT transcript must never become a real AI turn.
  await page.route('**/sessions/*/prompt', route => route.fulfill({ status: 409, contentType: 'application/json', body: '{"error":"Live smoke check does not submit prompts."}' }));
  // AudioWorklet module fetches bypass Playwright's virtual-origin routing.
  // Assemble the unchanged processor/helper code into a test-only blob module.
  const worklet = (await readFile(new URL('../../web/public/speech-audio.js', import.meta.url), 'utf8')) + '\n' +
    (await readFile(new URL('../../web/public/capture-worklet.js', import.meta.url), 'utf8')).replace(/^import[^\n]+\n/, '');
  await page.addInitScript(({ base, token, worklet }) => {
    localStorage.setItem('jarvis.backend.url', base);
    sessionStorage.setItem('jarvis.backend.auth', JSON.stringify({ url: base, secret: token }));
    window.__TAURI__ = { core: { invoke: async () => true }, event: { listen: async () => () => {} } };
    window.audioCheck = { requested: 0, resolved: 0, failed: 0, events: [] };
    const capture = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async options => { window.audioCheck.requested++; try { const result = await capture(options); window.audioCheck.resolved++; return result; } catch (error) { window.audioCheck.failed++; throw error; } };
    for (const name of ['pointerdown', 'pointerup', 'pointercancel', 'lostpointercapture']) document.addEventListener(name, event => { if (event.target.id === 'pet') window.audioCheck.events.push(name); });
    window.addEventListener('blur', () => window.audioCheck.events.push('blur'));
    const Context = window.AudioContext;
    const workletURL = URL.createObjectURL(new Blob([worklet], { type: 'text/javascript' }));
    window.AudioContext = class extends Context {
      constructor(...args) { super(...args); const add = this.audioWorklet.addModule.bind(this.audioWorklet); this.audioWorklet.addModule = () => add(workletURL); }
    };
  }, { base, token, worklet });
  await page.goto('https://tauri.localhost/');
  try { await page.locator('#connected-view').waitFor({ state: 'visible', timeout: 20000 }); }
  catch { console.log(JSON.stringify({ network, uiError: await page.locator('#error').textContent() })); throw new Error('Live connection check failed.'); }
  await page.locator('#settings').click(); await page.locator('#speech-settings-tab').click();
  await page.waitForFunction(() => document.querySelector('#tts-status').textContent.includes('Loaded'));
  await page.locator('#speech-test').click();
  const until = async (condition, timeout = 15000) => { const start = Date.now(); while (!condition()) { if (Date.now() - start > timeout) { console.log(JSON.stringify({ network, sockets, audio: await page.evaluate(() => window.audioCheck), uiError: await page.locator('#error').textContent() })); throw new Error('Live speech check timed out.'); } await new Promise(resolve => setTimeout(resolve, 100)); } };
  await until(() => sockets.some(value => value.kind === 'tts' && value.receivedPCM > 0 && value.done));
  await page.locator('#settings-close').click();
  const pet = await page.locator('#pet').boundingBox();
  await page.mouse.move(pet.x + pet.width / 2, pet.y + pet.height / 2); await page.mouse.down();
  await until(() => sockets.some(value => value.kind === 'stt' && value.ready && value.sentPCM > 0));
  await page.mouse.up(); await until(() => sockets.some(value => value.kind === 'stt' && value.done));
  console.log(JSON.stringify({ connected: true, secureContext: await page.evaluate(() => isSecureContext), serverTLSVerified: true, sessionEventStream: network.some(value => value.path?.endsWith('/events') && value.status === 200), speech: sockets, workletLoading: 'test blob assembled from canonical sources', uncaughtErrors: failures.length, physicalMicrophoneTested: false }, null, 2));
  if (failures.length) process.exitCode = 1;
} finally { await browser.close(); }
