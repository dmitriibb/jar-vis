"""Consistent portable snapshot. Briefly stops writers, always attempts to restart them."""
import hashlib
import json
import os
import subprocess
import tarfile
from datetime import datetime, timezone
from pathlib import Path

os.umask(0o077)
repo = Path(__file__).resolve().parent.parent
values = dict(line.split('=', 1) for line in (repo/'deploy/.env').read_text().splitlines() if '=' in line)
root = Path(values['DATA_ROOT']).resolve()
compose = ['docker', 'compose', '--env-file', str(repo/'deploy/.env'), '-f', str(repo/'deploy/compose.yaml')]
out = Path.home()/'jarvis-backups'/datetime.now(timezone.utc).strftime('%Y%m%dT%H%M%SZ')
out.mkdir(parents=True, mode=0o700, exist_ok=False)
running = subprocess.check_output(compose+['ps', '--services', '--status', 'running'], text=True).split()
writers = [name for name in running if name in ('web', 'server', 'opencode', 'knowledge', 'speech', 'https', 'duckdns')]
try:
    if writers:
        subprocess.run(compose+['stop']+writers, check=True)
    # Logical PostgreSQL dump is portable across machines; do not copy live PG data files.
    with (out/'knowledge.dump').open('xb') as f:
        subprocess.run(compose+['exec', '-T', 'db', 'pg_dump', '-U', 'jarvis', '-d', 'jarvis', '-Fc'], stdout=f, check=True)
    # The helper can read root-owned container files. It has no network and mounts data read-only.
    with (out/'state.tar.gz').open('xb') as f:
        subprocess.run(['docker', 'run', '--rm', '--network', 'none', '--mount', f'type=bind,src={root},dst=/data,readonly',
                        'debian:bookworm-slim', 'tar', '-C', '/data', '--exclude=./postgres', '-czf', '-', '.'], stdout=f, check=True)
    with tarfile.open(out/'source.tar.gz', 'w:gz') as t:
        for name in ('deploy', 'services/server', 'services/speech', 'services/knowledge', 'assistant/web', 'docs', 'README.md', 'task.notes.md', 'task.checkpoint.md', '.dockerignore'):
            if not (repo/name).exists():
                continue
            t.add(repo/name, arcname=name, filter=lambda info: None if any(part in ('target','node_modules','.data') for part in Path(info.name).parts) or (Path(info.name).name=='.env' and info.name!='deploy/.env') else info)
    manifest = {p.name: hashlib.file_digest(p.open('rb'), 'sha256').hexdigest() for p in out.iterdir() if p.is_file()}
    (out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
    (out/'COMPLETE').write_text('Jarvis snapshot v1: knowledge.dump + state.tar.gz + source.tar.gz\n')
    print(f'Complete private snapshot: {out}. Copy the ENTIRE directory off this server.')
finally:
    if writers:
        subprocess.run(compose+['start']+writers, check=True)
