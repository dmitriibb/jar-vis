// Run INSIDE the gateway: docker compose ... exec -T server node --input-type=module < deploy/smoke.mjs
// Uses only synthetic data. No cloud model call or provider credentials required.
import assert from 'node:assert/strict';
import { readFile, writeFile, unlink } from 'node:fs/promises';
const root = process.env.JARVIS_KNOWLEDGE_URL;
const headers = { Authorization: `Bearer ${process.env.JARVIS_KNOWLEDGE_TOKEN}` };
async function api(route, options = {}) {
 const r = await fetch(root+route,{...options,headers:{...headers,...options.headers}});
 assert.ok(r.ok, `knowledge ${route}: ${r.status}`); return r.status === 204 ? null : r.json();
}
async function tool(name,args) {
 const r = await api('/mcp',{method:'POST',headers:{'Content-Type':'application/json',Accept:'application/json, text/event-stream','MCP-Protocol-Version':'2025-03-26'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})});
 assert.ok(!r.error && !r.result.isError, `MCP ${name} failed`);
 return JSON.parse(r.result.content[0].text);
}
const stateFile='/data/.smoke.json';
const phase=process.env.SMOKE_PHASE || 'verify';
if (phase === 'seed') {
 const key=`deployment-test-${crypto.randomUUID()}`;
 const fact=await tool('remember_fact',{key,text:'The synthetic owl prefers pears.',source_reference:'explicit deployment test request'});
 const corrected=await tool('remember_fact',{key,text:'The synthetic owl prefers apples.',source_reference:'explicit deployment test correction'});
 assert.equal(fact.id,corrected.id);
 const form=new FormData();
 form.append('metadata',JSON.stringify({source_key:key,title:'Synthetic deployment fixture'}));
 form.append('file',new Blob(['# Owl rules\n\nThe synthetic owl receives three blue stones per turn.']), 'owl.md');
 const job=await api('/v1/documents',{method:'POST',body:form});
 for(let i=0;i<60;i++) {
  const status=await api(`/v1/jobs/${job.id}`);
  if(status.state==='succeeded') break;
  assert.notEqual(status.state,'failed');
  await new Promise(r=>setTimeout(r,500));
 }
 await writeFile(stateFile,JSON.stringify({key,id:fact.id,document:job.document_id}),{mode:0o600});
 console.log('Synthetic fact correction and document import completed.');
} else {
 const saved=JSON.parse(await readFile(stateFile));
 const facts=await tool('list_facts',{query:saved.key});
 assert.equal(facts.length,1); assert.equal(facts[0].text,'The synthetic owl prefers apples.');
 const hits=await tool('search_knowledge',{query:'blue stones',document_id:saved.document});
 assert.ok(hits.hits.length>0);
 const sections=await tool('read_section',{section_id:hits.hits[0].id});
 assert.match(JSON.stringify(sections),/three blue stones/);
 if(phase==='cleanup') {
  assert.equal((await tool('forget_fact',{fact_id:saved.id})).deleted,true);
  await api(`/v1/documents/${saved.document}`,{method:'DELETE'});
  assert.equal((await tool('list_facts',{query:saved.key})).length,0);
  await unlink(stateFile);
 }
 console.log(`Verified durable memory, corrections, keyword retrieval, source reading${phase==='cleanup' ? ', forgetting and cleanup' : ' after restart'}.`);
}
