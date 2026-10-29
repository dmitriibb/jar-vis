import test from 'node:test';
import assert from 'node:assert/strict';
import { Speech } from '../public/speech.js';

function fixture(t) {
  const previous = new Map();
  const replace = (key,value) => { previous.set(key,Object.getOwnPropertyDescriptor(globalThis,key)); Object.defineProperty(globalThis,key,{configurable:true,writable:true,value}); };
  const nodes = new Map();
  function node(id) {
    if (!nodes.has(id)) nodes.set(id,{ textContent:'',hidden:false,disabled:false,classList:{add(){},remove(){}},setAttribute(){},addEventListener(){},setPointerCapture(){} });
    return nodes.get(id);
  }
  replace('document',{ getElementById:node,addEventListener(){} });
  replace('window',{isSecureContext:true,addEventListener(){}});
  const track = { stops:0, stop(){this.stops++;} };
  const media = {getTracks:()=>[track]};
  replace('navigator',{mediaDevices:{getUserMedia:async()=>media}});
  replace('AudioContext',class { constructor(){this.state='running'; this.audioWorklet={addModule:async()=>{}};} resume(){return Promise.resolve();} createMediaStreamSource(){return {connect:n=>n,disconnect(){}};} });
  replace('AudioWorkletNode',class { constructor(){this.port={close(){}};} connect(){return this;} disconnect(){} });
  t.after(()=>{ speech.disconnect(); for(const [key,descriptor] of previous) {if(descriptor)Object.defineProperty(globalThis,key,descriptor);else delete globalThis[key];} });
  const reports=[],submitted=[];
  const speech=new Speech({api:async()=>{},endpoint:()=>'',report:text=>reports.push(text),authenticated:()=>true,submit:async text=>submitted.push(text),storage:{get:()=>null,set(){}}});
  speech.refresh=async()=>{speech.config={stt:{enabled:true,loaded:'vosk-en'},tts:{enabled:true,loaded:'piper-en'}};};
  return {speech,track,media,reports,submitted,node};
}

test('releasing during microphone permission closes the late stream without recording',async t=>{
  const {speech,track,media}=fixture(t);
  let grant, requested;
  const waiting=new Promise(resolve=>{requested=resolve;});
  navigator.mediaDevices.getUserMedia=()=>{requested();return new Promise(resolve=>{grant=resolve;});};
  speech.held=true;
  const start=speech.listen();
  await waiting;
  speech.held=false; speech.endInput(); grant(media); await start;
  assert.equal(track.stops,1); assert.equal(speech.inputSocket,undefined);
});

test('streaming partials stay unsent until release and final completion; mute cancels playback',async t=>{
  const {speech,track,submitted,node}=fixture(t);
  const sent=[];
  const ws={readyState:1,send:value=>sent.push(value),close(){this.onclose?.();}};
  speech.socket=async()=>ws; speech.held=true; await speech.listen();
  ws.onmessage({data:JSON.stringify({type:'ready'})});
  ws.onmessage({data:JSON.stringify({type:'partial',text:'hello jarvis'})});
  assert.deepEqual(submitted,[]); assert.match(node('voice-status').textContent,/hello jarvis/);
  speech.held=false; speech.endInput(); assert.deepEqual(sent,['end']); assert.equal(track.stops,1);
  ws.onmessage({data:JSON.stringify({type:'final',text:'hello jarvis'})});
  ws.onmessage({data:JSON.stringify({type:'done'})});
  assert.deepEqual(submitted,['hello jarvis']); assert.equal(speech.inputSocket,null);
  let stopped=0,closed=0;
  speech.sources.add({stop:()=>stopped++}); speech.outputSocket={close:()=>closed++};
  node('mute').onclick();
  assert.equal(speech.muted,true); assert.equal(stopped,1); assert.equal(closed,1);
  assert.equal(node('speech-test').disabled,true);
});
