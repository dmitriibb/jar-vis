import { PCM16Resampler } from './speech-audio.js';
class Capture extends AudioWorkletProcessor {
  constructor() { super(); this.resampler = new PCM16Resampler(sampleRate); this.pending = []; }
  process(inputs) {
    const input = inputs[0]?.[0];
    if (input) {
      this.pending.push(...this.resampler.push(input));
      while (this.pending.length >= 640) {
        const frame = new ArrayBuffer(1280), view = new DataView(frame);
        this.pending.splice(0, 640).forEach((value, index) => view.setInt16(index * 2, value, true));
        this.port.postMessage(frame, [frame]);
      }
    }
    return true;
  }
}
registerProcessor('jarvis-capture', Capture);
