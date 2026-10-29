"""No network/credentials needed: verify private-only DNS updates and safe failures."""
import importlib.util
import io
import os
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import parse_qs, urlparse

spec = importlib.util.spec_from_file_location('updater', Path(__file__).with_name('duckdns-update.py'))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class Updates(unittest.TestCase):
    def test_explicit_private_ip_and_never_public_autodetection(self):
        env = {'HOME_DOMAIN': 'example.duckdns.org', 'DUCKDNS_API_TOKEN': 'test-only-token', 'LAN_IP': '10.23.45.155'}
        captured = []
        def request(url, **kwargs):
            captured.append(url)
            return io.BytesIO(b'OK')
        with patch.dict(os.environ, env, clear=True), patch.object(module.urllib.request, 'urlopen', request):
            self.assertEqual(module.update(), 'DuckDNS private IPv4 refreshed.')
        values = parse_qs(urlparse(captured[0]).query)
        self.assertEqual(values['ip'], ['10.23.45.155'])
        self.assertEqual(values['domains'], ['example'])
        self.assertNotIn('txt', values)

    def test_no_credentials_or_non_private_target_make_no_request(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(module.urllib.request, 'urlopen') as request:
            module.update(); request.assert_not_called()
        env = {'HOME_DOMAIN': 'example.duckdns.org', 'DUCKDNS_API_TOKEN': 'test-only-token', 'LAN_IP': '8.8.8.8'}
        with patch.dict(os.environ, env, clear=True), patch.object(module.urllib.request, 'urlopen') as request:
            self.assertIn('Refusing', module.update()); request.assert_not_called()

    def test_credential_bearing_errors_are_never_returned(self):
        env = {'HOME_DOMAIN': 'example.duckdns.org', 'DUCKDNS_API_TOKEN': 'test-only-token', 'LAN_IP': '10.23.45.155'}
        with patch.dict(os.environ, env, clear=True), patch.object(module.urllib.request, 'urlopen', side_effect=ValueError('https://example/?token=test-only-token')):
            self.assertNotIn('test-only-token', module.update())


if __name__ == '__main__':
    unittest.main()
