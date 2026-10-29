import test from 'node:test';
import assert from 'node:assert/strict';
import { PCM16Resampler, spokenText } from '../public/speech-audio.js';

test('microphone resampling preserves frame boundaries and PCM16 limits', () => {
  const input = Array.from({ length: 48000 }, (_, i) => Math.sin(i / 100) * 1.2);
  const whole = new PCM16Resampler(48000).push(input);
  const resampler = new PCM16Resampler(48000), blocks = [];
  for (let i = 0; i < input.length; i += 128) blocks.push(...resampler.push(input.slice(i, i + 128)));
  assert.deepEqual(blocks, whole); assert.equal(blocks.length, 16000);
  assert.ok(blocks.every(value => value >= -32768 && value <= 32767));
});

test('voice reads only the short introduction and strips code/link syntax', () => {
  assert.equal(spokenText('**Hello** [Dima](https://example.org).\n-----------------------------------------\nSecret long details'), 'Hello Dima.');
  assert.equal(spokenText('```sh\nrm fake\n```\nDone.'), 'Done.');
  assert.equal(spokenText('word '.repeat(100)).split(' ').length, 50);
});
