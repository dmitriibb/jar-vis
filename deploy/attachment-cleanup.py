"""Verify/restart-test then remove only the synthetic attachment-smoke manifest's data.

Run on the Jarvis host from the repo. Refuses a session with extra household turns.
No existing user attachments, knowledge, sessions or facts are enumerated/deleted.
"""
import json
import re
import subprocess
from pathlib import Path
from uuid import UUID

script = r'''
import {readFile} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
const saved=JSON.parse(await readFile('/data/.attachment-smoke.json','utf8'));
assert.match(saved.key,/^attachment-fixture-[0-9a-f-]{36}$/);
const headers={Authorization:`Bearer ${process.env.JARVIS_SERVER_TOKEN}`,'Content-Type':'application/json'};
const base='http://127.0.0.1:47832/api';
async function api(route,method='GET',body){const r=await fetch(base+route,{method,headers,body:body===undefined?undefined:JSON.stringify(body)});assert.ok(r.ok,`Fixture request ${r.status}`);return r.status===204?null:r.json();}
const snapshot=await api(`/sessions/${saved.session}/snapshot`);
const users=snapshot.messages.filter(m=>m.role==='user');
assert.equal(users.length,2,'Refusing cleanup: session has additional turns');
assert.ok(users[0].text.startsWith('Integration test using only these synthetic files.'));
assert.ok(users[1].text.includes(saved.key));
const files=await api(`/sessions/${saved.session}/attachments`);
assert.equal(files.length,saved.files.length);
for(const file of saved.files){
 assert.ok(files.some(f=>f.id===file.id));
 const r=await fetch(base+`/sessions/${saved.session}/attachments/${file.id}`,{headers});assert.ok(r.ok);
 assert.equal(createHash('sha256').update(Buffer.from(await r.arrayBuffer())).digest('hex'),file.checksum);
 if(file.document_id){const result=await api('/knowledge/search','POST',{query:file.filename.endsWith('.md')?'fictional parcel':'fictional PDF',document_id:file.document_id,limit:5});assert.ok(result.hits.length);}
}
async function tool(name,args){const r=await fetch(process.env.JARVIS_KNOWLEDGE_URL+'/mcp',{method:'POST',headers:{Authorization:`Bearer ${process.env.JARVIS_KNOWLEDGE_TOKEN}`,'Content-Type':'application/json',Accept:'application/json, text/event-stream','MCP-Protocol-Version':'2025-03-26'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})});const v=await r.json();assert.ok(!v.error&&!v.result.isError);return JSON.parse(v.result.content[0].text);}
const facts=await tool('list_facts',{query:saved.key});assert.equal(facts.length,1);assert.equal(facts[0].id,saved.fact);assert.match(facts[0].text,/MAPLE.?719/i);
assert.equal((await tool('forget_fact',{fact_id:saved.fact})).deleted,true);
for(const document of saved.documents)await api(`/knowledge/documents/${document}`,'DELETE');
await api(`/sessions/${saved.session}`,'DELETE');
console.log(JSON.stringify(saved));
'''
result = subprocess.run(['docker', 'exec', '-i', 'jarvis-server-1', 'node', '--input-type=module'], input=script, text=True, capture_output=True)
if result.returncode:
    raise SystemExit('Fixture cleanup refused or verification failed; inspect the isolated fixture manually. No blanket cleanup will run.\n'+result.stderr[-1500:])
saved = json.loads(result.stdout)
if not re.fullmatch(r'ses[a-zA-Z0-9_-]{1,117}', saved['session']):
    raise SystemExit('Invalid fixture session ID')
ids = [str(UUID(file['id'])) for file in saved['files']]
if len(ids) != 3:
    raise SystemExit('Unexpected fixture count')
sql = "DELETE FROM chat_attachments WHERE session_id='" + saved['session'] + "' AND id IN (" + ','.join("'"+id+"'" for id in ids) + ");\n"
subprocess.run(['docker','exec','-i','jarvis-db-1','psql','-U','jarvis','-d','jarvis','-v','ON_ERROR_STOP=1'],input=sql,text=True,check=True,stdout=subprocess.DEVNULL)
values = dict(line.split('=',1) for line in (Path('deploy/.env')).read_text().splitlines() if '=' in line)
extensions = {'text/markdown':'md','application/pdf':'pdf','image/png':'png'}
paths = ['/data/sessions/'+saved['session']+'/'+str(UUID(file['id']))+'.'+extensions[file['content_type']] for file in saved['files']]
subprocess.run(['docker','run','--rm','--network','none','--mount',f"type=bind,src={values['DATA_ROOT']}/originals,dst=/data",'debian:bookworm-slim','rm','--',*paths],check=True)
subprocess.run(['docker','run','--rm','--network','none','--mount',f"type=bind,src={values['DATA_ROOT']}/originals,dst=/data",'debian:bookworm-slim','rmdir','--','/data/sessions/'+saved['session']],check=True)
subprocess.run(['docker','exec','jarvis-server-1','rm','--','/data/.attachment-smoke.json'],check=True)
print('Restart persistence, original SHA-256 and indexed retrieval verified. Removed only the three synthetic attachments, their documents, one test fact and fixture session.')
