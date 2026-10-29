import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { stageWeb } from '../scripts/stage-web.mjs';

test('native UI is a deterministic byte-for-byte copy, with no services or secrets', async t => {
  const directory = await mkdtemp(join(tmpdir(), 'jarvis-light-assets-'));
  // This exact directory is freshly created by mkdtemp; never remove source paths.
  t.after(() => rm(directory, { recursive: true }));
  const destination = pathToFileURL(directory + '/');
  const manifest = await stageWeb(destination);
  assert.deepEqual(await stageWeb(destination), manifest);
  for (const file of Object.keys(manifest.files)) assert.deepEqual(await readFile(new URL(file, destination)), await readFile(new URL('../../web/public/' + file, import.meta.url)));
  assert.ok(manifest.files['platform.js']); assert.ok(manifest.files['speech.js']);
  assert.ok(Object.values(manifest.files).reduce((sum, file) => sum + file.bytes, 0) < 200 * 1024);
  assert.ok((await readdir(destination)).every(file => /\.(html|css|js|svg)$/.test(file) || file === 'ui-version.json'));
});
