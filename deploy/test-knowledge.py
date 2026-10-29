"""Run knowledge regression tests against an isolated database, without a cloud provider."""
import argparse
import os
import subprocess
from pathlib import Path

repo=Path(__file__).resolve().parent.parent
values=dict(line.split('=',1) for line in (repo/'deploy/.env').read_text().splitlines() if '=' in line)
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--skip-build',action='store_true',help='Use the already built matching test image')
if not p.parse_args().skip_build:
    subprocess.run(['docker','build','--target','build','-t','jarvis-knowledge-check','-f','deploy/Dockerfile.knowledge','.'],cwd=repo,env={**os.environ,'DOCKER_BUILDKIT':'1'},check=True)
result=subprocess.run(['docker','run','--rm','--network','jarvis_default',
                '--env',f"JARVIS_KNOWLEDGE_TEST_DATABASE_URL=postgres://jarvis:{values['DB_PASSWORD']}@db:5432/jarvis",
                '--mount',f'type=bind,src={repo}/services/knowledge/tests,dst=/src/tests,readonly',
                'jarvis-knowledge-check','cargo','test','--release','--locked','--','--include-ignored'])
if result.returncode:
    raise SystemExit('Knowledge regression failed; inspect test output above. Connection secrets are omitted.')
