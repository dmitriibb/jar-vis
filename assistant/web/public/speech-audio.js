// Stateful linear resampling: retains fractional positions across worklet blocks.
export class PCM16Resampler {
  constructor(rate) { this.step = rate / 16000; this.position = 0; this.samples = []; }
  push(input) {
    this.samples.push(...input);
    const output = [];
    while (this.position + 1 < this.samples.length) {
      const index = Math.floor(this.position), part = this.position - index;
      const sample = this.samples[index] * (1 - part) + this.samples[index + 1] * part;
      output.push(Math.round(Math.max(-1, Math.min(1, sample)) * (sample < 0 ? 32768 : 32767)));
      this.position += this.step;
    }
    const consumed = Math.min(this.samples.length, Math.floor(this.position));
    this.samples.splice(0, consumed); this.position -= consumed;
    return output;
  }
}

export function spokenText(text) {
  return String(text || '').split(/\n\s*-{5,}\s*\n/)[0]
    .replace(/```[\s\S]*?```/g, '').replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/https?:\/\/\S+/g, '').replace(/[*#`_]/g, '')
    .trim().split(/\s+/).slice(0, 50).join(' ').slice(0, 1000);
}
