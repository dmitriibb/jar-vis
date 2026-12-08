// "Hey Jarvis" on this device. Off unless switched on here: the choice is kept by this
// browser only, so saying the wake word never wakes every device in the home. While on,
// the microphone streams to the home speech server, which waits for the wake word and then
// recognizes one command (see services/speech/app.py, wake_stream). Nothing is stored.
export class WakeListener {
  constructor({ speech, storage, authenticated, submit }) {
    Object.assign(this, { speech, storage, authenticated, submit });
    this.enabled = storage.get() === 'true';
    this.generation = 0; this.backoff = 1000; this.paused = false;
    this.$ = id => document.getElementById(id);
    const box = this.$('wake-enabled');
    box.checked = this.enabled;
    // A change is a tap: the moment the browser lets the page start audio.
    box.onchange = () => { this.enabled = box.checked; storage.set(String(this.enabled)); this.update(); };
    document.addEventListener('visibilitychange', () => this.update());
    // Some browsers only start audio after a tap on the page: any tap will do.
    document.addEventListener('pointerdown', () => { if (this.context?.state === 'suspended') this.context.resume().then(() => this.update(), () => {}); }, true);
    this.show('off');
  }
  wanted() {
    return this.enabled && this.authenticated() && window.isSecureContext && !document.hidden && !!navigator.mediaDevices?.getUserMedia;
  }
  update() {
    if (!this.wanted()) { if (this.active) this.stop(); this.show(this.enabled ? 'idle' : 'off'); return; }
    if (!this.active) this.start();
    else if (!this.ws && !this.connecting && this.context?.state === 'running') this.connect();
  }
  async start() {
    const generation = ++this.generation; this.active = true;
    try {
      const media = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true }, video: false });
      if (generation !== this.generation) { media.getTracks().forEach(track => track.stop()); return; }
      this.media = media;
      const context = this.context = new AudioContext();
      await context.audioWorklet.addModule(new URL('capture-worklet.js', import.meta.url));
      if (generation !== this.generation) return;
      this.input = context.createMediaStreamSource(media);
      this.capture = new AudioWorkletNode(context, 'jarvis-capture');
      this.capture.port.onmessage = event => this.forward(event.data);
      // The capture node is silent; connecting it to the output keeps it running.
      this.input.connect(this.capture).connect(context.destination);
      context.onstatechange = () => this.update();
      await context.resume().catch(() => {});
      if (context.state !== 'running') { this.show('tap'); return; }
      this.connect();
    } catch (error) {
      if (generation !== this.generation) return;
      this.stop(); this.active = true;
      this.show('error', error.name === 'NotAllowedError' ? 'Allow the microphone for this site in the browser, then switch Hey Jarvis off and on.' : 'Could not open the microphone.');
      this.retry = setTimeout(() => { this.active = false; this.update(); }, 30000);
    }
  }
  async connect() {
    if (this.ws || this.connecting) return;
    const generation = this.generation; this.connecting = true; clearTimeout(this.retry);
    let ws;
    try { ws = await this.speech.socket('wake'); }
    catch { this.connecting = false; if (generation === this.generation) this.reconnect(); return; }
    this.connecting = false;
    if (generation !== this.generation || !this.active) { ws.close(); return; }
    this.ws = ws; this.ready = false; this.paused = false; this.renewing = false;
    ws.onmessage = event => {
      if (this.ws !== ws) return;
      const value = JSON.parse(event.data);
      if (value.type === 'ready') { this.ready = true; this.backoff = 1000; this.show('waiting'); }
      if (value.type === 'wake') { this.listening = true; this.finals = []; this.speech.stopSpeaking(); this.chime(); this.heard('Listening…'); }
      if (value.type === 'final') this.finals.push(value.text);
      if (['partial', 'final'].includes(value.type)) this.heard([...this.finals, value.type === 'partial' ? value.text : ''].filter(Boolean).join(' ') || 'Listening…');
      if (value.type === 'done') {
        this.listening = false; this.$('pet').classList.remove('listening');
        this.heard(value.text ? `Heard: ${value.text}` : 'No command heard.');
        if (value.text) this.speech.run(() => this.submit(value.text));
        this.show('waiting');
      }
      if (value.type === 'unavailable') this.heard(value.error);
      if (value.type === 'renew') this.renewing = true;
      if (value.type === 'error') this.show('error', value.error);
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null; this.ready = false;
      if (this.listening) { this.listening = false; this.$('pet').classList.remove('listening'); }
      if (this.renewing) this.connect(); else this.reconnect();
    };
    ws.onerror = () => ws.close();
  }
  reconnect() {
    if (!this.active) return;
    if (!this.error) this.show('reconnecting');
    clearTimeout(this.retry);
    this.retry = setTimeout(() => this.update(), this.backoff);
    this.backoff = Math.min(this.backoff * 2, 30000);
  }
  forward(frame) {
    const ws = this.ws;
    if (!ws || !this.ready || ws.readyState !== WebSocket.OPEN) return;
    if (ws.bufferedAmount > 128000) { ws.close(); return; }
    // Not while Jarvis talks (it would hear itself) or while the pet is held.
    const busy = this.speech.sources.size > 0 || !!this.speech.outputSocket || this.speech.held || !!this.speech.inputSocket;
    if (busy !== this.paused) { this.paused = busy; ws.send(busy ? 'pause' : 'resume'); }
    ws.send(frame);
  }
  chime() {
    const ctx = this.context, at = ctx.currentTime;
    for (const [offset, pitch] of [[0, 660], [0.12, 880]]) {
      const tone = ctx.createOscillator(), level = ctx.createGain();
      tone.frequency.value = pitch;
      level.gain.setValueAtTime(0.0001, at + offset);
      level.gain.exponentialRampToValueAtTime(0.15, at + offset + 0.02);
      level.gain.exponentialRampToValueAtTime(0.0001, at + offset + 0.11);
      tone.connect(level).connect(ctx.destination);
      tone.start(at + offset); tone.stop(at + offset + 0.12);
    }
  }
  heard(text) {
    this.$('pet').classList.toggle('listening', !!this.listening);
    const status = this.$('voice-status'); status.hidden = false; status.textContent = text;
  }
  stop() {
    ++this.generation; this.active = false; this.connecting = false; clearTimeout(this.retry);
    const ws = this.ws; this.ws = null; ws?.close();
    if (this.listening) { this.listening = false; this.$('pet').classList.remove('listening'); }
    this.media?.getTracks().forEach(track => track.stop());
    this.input?.disconnect(); this.capture?.disconnect(); this.capture?.port.close();
    this.context?.close().catch(() => {});
    this.media = this.input = this.capture = this.context = null;
  }
  show(state, error = '') {
    this.error = state === 'error' ? error : '';
    const text = { off: 'Off on this device.', idle: 'On for this device. Starts when Jarvis is connected and the page is visible.',
      tap: 'Tap the screen once to start listening.', waiting: 'Listening for “Hey Jarvis”.', reconnecting: 'Reconnecting…', error }[state];
    this.$('wake-status').textContent = text;
    const pet = this.$('pet');
    pet.classList.toggle('wake-ready', state === 'waiting');
    pet.classList.toggle('wake-paused', ['tap', 'reconnecting', 'error'].includes(state));
  }
}
