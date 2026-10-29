import { createHash } from 'node:crypto';
import { mkdir, readdir, readFile, writeFile, unlink } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

export async function stageWeb(destination = new URL('../dist/', import.meta.url)) {
  const source = new URL('../../web/public/', import.meta.url);
  await mkdir(destination, { recursive: true });
  const files = {};
  for (const entry of (await readdir(source, { withFileTypes: true })).sort((a, b) => a.name.localeCompare(b.name))) {
    if (!entry.isFile() || !/\.(html|css|js|svg)$/.test(entry.name)) continue;
    const bytes = await readFile(new URL(entry.name, source));
    await writeFile(new URL(entry.name, destination), bytes);
    files[entry.name] = { bytes: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') };
  }
  const manifest = { schema: 1, files, sha256: createHash('sha256').update(JSON.stringify(files)).digest('hex') };
  // dist is generated. Never let stale files become bundled application assets.
  for (const entry of await readdir(destination, { withFileTypes: true })) {
    if (!entry.isFile()) throw new Error('Unexpected directory/link in generated asset staging.');
    if (!(entry.name in files) && entry.name !== 'ui-version.json') await unlink(new URL(entry.name, destination));
  }
  await writeFile(new URL('ui-version.json', destination), JSON.stringify(manifest, null, 2) + '\n');
  return manifest;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const manifest = await stageWeb();
  console.log(`Staged ${Object.keys(manifest.files).length} shared UI assets (${manifest.sha256.slice(0, 12)}).`);
}
