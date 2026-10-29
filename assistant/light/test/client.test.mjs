import test from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { chromium } from 'playwright-core';
import { webServer } from '../../web/dev.mjs';

async function fixture(t, native = true, legacy = false) {
  const server = webServer({ serverURL: 'http://127.0.0.1:1' });
  server.listen(0, '127.0.0.1'); await once(server, 'listening');
  const browser = await chromium.launch({ channel: 'msedge', headless: true });
  const page = await browser.newPage({ viewport: { width: 444, height: 760 } });
  t.after(async () => { await browser.close(); server.close(); server.closeAllConnections(); });
  const errors = []; page.on('pageerror', e => errors.push(e.message));
  if (native) await page.addInitScript(() => {
    window.commands = []; window.hostEvents = {};
    window.__TAURI__ = { core: { invoke: async (command, args, options) => { window.commands.push({ command, args, options }); return true; } },
      event: { listen: async (name, fn) => { window.hostEvents[name] = fn; return () => {}; } } };
  });
  if (legacy) await page.addInitScript(() => {
    localStorage.setItem('jarvis.backend.url', 'https://fixture.invalid');
    sessionStorage.setItem('jarvis.backend.auth', JSON.stringify({ url: 'https://fixture.invalid', secret: 'fixture-only-secret' }));
  });
  const requests = [], messages = [{ id: 'answer', role: 'assistant', text: 'Hello from the fixture.', tools: [] }];
  let authenticated = !native, files = [];
  const route = async route => {
    const request = route.request(), path = new URL(request.url()).pathname.replace(/^.*?\/api/, '');
    requests.push({ path, method: request.method(), headers: request.headers(), body: request.postData() });
    const json = value => route.fulfill({ contentType: 'application/json', body: JSON.stringify(value) });
    if (path === '/auth' && request.method() === 'POST') { assert.equal(request.postDataJSON().token, 'fixture-only-secret'); authenticated = true; return json({ authenticated }); }
    if (!authenticated) return route.fulfill({ status: 401, contentType: 'application/json', body: '{"error":"Connect with your Jarvis Server password."}' });
    if (path === '/auth') return json({ authenticated });
    if (path === '/status') return json({ opencode: true, knowledge: true, model: 'fixture/model' });
    if (path === '/sessions') return json([{ id: 'fixture-session', title: 'Fixture conversation' }]);
    if (path === '/speech') return json({ stt: { enabled: false, loaded: false, model: '', models: [] }, tts: { enabled: false, loaded: false, model: '', models: [] } });
    if (path.endsWith('/events')) return route.fulfill({ contentType: 'text/event-stream', body: `event: snapshot\ndata: ${JSON.stringify({ session: { model: 'fixture/model' }, active: false, messages, permissions: [] })}\n\n` });
    if (path.endsWith('/prompt')) { messages.push({ role: 'user', text: request.postDataJSON().text }, { role: 'assistant', id: 'new-answer', text: 'Fixture reply.', tools: [] }); return json({ accepted: true }); }
    if (path.endsWith('/attachments') && request.method() === 'POST') { files = [{ id: 'fixture-file', filename: 'test.txt', byte_size: 4, content_type: 'text/plain', index_state: 'succeeded' }]; return json({ id: 'fixture-file' }); }
    if (path.endsWith('/attachments')) return json(files);
    if (path.endsWith('/attachments/fixture-file')) return route.fulfill({ contentType: 'text/plain', body: 'test' });
    if (path === '/settings') return json({ models: [{ id: 'fixture/model', name: 'Fixture', provider: 'test' }], agents: [{ id: 'jarvis', name: 'Jarvis' }], model: 'fixture/model', agent: 'jarvis' });
    if (path === '/mcp' || path === '/mcp/refresh') return json({ servers: [] });
    if (path === '/knowledge/documents') return json([]);
    throw new Error(`Unexpected fixture route ${path}`);
  };
  await page.route('https://fixture.invalid/**', route);
  await page.route('**/api/**', route);
  await page.goto(`http://127.0.0.1:${server.address().port}/${native || legacy ? '' : '?widget=1&managed=1'}`);
  return { page, requests, errors };
}

