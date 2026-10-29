"""Run on the Jarvis host with a private JSON file; never prints API credentials."""
import argparse
import json
import os
import re
from pathlib import Path

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('config', type=Path)
a = p.parse_args()
os.umask(0o077)
try:
    config = json.loads(a.config.read_text(encoding='utf-8-sig'))
    hostname, token = config['hostname'].strip().lower(), config['token'].strip()
    if not re.fullmatch(r'[a-z0-9-]+\.duckdns\.org', hostname):
        raise ValueError()
    if not re.fullmatch(r'[a-zA-Z0-9-]{20,128}', token):
        raise ValueError()
except Exception:
    raise SystemExit('Invalid private DuckDNS configuration; values not printed.')
repo = Path(__file__).resolve().parent.parent
env = repo / 'deploy/.env'
values = dict(line.split('=', 1) for line in env.read_text().splitlines() if '=' in line)
root = Path(values['DATA_ROOT']) / 'duckdns'
root.mkdir(mode=0o700, parents=True, exist_ok=True)
(root / 'sites').mkdir(mode=0o700, exist_ok=True)
credential = root / 'credentials.env'
credential.write_text('DUCKDNS_API_TOKEN=' + token + '\n')
credential.chmod(0o600)
(root / 'sites/duckdns.caddy').write_text((repo / 'deploy/Caddyfile.duckdns').read_text())
values['HOME_DOMAIN'] = hostname
new = env.with_suffix('.duckdns-new')
new.write_text(''.join(f'{k}={v}\n' for k, v in values.items()))
new.replace(env)
print(f'Configured dashboard.{hostname}; token stays in private persistent state.')
