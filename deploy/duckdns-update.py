"""Refresh only the configured LAN IPv4 record. Never autodetect a public IP."""
import ipaddress
import os
import re
import time
import urllib.parse
import urllib.request


def update():
    hostname = os.environ.get('HOME_DOMAIN', '')
    token = os.environ.get('DUCKDNS_API_TOKEN', '')
    address = os.environ.get('LAN_IP', '')
    if not hostname or not token:
        return 'DuckDNS not configured; no update made.'
    if not re.fullmatch(r'[a-z0-9-]+\.duckdns\.org', hostname):
        return 'Invalid DuckDNS hostname; no update made.'
    try:
        ip = ipaddress.ip_address(address)
        if ip.version != 4 or not ip.is_private:
            return 'Refusing non-private IPv4 mapping.'
        query = urllib.parse.urlencode({'domains': hostname.split('.')[0], 'token': token, 'ip': address})
        with urllib.request.urlopen('https://www.duckdns.org/update?' + query, timeout=30) as response:
            ok = response.read(100).strip() == b'OK'
        return 'DuckDNS private IPv4 refreshed.' if ok else 'DuckDNS update rejected; retrying later.'
    except Exception:
        # urllib exceptions can contain credential-bearing URLs: never print them.
        return 'DuckDNS update unavailable; retrying later.'


if __name__ == '__main__':
    while True:
        print(update(), flush=True)
        time.sleep(3600)
