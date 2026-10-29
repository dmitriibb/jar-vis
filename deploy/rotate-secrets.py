"""Rotate this stack's four local secrets without printing them. Provider credentials are untouched."""
import os
import json
import secrets
import subprocess
from pathlib import Path

os.umask(0o077)
repo=Path(__file__).resolve().parent.parent
env=repo/'deploy/.env'
values=dict(line.split('=',1) for line in env.read_text().splitlines() if '=' in line)
compose=['docker','compose','--env-file',str(env),'-f',str(repo/'deploy/compose.yaml')]
for key in ('DB_PASSWORD','KNOWLEDGE_TOKEN','SERVER_TOKEN','OPENCODE_PASSWORD'):
    values[key]=secrets.token_hex(32)
# Secrets contain only generated hex; SQL goes over stdin, never argv or logs.
subprocess.run(compose+['exec','-T','db','psql','-U','jarvis','-d','jarvis','-v','ON_ERROR_STOP=1'],
               input=f"ALTER ROLE jarvis PASSWORD '{values['DB_PASSWORD']}';\n", text=True, stdout=subprocess.DEVNULL, check=True)
temporary=env.with_suffix('.new')
with temporary.open('x') as f: f.writelines(f'{key}={value}\n' for key,value in values.items())
temporary.replace(env)
# The web-configured MCP list lives in the same backed-up gateway data directory.
# Rotate only the built-in knowledge connection; user-added endpoints are untouched.
mcp_path = Path(values['DATA_ROOT'])/'gateway/mcp.json'
if mcp_path.exists():
    servers = json.loads(mcp_path.read_text())
    for server in servers:
        if server.get('id') == 'knowledge' and server.get('url') == 'http://knowledge:47831/mcp':
            server['token'] = values['KNOWLEDGE_TOKEN']
    mcp_new = mcp_path.with_suffix('.new')
    with mcp_new.open('x') as f:
        json.dump(servers, f, indent=2)
    mcp_new.replace(mcp_path)
subprocess.run(compose+['up','-d','--force-recreate'],check=True,stdout=subprocess.DEVNULL)
print('Rotated all local stack secrets. Update Home with the new SERVER_TOKEN, then take a new snapshot.')
