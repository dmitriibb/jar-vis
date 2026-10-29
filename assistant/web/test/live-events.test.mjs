import test from 'node:test';
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
import { eventStream } from '../public/live-events.js';
const encoder = new TextEncoder();

test('SSE handles CRLF split across chunks and stops without reconnecting after abort', async () => {
  let count = 0, finished, push;
  const complete = new Promise(resolve => { finished = resolve; });
  const stream = eventStream({ url: 'https://fixture/api/events', authenticated: () => true, unauthorized() {}, retryDelay: () => 0,
    fetcher: async (_, options) => {
      count++;
      return new Response(new ReadableStream({ start(controller) {
        push = () => { controller.enqueue(encoder.encode('event: snapshot\r\ndata: {"text":"hello"}\r')); controller.enqueue(encoder.encode('\n\r\n')); };
        options.signal.addEventListener('abort', () => controller.close(), { once: true });
      } }));
    },
  });
  stream.addEventListener('snapshot', event => { assert.equal(JSON.parse(event.data).text, 'hello'); stream.close(); finished(); });
  push(); await complete; await stream.done; assert.equal(count, 1);
});
test('closing during reconnect backoff prevents another request', async () => {
  let count = 0;
  const stream = eventStream({ url: 'https://fixture/api/events', authenticated: () => true, unauthorized() {}, retryDelay: () => 1000,
    fetcher: async () => { count++; throw new TypeError('offline'); },
  });
  await delay(10); stream.close(); await stream.done; assert.equal(count, 1);
});
test('401 signs out once and never retries the credential', async () => {
  let count = 0, signedOut = 0;
  const stream = eventStream({ url: 'https://fixture/api/events', authenticated: () => true, unauthorized: () => signedOut++,
    fetcher: async () => { count++; return new Response('', { status: 401 }); },
  });
  await stream.done; assert.equal(count, 1); assert.equal(signedOut, 1);
});
