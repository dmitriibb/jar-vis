import test from 'node:test';
import assert from 'node:assert/strict';
import { normalizeBackendURL, apiEndpoint, websocketEndpoint } from '../public/connection.js';

test('existing origin addresses, prefixed sites and explicit APIs resolve once', () => {
  for (const [input, expected] of [
    ['http://localhost:47832', 'http://localhost:47832/api/'],
    ['https://jarvis.example', 'https://jarvis.example/api/'],
    ['https://host/jarvis/', 'https://host/jarvis/api/'],
    ['https://host/jarvis/api', 'https://host/jarvis/api/'],
    ['https://host/jarvis/api/', 'https://host/jarvis/api/'],
  ]) {
    assert.equal(normalizeBackendURL(input), expected);
    assert.equal(apiEndpoint(input, '/sessions/test/events', 'https://tauri.localhost/'), expected + 'sessions/test/events');
  }
  assert.equal(apiEndpoint('', '/status', 'https://workspace/demo/'), 'https://workspace/demo/api/status');
  const ws = new URL(websocketEndpoint(apiEndpoint('https://host/jarvis/', '/speech/stream/stt'), 'one-time'));
  assert.equal(ws.href, 'wss://host/jarvis/api/speech/stream/stt?ticket=one-time');
});
test('native connections require HTTPS; reject credential-bearing and ambiguous addresses', () => {
  for (const input of ['', 'http://host', 'https://user:secret@host/', 'https://host/?token=secret', 'https://host/#token', 'file:///etc/', 'not a url']) {
    assert.throws(() => normalizeBackendURL(input, { desktop: true }));
  }
  assert.equal(normalizeBackendURL('', {}), '');
  assert.throws(() => apiEndpoint('https://host', '//other-host/path'));
});
