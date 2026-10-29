import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { OpenCode } from '../src/opencode.mjs';
import { createServer } from '../src/server.mjs';
import { once } from 'node:events';

class MCPCode extends OpenCode {
 calls = []; active = false;
 async api(route, method = 'GET', body) {
  this.calls.push({route,method,body});
  if (route === '/api/session/active') return {data:this.active ? {ses_ours:{}} : {}};
  if (route === '/api/session/ses_ours') return {data:{location:{directory:this.config.workspace}}};
  if (route.startsWith('/api/model/default')) return {data:null};
  if (route.startsWith('/api/model?')) return {data:[]};
  if (route.startsWith('/api/mcp?')) return {data:[{name:'jarvis_knowledge',status:{status:'connected'}},{name:'jarvis_home',status:{status:'connected',error:'secret must stay hidden'}}]};
  return {data:[]};
 }
}
async function setup(t) {
 const root = await mkdtemp(path.join(tmpdir(),'jarvis-mcp-'));
 t.after(()=>rm(root,{recursive:true,force:true}));
 return new MCPCode({workspace:path.join(root,'workspace'),modelDirectory:root,model:'',knowledgeURL:'http://knowledge:47831',knowledgeToken:'knowledge-secret'});
}
const home = {name:'Home',url:'http://10.23.45.117:8081/mcp',enabled:true,token:'private-home-secret'};

test('independent MCP connections persist, hide secrets and work before provider login',async t=>{
 const oc=await setup(t);
 const result=await oc.saveMCP('home',home);
 assert.equal(result.servers.length,2);assert.equal(result.servers.find(s=>s.id==='home').status,'connected');
 assert.ok(!JSON.stringify(result).includes(home.token));assert.ok(!JSON.stringify(result).includes('secret must stay hidden'));
 let config=JSON.parse(await readFile(path.join(oc.config.workspace,'opencode.json'),'utf8'));
 assert.equal(config.mcp.servers.jarvis_home.headers.Authorization,'Bearer '+home.token);
 assert.ok(config.agents['jarvis-home-assistant'].permissions.some(p=>p.action==='jarvis_home_*' && p.effect==='allow'));
 const restarted=new MCPCode(oc.config);assert.equal((await restarted.readMCP()).length,2);
 await oc.saveMCP('home',{...home,enabled:false,token:''});
 config=JSON.parse(await readFile(path.join(oc.config.workspace,'opencode.json'),'utf8'));
 assert.equal(config.mcp.servers.jarvis_home,undefined);assert.ok(config.mcp.servers.jarvis_knowledge);
 assert.equal((await oc.readMCP()).find(s=>s.id==='home').token,home.token);
 await oc.deleteMCP('home');assert.deepEqual((await oc.readMCP()).map(s=>s.id),['knowledge']);
});

test('refresh evicts only the Jarvis workspace and rejects an active conversation',async t=>{
 const oc=await setup(t);await oc.refreshMCP();oc.calls=[];await oc.refreshMCP();
 assert.ok(oc.calls.some(c=>c.method==='DELETE' && c.route===`/api/debug/location${oc.scope()}`));
 assert.ok(!oc.calls.some(c=>c.route==='/api/location/reload'));
 oc.active=true;
 await assert.rejects(oc.refreshMCP(),/Finish or stop/);
 await assert.rejects(oc.saveMCP('home',home),/Finish or stop/);
 assert.equal((await oc.readMCP()).length,1);
});

test('credentials cannot follow a changed destination; server IDs and URL credentials are rejected',async t=>{
 const oc=await setup(t);await oc.saveMCP('home',home);
 await oc.saveMCP('home',{...home,url:'http://10.23.45.118:8081/mcp',token:''});
 assert.equal((await oc.readMCP()).find(s=>s.id==='home').token,'');
 for(const url of ['http://example.com/mcp','http://user:pass@10.23.45.1/mcp','http://10.23.45.1/mcp?token=x','file:///tmp/x']){
  await assert.rejects(oc.saveMCP('bad',{...home,url}));
 }
 await assert.rejects(oc.saveMCP('home_extra',home));
});

test('MCP management API requires authentication and does not require a model',async t=>{
 const oc=await setup(t),token='jarvis-test-password-at-least-24-characters';
 const server=createServer({token,origins:[]},oc);server.listen(0,'127.0.0.1');await once(server,'listening');
 t.after(()=>{server.close();server.closeAllConnections();});
 const base=`http://127.0.0.1:${server.address().port}`;
 assert.equal((await fetch(base+'/api/mcp')).status,401);
 const result=await fetch(base+'/api/mcp/servers/home',{method:'PUT',headers:{Authorization:'Bearer '+token,'Content-Type':'application/json'},body:JSON.stringify(home)});
 assert.equal(result.status,200);assert.ok(!(await result.text()).includes(home.token));
});
