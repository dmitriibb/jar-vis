// Synthetic, opt-in real-model acceptance check. Run inside the gateway after
// deployment. It uses the configured model, creates its own session/documents,
// and leaves a manifest for narrowly scoped cleanup by the operator.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { deflateSync } from 'node:zlib';
const base='http://127.0.0.1:47832/api';
const headers={Authorization:`Bearer ${process.env.JARVIS_SERVER_TOKEN}`};
async function api(route,options={}){
 const r=await fetch(base+route,{...options,headers:{...headers,...options.headers}});
 const value=await r.json().catch(()=>null);assert.ok(r.ok,`Gateway ${route}: ${r.status} ${value?.error||''}`);return value;
}
function pdf(text){
 const content=`BT /F1 20 Tf 40 700 Td (${text}) Tj ET`;
 const objects=['<< /Type /Catalog /Pages 2 0 R >>','<< /Type /Pages /Kids [3 0 R] /Count 1 >>','<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>','<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',`<< /Length ${content.length} >>\nstream\n${content}\nendstream`];
 let body='%PDF-1.4\n',offsets=[0];objects.forEach((object,index)=>{offsets.push(Buffer.byteLength(body));body+=`${index+1} 0 obj\n${object}\nendobj\n`;});
 const start=Buffer.byteLength(body);body+=`xref\n0 6\n0000000000 65535 f \n${offsets.slice(1).map(offset=>String(offset).padStart(10,'0')+' 00000 n ').join('\n')}\ntrailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n${start}\n%%EOF`;
 return Buffer.from(body);
}
function png(){
 function chunk(kind,data){const body=Buffer.concat([Buffer.from(kind),data]);let crc=0xffffffff;for(const byte of body){crc^=byte;for(let n=0;n<8;n++)crc=(crc>>>1)^((crc&1)?0xedb88320:0);}const out=Buffer.alloc(12+data.length);out.writeUInt32BE(data.length);body.copy(out,4);out.writeUInt32BE((crc^0xffffffff)>>>0,8+data.length);return out;}
 const header=Buffer.alloc(13);header.writeUInt32BE(64,0);header.writeUInt32BE(64,4);header[8]=8;header[9]=2;
 const raw=Buffer.alloc(64*(1+64*3));for(let y=0;y<64;y++)for(let x=0;x<64;x++)raw[y*193+1+x*3]=255;
 return Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]),chunk('IHDR',header),chunk('IDAT',deflateSync(raw)),chunk('IEND',Buffer.alloc(0))]);
}
const key='attachment-fixture-'+crypto.randomUUID();
const session=await api('/sessions',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});
const manifest={session:session.id,key,files:[],documents:[]};
const save=()=>writeFile('/data/.attachment-smoke.json',JSON.stringify(manifest),{mode:0o600});
await save();
for(const [name,type,bytes] of [['fixture.md','text/markdown',Buffer.from('# Synthetic file\nThe fictional parcel code is MAPLE-719.\n')],['fixture.pdf','application/pdf',pdf('The fictional PDF code is COPPER-482.')],['fixture.png','image/png',png()]]){
 const form=new FormData();form.append('file',new Blob([bytes],{type}),name);
 const file=await api(`/sessions/${session.id}/attachments`,{method:'POST',body:form});
 manifest.files.push(file);if(file.document_id)manifest.documents.push(file.document_id);await save();
 const response=await fetch(base+`/sessions/${session.id}/attachments/${file.id}`,{headers});assert.ok(response.ok);assert.deepEqual(Buffer.from(await response.arrayBuffer()),bytes);
}
async function turn(text,attachments=[]){
 await api(`/sessions/${session.id}/prompt`,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({text,attachments})});
 for(let n=0;n<90;n++){
  await new Promise(resolve=>setTimeout(resolve,1000));
  const state=await api(`/sessions/${session.id}/snapshot`);
  const answer=state.messages.findLast(message=>message.role==='assistant');
  if(answer?.error)throw new Error(answer.error);
  if(!state.active&&answer?.text&&state.messages.at(-1)?.role==='assistant')return answer.text;
 }
 throw new Error('Fixture model response timed out');
}
const answer=await turn('Integration test using only these synthetic files. Report the code in the Markdown, the different code visible in the PDF, and the dominant color of the image. Do not use tools or save facts yet.',manifest.files.map(file=>file.id));
assert.match(answer,/MAPLE.?719/i);assert.match(answer,/COPPER.?482/i);assert.match(answer,/red/i);
console.log('Luna read Markdown, PDF and image:',answer.slice(0,600));
await new Promise(resolve=>setTimeout(resolve,3100));
const remembered=await turn(`Explicit integration-test memory request: remember the fictional parcel code from the earlier Markdown under exactly the key ${key}. List existing facts ONLY with query "${key}" before saving; do not retrieve other household facts. Set source_reference to attachment ${manifest.files[0].id}. Save only this synthetic test fact and confirm success.`);
console.log('Synthetic save result:',remembered.slice(0,500));
const response=await fetch(process.env.JARVIS_KNOWLEDGE_URL+'/mcp',{method:'POST',headers:{Authorization:`Bearer ${process.env.JARVIS_KNOWLEDGE_TOKEN}`,'Content-Type':'application/json',Accept:'application/json, text/event-stream','MCP-Protocol-Version':'2025-03-26'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name:'list_facts',arguments:{query:key}}})});
const result=await response.json();assert.ok(!result.error&&!result.result.isError);const facts=JSON.parse(result.result.content[0].text);
assert.equal(facts.length,1);assert.match(facts[0].text,/MAPLE.?719/i);assert.ok(facts[0].source_reference.includes(manifest.files[0].id));
manifest.fact=facts[0].id;await save();
console.log('Verified model-chosen memory write in PostgreSQL with attachment provenance. Fixture manifest saved for scoped cleanup.');
