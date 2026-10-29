import { saveDownload } from './platform.js';
export const FILE_TYPES = /\.(png|jpe?g|webp|pdf|md|txt)$/i;
export function validateFiles(existing, incoming) {
  const all = [...existing, ...incoming];
  if (all.length > 4) throw new Error('Attach up to four files per message.');
  if (incoming.some(file => !FILE_TYPES.test(file.name) || !file.size || file.size > 10 * 1024 * 1024)) throw new Error('Choose PNG, JPEG, WebP, PDF, Markdown or text, up to 10 MiB each.');
  if (all.reduce((sum,file) => sum + file.size,0) > 20 * 1024 * 1024) throw new Error('Attachments must total at most 20 MiB per message.');
  return all;
}

export class ChatFiles {
  constructor({api,endpoint,session,secret,pending,report,foreground=()=>true}) {
    Object.assign(this,{api,endpoint,session,secret,pending,report,foreground}); this.draft=[]; this.generation=0;
    this.$=id=>document.getElementById(id);
    this.$('attach').onclick=()=>this.$('chat-file-input').click();
    this.$('chat-file-input').onchange=()=>{this.add([...this.$('chat-file-input').files]);this.$('chat-file-input').value='';};
    this.$('chat-form').addEventListener('paste',event=>{
      const files=[...(event.clipboardData?.files || [])]; if(files.length){event.preventDefault();this.add(files);}
    });
    this.$('chat-form').addEventListener('dragover',event=>{if(event.dataTransfer?.types.includes('Files'))event.preventDefault();});
    this.$('chat-form').addEventListener('drop',event=>{if(event.dataTransfer?.files.length){event.preventDefault();this.add([...event.dataTransfer.files]);}});
    this.$('chat-files-refresh').onclick=()=>this.refresh().catch(error=>report(error.message));
  }
  add(files) {
    if(this.pending())return;
    try {this.draft=validateFiles(this.draft,files);this.render();}catch(error){this.report(error.message);}
  }
  render() {
    this.$('attach').disabled=this.pending();
    this.$('pending-files').replaceChildren(...this.draft.map(file=>{
      const item=document.createElement('div');item.className='attachment-chip';
      const label=document.createElement('span');label.textContent=`${file.name} · ${(file.size/1024).toFixed(0)} KB${file.id?' · saved':''}`;
      const remove=document.createElement('button');remove.type='button';remove.className='text-button';remove.textContent='×';remove.setAttribute('aria-label',`Remove ${file.name} from message`);remove.disabled=this.pending();
      remove.onclick=()=>{this.draft=this.draft.filter(value=>value!==file);this.render();};
      item.append(label,remove);return item;
    }));
  }
  clear(){this.draft=[];this.render();}
  sessionChanged(preserve=false){++this.generation;clearTimeout(this.timer);this.$('chat-file-list').replaceChildren();this.$('chat-files').hidden=!this.session();if(!preserve)this.clear();if(this.session())this.refresh().catch(()=>{});}
  async upload(id) {
    if(!this.draft.length)return [];
    const ids=[];
    for(const file of this.draft){
      if(!file.id){const form=new FormData();form.append('file',file,file.name);const saved=await this.api(`/sessions/${id}/attachments`,{method:'POST',body:form});file.id=saved.id;file.session=id;this.render();}
      if(file.session!==id)throw new Error('These files belong to another conversation. Reattach them here.');
      ids.push(file.id);
    }
    await this.refresh().catch(()=>{});return ids;
  }
  async download(id,filename){
    const response=await fetch(this.endpoint(`/sessions/${this.session()}/attachments/${id}`),{redirect:'error',credentials:this.secret().url?'omit':'same-origin',headers:this.secret().token?{Authorization:`Bearer ${this.secret().token}`}:{}});
    if(!response.ok)throw new Error('Could not download this attachment.');
    await saveDownload(response,filename);
  }
  async refresh() {
    const id=this.session(),generation=this.generation;if(!id||!this.foreground())return;
    const files=await this.api(`/sessions/${id}/attachments`);
    if(generation!==this.generation||id!==this.session())return;
    this.$('chat-files').hidden=!files.length;
    this.$('chat-file-list').replaceChildren(...files.map(file=>{
      const item=document.createElement('div');item.className='chat-file';
      const download=document.createElement('button');download.type='button';download.className='text-button';download.textContent=file.filename;
      download.onclick=()=>this.download(file.id,file.filename).catch(error=>this.report(error.message));
      const attach=document.createElement('button');attach.type='button';attach.className='text-button';attach.textContent='Attach again';
      attach.onclick=()=>this.add([{name:file.filename,size:Number(file.byte_size),id:file.id,session:id}]);
      const status=document.createElement('p');status.className='fine';
      status.textContent=file.index_state==='succeeded'?'Saved · searchable in Knowledge':file.index_state==='failed'?'Saved · not searchable (text extraction failed; the model can still inspect the file)':file.job_id?'Saved · indexing…':file.content_type.startsWith('image/')?'Image saved · ask Jarvis to remember details':'Saved · indexing unavailable';
      item.append(download,attach,status);return item;
    }));
    clearTimeout(this.timer);
    if(this.foreground()&&files.some(file=>['queued','running'].includes(file.index_state)))this.timer=setTimeout(()=>this.refresh().catch(()=>{}),2000);
  }
}
