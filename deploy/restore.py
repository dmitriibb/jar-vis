"""Restore a trusted private snapshot onto a NEW empty directory. Never overwrites a deployment."""
import argparse
import hashlib
import json
import os
import subprocess
import tarfile
from ipaddress import IPv4Address, IPv4Network
from pathlib import Path
from urllib.parse import urlparse

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('snapshot', type=Path)
p.add_argument('destination', type=Path)
p.add_argument('--lan-ip', required=True, type=IPv4Address)
p.add_argument('--lan-cidr', help='Allowed client subnet, defaults to the new host address with a /24 prefix')
p.add_argument('--home-origin', help='Override the saved dashboard origin. Pass an empty string to disable the dashboard proxy.')
p.add_argument('--project', default='jarvis', help='Compose project; must be unused on this host')
a=p.parse_args()
lan_network = IPv4Network(a.lan_cidr or f'{a.lan_ip}/24', strict=False)
if a.lan_ip not in lan_network:
    p.error('--lan-cidr must contain --lan-ip')
if a.home_origin:
    home_origin = urlparse(a.home_origin)
    if (
        home_origin.scheme not in ('http', 'https') or not home_origin.hostname
        or home_origin.username is not None or home_origin.path not in ('', '/')
        or home_origin.query or home_origin.fragment
    ):
        p.error('--home-origin must be an HTTP(S) origin with no credentials or path')
os.umask(0o077)
if not a.project or any(c not in 'abcdefghijklmnopqrstuvwxyz0123456789-_' for c in a.project):
    raise SystemExit('Use a lowercase Compose project name')
existing=subprocess.check_output(['docker','ps','-aq','--filter',f'label=com.docker.compose.project={a.project}'],text=True).strip()
if existing: raise SystemExit('Compose project already exists. Restore onto a fresh server or choose an unused --project.')
snap=a.snapshot.resolve()
if not (snap/'COMPLETE').is_file(): raise SystemExit('Incomplete snapshot')
for name, checksum in json.loads((snap/'manifest.json').read_text()).items():
    if name not in ('knowledge.dump','state.tar.gz','source.tar.gz') or hashlib.file_digest((snap/name).open('rb'), 'sha256').hexdigest()!=checksum:
        raise SystemExit('Snapshot checksum verification failed')
dest=a.destination.resolve()
dest.mkdir(mode=0o700, parents=True, exist_ok=False)
repo=dest/'source'; root=dest/'data'
repo.mkdir(); root.mkdir()
with tarfile.open(snap/'source.tar.gz') as t: t.extractall(repo, filter='data')
# Use Docker to preserve Linux ownership on state files, including OpenCode's SQLite database.
subprocess.run(['docker','run','--rm','--network','none','--mount',f'type=bind,src={root},dst=/data',
                '--mount',f'type=bind,src={snap},dst=/backup,readonly','debian:bookworm-slim',
                'tar','-xzf','/backup/state.tar.gz','-C','/data'],check=True)
env=repo/'deploy/.env'
values=dict(line.split('=',1) for line in env.read_text().splitlines() if '=' in line)
values.update(DATA_ROOT=str(root), LAN_IP=str(a.lan_ip), LAN_CIDR=str(lan_network),
              WEB_ORIGIN=f'http://{a.lan_ip}:47833')
if a.home_origin is not None:
    values.update(HOME_ORIGIN=a.home_origin.rstrip('/'), HOME_UPSTREAM=a.home_origin.rstrip('/'))
env.write_text(''.join(f'{k}={v}\n' for k,v in values.items()))
compose=['docker','compose','-p',a.project,'--env-file',str(env),'-f',str(repo/'deploy/compose.yaml')]
subprocess.run(compose+['up','-d','--wait','db'],check=True)
with (snap/'knowledge.dump').open('rb') as f:
    subprocess.run(compose+['exec','-T','db','pg_restore','-U','jarvis','-d','jarvis','--exit-on-error','--no-owner'],stdin=f,check=True)
subprocess.run(compose+['up','-d','--build'],check=True)
print(f'Restored into {dest}. Verify documents, facts and conversations before switching Home to this server.')
