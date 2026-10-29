"""Run once on the Linux server. Never prints secrets or overwrites configuration."""
import argparse
import os
import secrets
from ipaddress import IPv4Address, IPv4Network
from pathlib import Path
from urllib.parse import urlparse

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--lan-ip', type=IPv4Address, required=True, help='IPv4 address of the Jarvis host')
parser.add_argument('--lan-cidr', help='Allowed client subnet, defaults to the host address with a /24 prefix')
parser.add_argument('--home-origin', default='', help='Optional dashboard origin, such as http://home.example.test:8080')
args = parser.parse_args()
lan_network = IPv4Network(args.lan_cidr or f'{args.lan_ip}/24', strict=False)
if args.lan_ip not in lan_network:
    parser.error('--lan-cidr must contain --lan-ip')
home_origin = urlparse(args.home_origin)
if args.home_origin and (
    home_origin.scheme not in ('http', 'https') or not home_origin.hostname
    or home_origin.username is not None or home_origin.path not in ('', '/')
    or home_origin.query or home_origin.fragment
):
    parser.error('--home-origin must be an HTTP(S) origin with no credentials or path')

os.umask(0o077)
env = Path(__file__).parent / '.env'
if env.exists():
    raise SystemExit('Configuration already exists; preserved. Edit deploy/.env to change it.')
root = Path.home() / 'jarvis-data'
root.mkdir(mode=0o700, exist_ok=True)
for name in ('postgres', 'originals', 'opencode', 'gateway/workspace', 'speech', 'tls', 'duckdns/sites'):
    (root / name).mkdir(mode=0o700, parents=True, exist_ok=True)
values = dict(DATA_ROOT=str(root), LAN_IP=str(args.lan_ip), LAN_CIDR=str(lan_network),
              WEB_ORIGIN=f'http://{args.lan_ip}:47833', HOME_ORIGIN=args.home_origin.rstrip('/'),
              HOME_UPSTREAM=args.home_origin.rstrip('/'),
              DB_PASSWORD=secrets.token_hex(32), KNOWLEDGE_TOKEN=secrets.token_hex(32),
              SERVER_TOKEN=secrets.token_hex(32), OPENCODE_PASSWORD=secrets.token_hex(32), OPENCODE_MODEL='')
with env.open('x', encoding='utf-8') as f:
    f.writelines(f'{key}={value}\n' for key, value in values.items())
print('Created private deploy/.env and ~/jarvis-data. No credentials were printed.')
