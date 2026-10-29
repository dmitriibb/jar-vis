import { spokenText } from './speech-audio.js';
import { websocketEndpoint } from './connection.js';

export class Speech {
  constructor({ api, endpoint, report, authenticated, submit, storage }) {
    Object.assign(this, { api, endpoint, report, authenticated, submit, storage });
    this.config = null; this.muted = storage.get() === 'true'; this.epoch = 0;
    this.sources = new Set(); this.pendingSockets = new Set(); this.held = false; this.suppressClick = false;
    this.$ = id => document.getElementById(id);
    this.$('mute').onclick = () => { this.muted = !this.muted; storage.set(String(this.muted)); if (this.muted) this.stopSpeaking(); else this.unlock(); this.renderMute(); };
    this.$('speech-refresh').onclick = () => this.run(() => this.refresh());
    this.$('speech-test').onclick = () => { this.unlock(); this.run(() => this.speak(this.config?.tts?.model === 'piper-ru' ? 'Привет! Я Джарвис.' : 'Hello! I am Jarvis.')); };
    for (const kind of ['stt','tts']) {
      this.$(`${kind}-form`).onsubmit = event => { event.preventDefault(); this.run(async () => {
        this.stop();
        this.config = await api(`/speech/${kind}`, { method: 'PUT', body: JSON.stringify({ enabled: this.$(`${kind}-enabled`).checked, model: this.$(`${kind}-model`).value }) });
        this.render();
      }); };
      for (const action of ['load','unload']) this.$(`${kind}-${action}`).onclick = () => this.run(async () => {
        this.stop(); this.config = await api(`/speech/${kind}/${action}`, { method: 'POST', body: '{}' }); this.render(); this.watch();
      });
    }
    const pet = this.$('pet');
    pet.addEventListener('pointerdown', event => {
      if (event.button !== 0 || !event.isPrimary || !authenticated() || !this.config?.stt.enabled) return;
      this.held = true; this.suppressClick = false; pet.setPointerCapture(event.pointerId);
      this.unlock();
      this.holdTimer = setTimeout(() => {
        this.suppressClick = true; this.run(() => this.listen());
      }, 280);
    });
    const release = () => { clearTimeout(this.holdTimer); this.held = false; this.endInput(); };
    pet.addEventListener('pointerup', release);
    pet.addEventListener('pointercancel', () => { release(); this.stop(); });
    pet.addEventListener('lostpointercapture', release);
    pet.addEventListener('contextmenu', event => { if (this.held || this.suppressClick) event.preventDefault(); });
    window.addEventListener('blur', () => this.stop());
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.stop(); });
    this.renderMute();
  }
  async run(task) { try { await task(); } catch (error) { if (error.name !== 'AbortError') this.report(error.message || 'Speech failed.'); } }
  async refresh() { this.config = await this.api('/speech'); this.render(); this.watch(); }
  watch() {
    clearTimeout(this.poll);
    if (this.authenticated() && Object.values(this.config || {}).some(engine => engine.loading)) {
      this.poll = setTimeout(() => this.run(() => this.refresh()), 1200);
    }
  }
  renderMute() {
    const mute = this.$('mute'); mute.textContent = this.muted ? '🔇' : '🔊';
    mute.title = this.muted ? 'Unmute Jarvis' : 'Mute Jarvis';
    mute.setAttribute('aria-label', mute.title); mute.setAttribute('aria-pressed', String(this.muted));
    if (this.config) this.$('speech-test').disabled = this.muted || !this.config.tts.enabled || !this.config.tts.loaded;
  }
  render() {
    for (const kind of ['stt','tts']) {
      const config = this.config[kind];
      this.$(`${kind}-enabled`).checked = config.enabled;
      this.$(`${kind}-model`).replaceChildren(...config.models.map(model => new Option(model.label, model.id, false, model.id === config.model)));
      this.$(`${kind}-status`).textContent = config.error || (config.loading ? 'Downloading / loading model…' : config.loaded ? `Loaded · ${config.models.find(m => m.id === config.loaded)?.label}` : 'Unloaded · no model memory in use');
      this.$(`${kind}-fields`).disabled = config.loading || config.busy;
      this.$(`${kind}-load`).disabled = !config.enabled || config.loading || config.busy || !!config.loaded;
      this.$(`${kind}-unload`).disabled = !config.loaded || config.loading || config.busy;
    }
    this.$('speech-test').disabled = !this.config.tts.loaded || !this.config.tts.enabled || this.muted;
    this.$('speech-context').textContent = window.isSecureContext ? 'Hold the pet to talk. Release to send. Maximum 60 seconds.' : 'Microphone needs trusted HTTPS. Open the LAN HTTPS dashboard; HTTP still supports typed chat and voice playback.';
  }
  unlock() {
    try { this.context ||= new AudioContext(); this.context.resume().catch(() => {}); this.idleAudio(); }
    catch { /* report when speech is actually requested */ }
  }
  idleAudio() {
    clearTimeout(this.idleTimer);
    this.idleTimer = setTimeout(() => {
      if (!this.media && !this.held && !this.outputPreparing && !this.outputSocket && !this.sources.size) this.context?.suspend?.().catch(() => {});
    }, 1500);
    this.idleTimer?.unref?.();
  }
  async socket(kind) {
    const { ticket } = await this.api('/speech/ticket', { method: 'POST', body: JSON.stringify({ kind }) });
    const url = websocketEndpoint(this.endpoint(`/speech/stream/${kind}`), ticket);
    const ws = new WebSocket(url); ws.binaryType = 'arraybuffer';
    this.pendingSockets.add(ws);
    await new Promise((resolve, reject) => {
      const cleanup = () => { clearTimeout(timeout); this.pendingSockets.delete(ws); ws.onclose = null; };
      const timeout = setTimeout(() => { cleanup(); ws.close(); reject(new Error('Speech connection timed out.')); }, 10000);
      ws.onopen = () => { cleanup(); resolve(); };
      ws.onerror = () => { cleanup(); reject(new Error('Could not connect to speech.')); };
      ws.onclose = () => { cleanup(); reject(new DOMException('Speech cancelled', 'AbortError')); };
    });
    return ws;
  }
  async listen() {
    this.stopSpeaking();
    const epoch = ++this.epoch;
    if (!navigator.mediaDevices?.getUserMedia || !window.isSecureContext) throw new Error('Use the trusted HTTPS dashboard to enable your microphone.');
    await this.refresh();
    if (!this.held || epoch !== this.epoch) return;
    if (!this.config.stt.enabled || !this.config.stt.loaded) throw new Error('Load an enabled Vosk model in Settings → Speech first.');
    if (this.inputSocket) throw new Error('Finishing the previous recording.');
    const stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true }, video: false });
    if (!this.held || epoch !== this.epoch) { stream.getTracks().forEach(track => track.stop()); return; }
    this.media = stream;
    try {
      this.unlock(); await this.context.audioWorklet.addModule(new URL('capture-worklet.js', import.meta.url));
      if (!this.held || epoch !== this.epoch) { this.releaseMic(); return; }
      const ws = await this.socket('stt');
      if (!this.held || epoch !== this.epoch) { ws.close(); this.releaseMic(); return; }
      this.inputSocket = ws; this.ending = false; this.finals = []; this.partial = '';
      this.$('pet').classList.add('listening'); this.$('voice-status').hidden = false;
      this.$('voice-status').textContent = 'Listening…';
      ws.onmessage = event => {
        if (epoch !== this.epoch) return;
        const value = JSON.parse(event.data);
        if (value.type === 'ready') {
          if (!this.held) { ws.send('end'); return; }
          this.input = this.context.createMediaStreamSource(stream);
          this.capture = new AudioWorkletNode(this.context, 'jarvis-capture');
          this.capture.port.onmessage = event => {
            if (ws.readyState !== WebSocket.OPEN || !this.held) return;
            if (ws.bufferedAmount > 128000) { this.report('Speech connection is too slow. Try again.'); this.stop(); return; }
            ws.send(event.data);
          };
          // Worklet outputs silence; connecting it keeps capture processing alive.
          this.input.connect(this.capture).connect(this.context.destination);
        }
        if (value.type === 'final') { if (value.text) this.finals.push(value.text); this.partial = ''; }
        if (value.type === 'partial') this.partial = value.text;
        if (['partial','final'].includes(value.type)) this.$('voice-status').textContent = [...this.finals, this.partial].filter(Boolean).join(' ') || 'Listening…';
        if (value.type === 'error') { this.report(value.error); this.stop(); }
        if (value.type === 'done') {
          const text = this.finals.join(' ').trim();
          clearTimeout(this.finishTimer); this.ending = false; this.inputSocket = null; ws.close(); this.releaseMic();
          this.$('pet').classList.remove('listening');
          this.$('voice-status').textContent = text ? `Heard: ${text}` : 'No speech detected.';
          if (text) this.run(() => this.submit(text));
        }
      };
      ws.onclose = () => {
        if (this.inputSocket === ws) { this.inputSocket = null; this.releaseMic(); this.$('pet').classList.remove('listening'); clearTimeout(this.finishTimer); if (epoch === this.epoch) this.report('Speech connection closed before transcription finished.'); }
      };
      ws.onerror = () => { if (epoch === this.epoch) { this.report('Speech connection failed.'); this.stop(); } };
      this.limitTimer = setTimeout(() => { this.held = false; this.endInput(); }, 59000);
    } catch (error) { this.releaseMic(); throw error; }
  }
  releaseMic() {
    this.media?.getTracks().forEach(track => track.stop()); this.media = null;
    this.input?.disconnect(); this.capture?.disconnect(); this.capture?.port.close(); this.input = this.capture = null;
    clearTimeout(this.limitTimer);
    this.idleAudio();
  }
  endInput() {
    this.releaseMic(); this.$('pet').classList.remove('listening');
    if (this.inputSocket?.readyState === WebSocket.OPEN && !this.ending) {
      this.ending = true; this.inputSocket.send('end');
      this.finishTimer = setTimeout(() => { this.report('Transcription timed out.'); this.stop(); }, 15000);
    }
  }
  stopSpeaking() {
    this.outputEpoch = (this.outputEpoch || 0) + 1;
    this.outputSocket?.close(); this.outputSocket = null;
    for (const source of this.sources) { try { source.stop(); } catch {} }
    this.sources.clear(); this.$('pet').classList.remove('speaking');
    this.idleAudio();
  }
  stop() {
    ++this.epoch; this.held = false; this.ending = false;
    clearTimeout(this.holdTimer); clearTimeout(this.finishTimer);
    for (const socket of this.pendingSockets) socket.close(); this.pendingSockets.clear();
    this.releaseMic(); this.inputSocket?.close(); this.inputSocket = null;
    this.stopSpeaking(); this.$('pet').classList.remove('listening');
  }
  disconnect() { this.suspend(); this.config = null; }
  suspend() { this.stop(); clearTimeout(this.poll); clearTimeout(this.idleTimer); this.context?.suspend?.().catch(() => {}); }
  async speak(text) {
    if (this.muted || !this.authenticated()) return;
    this.stopSpeaking(); const epoch = this.outputEpoch;
    await this.refresh();
    if (this.muted || epoch !== this.outputEpoch || !this.config.tts.enabled || !this.config.tts.loaded) return;
    this.unlock();
    if (this.context?.state !== 'running') throw new Error('Tap the pet or unmute to allow audio playback.');
    text = spokenText(text); if (!text) return;
    let ws;
    this.outputPreparing = true;
    try { ws = await this.socket('tts'); } finally { this.outputPreparing = false; this.idleAudio(); }
    if (this.muted || epoch !== this.outputEpoch) { ws.close(); return; }
    this.outputSocket = ws; let rate = 22050, next = this.context.currentTime + 0.08;
    ws.onopen = null;
    ws.onmessage = event => {
      if (epoch !== this.outputEpoch || this.muted) return;
      if (typeof event.data === 'string') {
        const value = JSON.parse(event.data);
        if (value.type === 'audio') rate = value.sample_rate;
        if (value.type === 'error') { this.report(value.error); this.stopSpeaking(); }
        if (value.type === 'done') { this.outputSocket = null; ws.close(); this.idleAudio(); }
        return;
      }
      const pcm = new DataView(event.data), buffer = this.context.createBuffer(1, pcm.byteLength / 2, rate);
      const samples = buffer.getChannelData(0);
      for (let i = 0; i < samples.length; i++) samples[i] = pcm.getInt16(i * 2, true) / 32768;
      const source = this.context.createBufferSource(); source.buffer = buffer; source.connect(this.context.destination);
      next = Math.max(next, this.context.currentTime + 0.02);
      if (next - this.context.currentTime > 60) { this.stopSpeaking(); this.report('Voice playback limit reached.'); return; }
      this.sources.add(source); this.$('pet').classList.add('speaking');
      source.onended = () => { this.sources.delete(source); if (!this.sources.size) this.$('pet').classList.remove('speaking'); this.idleAudio(); };
      source.start(next); next += buffer.duration;
    };
    ws.onerror = () => { if (epoch === this.outputEpoch) { this.report('Voice playback connection failed.'); this.stopSpeaking(); } };
    ws.send(JSON.stringify({ text }));
  }
}
