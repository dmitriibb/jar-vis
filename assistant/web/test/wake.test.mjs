import test from 'node:test';
import assert from 'node:assert/strict';
import { WakeListener } from '../public/wake.js';

function fixture(t, stored = null) {
  const previous = new Map();
  const replace = (key, value) => { previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key)); Object.defineProperty(globalThis, key, { configurable: true, writable: true, value }); };
  const nodes = new Map();
  const node = id => {
    if (!nodes.has(id)) {
      const classes = new Set();
      nodes.set(id, { textContent: '', hidden: true, checked: false, classList: { add: c => classes.add(c), remove: c => classes.delete(c),
        toggle: (c, on) => on ? classes.add(c) : classes.delete(c), contains: c => classes.has(c) } });
    }
    return nodes.get(id);
  };
  replace('document', { hidden: false, getElementById: node, addEventListener() {} });
  replace('window', { isSecureContext: true });
  replace('WebSocket', { OPEN: 1 });
  const track = { stops: 0, stop() { this.stops++; } };
  const microphone = { asked: 0 };
  replace('navigator', { mediaDevices: { getUserMedia: async () => { microphone.asked++; return { getTracks: () => [track] }; } } });
  const node2 = () => ({ connect: n => n || node2(), disconnect() {}, start() {}, stop() {}, frequency: {}, gain: { setValueAtTime() {}, exponentialRampToValueAtTime() {} } });
  replace('AudioContext', class { constructor() { this.state = 'suspended'; this.currentTime = 0; this.destination = {}; this.audioWorklet = { addModule: async () => {} }; }
    resume() { this.state = 'running'; return Promise.resolve(); } close() { return Promise.resolve(); }
    createMediaStreamSource() { return node2(); } createOscillator() { return node2(); } createGain() { return node2(); } });
  replace('AudioWorkletNode', class { constructor() { this.port = { close() {} }; } connect(n) { return n; } disconnect() {} });
  t.after(() => { wake.stop(); for (const [key, d] of previous) { if (d) Object.defineProperty(globalThis, key, d); else delete globalThis[key]; } });
  const sockets = [], submitted = [], saved = [];
  const speech = { sources: new Set(), held: false, outputSocket: null, inputSocket: null, stopSpeaking() {}, run: task => task(),
    socket: async kind => { assert.equal(kind, 'wake'); const ws = { readyState: 1, bufferedAmount: 0, sent: [], send(v) { this.sent.push(v); }, close() { this.closed = true; this.onclose?.(); } }; sockets.push(ws); return ws; } };
  const wake = new WakeListener({ speech, authenticated: () => true, submit: async text => submitted.push(text),
    storage: { get: () => stored, set: value => saved.push(value) } });
  const settle = () => new Promise(resolve => setTimeout(resolve, 0));
  const say = (ws, value) => ws.onmessage({ data: JSON.stringify(value) });
  return { wake, speech, sockets, submitted, saved, node, microphone, track, settle, say };
}

test('off by default: the microphone is not opened until this device is switched on', async t => {
  const { wake, node, microphone, saved, sockets, settle } = fixture(t);
  wake.update(); await settle();
  assert.equal(microphone.asked, 0); assert.equal(sockets.length, 0);
  assert.match(node('wake-status').textContent, /Off on this device/);
  node('wake-enabled').checked = true; node('wake-enabled').onchange(); await settle(); await settle();
  assert.deepEqual(saved, ['true']); assert.equal(microphone.asked, 1); assert.equal(sockets.length, 1);
});

test('waits for the wake word, pauses while Jarvis talks, submits one command and renews', async t => {
  const { wake, speech, sockets, submitted, node, settle, say, track } = fixture(t, 'true');
  wake.update(); await settle(); await settle();
  const ws = sockets[0];
  say(ws, { type: 'ready' });
  assert.ok(node('pet').classList.contains('wake-ready'));
  wake.forward('frame-1');
  speech.sources.add({}); wake.forward('frame-2');
  speech.sources.clear(); wake.forward('frame-3');
  assert.deepEqual(ws.sent, ['frame-1', 'pause', 'frame-2', 'resume', 'frame-3']);
  say(ws, { type: 'wake' });
  assert.ok(node('pet').classList.contains('listening'));
  say(ws, { type: 'partial', text: 'play' });
  assert.equal(node('voice-status').textContent, 'play');
  say(ws, { type: 'final', text: 'play music' });
  say(ws, { type: 'done', text: 'play music' });
  await settle();
  assert.deepEqual(submitted, ['play music']); assert.ok(!node('pet').classList.contains('listening'));
  say(ws, { type: 'renew' }); ws.close(); await settle();
  assert.equal(sockets.length, 2);
  node('wake-enabled').checked = false; node('wake-enabled').onchange();
  assert.ok(sockets[1].closed); assert.equal(track.stops, 1);
  assert.ok(!node('pet').classList.contains('wake-ready'));
});