test('desktop setup, shared chat/files/settings and hide/resume retain exactly one session', async t => {
  const { page, requests, errors } = await fixture(t);
  await page.locator('#login-url').fill('https://fixture.invalid/jarvis/');
  await page.locator('#password').fill('fixture-only-secret');
  await page.locator('#login-form button').click();
  await page.getByText('Hello from the fixture.', { exact: true }).waitFor();
  assert.equal(await page.evaluate(() => localStorage.getItem('jarvis.backend.url')), 'https://fixture.invalid/jarvis/api/');
  assert.equal(await page.evaluate(() => [...Object.values(localStorage)].some(value => value.includes('fixture-only-secret'))), false);
  await page.locator('#chat-file-input').setInputFiles({ name: 'test.txt', mimeType: 'text/plain', buffer: Buffer.from('test') });
  await page.locator('#prompt').fill('A fixture question.'); await page.locator('#send').click();
  await page.getByText('Fixture reply.', { exact: true }).waitFor();
  const prompt = requests.find(value => value.path.endsWith('/prompt'));
  assert.deepEqual(JSON.parse(prompt.body), { text: 'A fixture question.', attachments: ['fixture-file'] });
  assert.equal(prompt.headers.authorization, 'Bearer fixture-only-secret');
  await page.locator('#chat-files').evaluate(node => node.open = true);
  await page.getByRole('button', { name: 'test.txt', exact: true }).click();
  await page.waitForFunction(() => window.commands.some(value => value.command === 'save_download'));
  assert.deepEqual(await page.evaluate(() => Array.from(window.commands.find(value => value.command === 'save_download').args)), [116, 101, 115, 116]);
  await page.locator('#settings').click(); await page.locator('#mcp-settings-tab').click(); await page.locator('#mcp-refresh').click();
  await page.getByText('MCP refreshed.', { exact: false }).waitFor();
  await page.locator('#settings-close').click();
  await page.locator('#prompt').fill('Preserve this unsent draft.');
  await page.evaluate(() => window.hostEvents['light-visibility']({ payload: false }));
  await page.waitForTimeout(100);
  const count = requests.length;
  await page.waitForTimeout(1800); assert.equal(requests.length, count, 'hidden app must not reconnect');
  await page.evaluate(() => window.hostEvents['light-visibility']({ payload: true }));
  await page.waitForTimeout(250);
  assert.equal(await page.locator('#prompt').inputValue(), 'Preserve this unsent draft.');
  assert.equal(requests.filter(value => value.path.endsWith('/prompt')).length, 1, 'resume must not resubmit');
  await page.locator('#close').click(); assert.equal(await page.locator('#panel').isVisible(), false);
  await page.locator('#pet').click(); assert.equal(await page.locator('#panel').isVisible(), true);
  assert.deepEqual(errors, []);
});

test('Home-managed embedding retains relative API routing and no native controls', async t => {
  const { page, requests, errors } = await fixture(t, false);
  await page.locator('#pet').click(); await page.getByText('Hello from the fixture.', { exact: true }).waitFor();
  await page.locator('#settings').click();
  assert.equal(await page.locator('#connection-form').isVisible(), false);
  assert.equal(await page.locator('#desktop-bar').isVisible(), false);
  assert.ok(requests.some(value => value.path === '/sessions'));
  assert.deepEqual(errors, []);
});

test('existing browser origin-only connections keep their credential when saved unchanged', async t => {
  const { page, requests, errors } = await fixture(t, false, true);
  await page.locator('#pet').click(); await page.getByText('Hello from the fixture.', { exact: true }).waitFor();
  await page.locator('#settings').click();
  await page.locator('#connection-form button[type=submit]').click();
  await page.getByText('Connected. Connection saved for this browser.', { exact: true }).waitFor();
  assert.equal(JSON.parse(requests.find(value => value.path === '/auth' && value.method === 'POST').body).token, 'fixture-only-secret');
  assert.deepEqual(errors, []);
});
