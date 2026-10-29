import test from 'node:test';
import assert from 'node:assert/strict';
import { chatAttachments, attachmentIDs, MAX_FILE } from '../src/attachments.mjs';
import { normalizeMessages } from '../src/opencode.mjs';
import { validateFiles, ChatFiles } from '../../../assistant/web/public/attachments.js';
import http from 'node:http';
import { once } from 'node:events';
import { createServer } from '../src/server.mjs';
import { HttpError, OpenCode } from '../src/opencode.mjs';

const id='11111111-1111-4111-8111-111111111111';
test('ordinary text chat does not wait for optional attachment storage',async()=>{
  assert.deepEqual(await ChatFiles.prototype.upload.call({draft:[],refresh:()=>{throw new Error('must not query storage');}},'ses_ours'),[]);
});
test('file IDs and browser file selection reject paths, duplicates and oversized turns',()=>{
  assert.deepEqual(attachmentIDs([id]),[id]);
  for(const value of [[id,id],['../secret'],'file://secret',Array(5).fill(id)])assert.throws(()=>attachmentIDs(value));
  for(const file of [{name:'x.svg',size:10},{name:'x.md',size:0},{name:'x.png',size:MAX_FILE+1}])assert.throws(()=>validateFiles([],[file]));
  assert.throws(()=>validateFiles([],[1,2,3].map(n=>({name:`${n}.md`,size:MAX_FILE}))));
  assert.equal(validateFiles([],[{name:'Text.MD',size:10}]).length,1);
});

test('attachment resolution is session scoped, bounded, model checked and uses only saved bytes',async()=>{
  const content=Buffer.from('# Test\nA fictional fixture.'),calls=[];
  const row={id,session_id:'ses_ours',filename:'fixture.md',byte_size:content.length,content_type:'text/markdown',document_id:'22222222-2222-4222-8222-222222222222',index_state:'queued'};
  const bridge=chatAttachments(async route=>{calls.push(route);return route.endsWith('/'+id)?new Response(content):Response.json([row]);});
  let checked=false;
  const result=await bridge.prompt('ses_ours',[id],{checkAttachmentModel:async(s,files)=>{checked=true;assert.equal(files[0].id,id);}},{model:'openai/test'});
  assert.equal(checked,true);assert.equal(result.files[0].uri,'data:text/markdown;base64,'+content.toString('base64'));
  assert.ok(result.context.includes(row.document_id));assert.equal(result.attachments[0].id,id);
  await assert.rejects(()=>bridge.prompt('ses_other',[id],{},{}),/not found/);
  assert.ok(calls.every(route=>route.startsWith('/v1/chat/sessions/')));
  const huge=chatAttachments(async()=>Response.json([{...row,byte_size:MAX_FILE*3}]));
  await assert.rejects(()=>huge.prompt('ses_ours',[id],{},{}),/20 MiB/);
});

test('transcript metadata shows original user text and safe file links without returning data URIs',()=>{
  const message={id:'msg_fixture',type:'user',text:'internal context',files:[{uri:'data:image/png;base64,PRIVATE'}],metadata:{jarvis_attachment_version:1,jarvis_text:'Please read this.',jarvis_attachments:[{id,filename:'safe.png',content_type:'image/png'}]}};
  const output=normalizeMessages([message]);
  assert.equal(output[0].text,'Please read this.');assert.equal(output[0].attachments[0].id,id);
  assert.ok(!JSON.stringify(output).includes('PRIVATE'));assert.ok(!JSON.stringify(output).includes('internal context'));
});

test('gateway authenticates uploads and refuses attachment replay from another session',async t=>{
  const row={id,session_id:'ses_ours',filename:'fixture.md',byte_size:4,content_type:'text/markdown'};
  const upstream=http.createServer(async(req,res)=>{
    assert.equal(req.headers.authorization,'Bearer fixture-knowledge-key');
    if(req.url.endsWith('/'+id)){res.end('test');return;}
    for await(const ignored of req){};
    res.setHeader('Content-Type','application/json');res.end(JSON.stringify(req.method==='POST'?row:[row]));
  });upstream.listen(0,'127.0.0.1');await once(upstream,'listening');
  let prompt;
  const oc={owned:async key=>{if(!['ses_ours','ses_other'].includes(key))throw new HttpError(404,'Session not found.');},snapshot:async()=>({active:false,session:{model:'fixture'}}),checkAttachmentModel:async()=>{},api:async(route,method,body)=>{prompt=body;}};
  const token='fixture-server-token-at-least-24-characters',origin='http://fixture.local';
  const server=createServer({token,origins:[origin],knowledgeURL:`http://127.0.0.1:${upstream.address().port}`,knowledgeToken:'fixture-knowledge-key'},oc);
  server.listen(0,'127.0.0.1');await once(server,'listening');
  t.after(()=>{server.close();server.closeAllConnections();upstream.close();upstream.closeAllConnections();});
  const base=`http://127.0.0.1:${server.address().port}/api/sessions/`;
  const headers={Authorization:`Bearer ${token}`,Origin:origin};
  assert.equal((await fetch(base+'ses_ours/attachments')).status,401);
  assert.equal((await fetch(base+'ses_private/attachments',{headers})).status,404);
  const form=new FormData();form.append('file',new Blob(['test']),'fixture.md');
  assert.equal((await fetch(base+'ses_ours/attachments',{method:'POST',headers,body:form})).status,201);
  assert.equal((await fetch(base+'ses_other/prompt',{method:'POST',headers:{...headers,'Content-Type':'application/json'},body:JSON.stringify({text:'Read',attachments:[id]})})).status,404);
  assert.equal((await fetch(base+'ses_ours/prompt',{method:'POST',headers:{...headers,'Content-Type':'application/json'},body:JSON.stringify({text:'Read',attachments:[id]})})).status,202);
  assert.equal(prompt.files[0].uri,'data:text/markdown;base64,dGVzdA==');
  assert.equal(prompt.metadata.jarvis_text,'Read');
});

test('models without image/PDF input cannot silently ignore attachments',async()=>{
  const oc={model:'fixture/text',scope:()=>'',config:{},api:async()=>({data:[{providerID:'fixture',id:'text',capabilities:{input:['text']}}]})};
  await assert.rejects(()=>OpenCode.prototype.checkAttachmentModel.call(oc,{},[{content_type:'image/png'}]),/does not support image/);
  await OpenCode.prototype.checkAttachmentModel.call(oc,{},[{content_type:'text/markdown'}]);
});
