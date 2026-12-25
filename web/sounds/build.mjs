// node build.mjs FOLDER: makes sea.opus and sea.json from the recordings named in README.md.
import { execFileSync } from 'node:child_process';
import { readdirSync, writeFileSync } from 'node:fs';
import { GRAIN } from '../src/audio-dsp.js';

const folder = process.argv[2], rate = 48000, gap = rate / 5;
// Where the recording is steady, and the high-pass that takes away rumble and handling noise.
const cuts = [
  { name: 'hull', id: 360631, start: 6, seconds: 30, highPass: 70 },
  { name: 'lap', id: 851577, start: 6, seconds: 20, highPass: 180 },
  { name: 'sand', id: 470648, start: 200, seconds: 30, highPass: 90 },
  { name: 'rain', id: 572429, start: 60, seconds: 14, highPass: 300 },
  { name: 'deck', id: 849790, start: 10, seconds: 14, highPass: 200 },
  // The recorder whistles at 8.9 kHz. Pieces with a snap this many times as sharp as the rest of them
  // are left out, because the ear knows a snap again when its piece returns.
  { name: 'leaves', id: 848978, start: 107, seconds: 26, highPass: 350, sharpest: 6, filter: 'bandreject=f=8900:width_type=h:w=700,bandreject=f=8900:width_type=h:w=700' },
  // One flying past, and one on a roof. Each cry has its own start and length in the recording.
  { name: 'gull', id: 744592, start: 3.9, seconds: 7.9, highPass: 600, cries: [[3.95, 0.65], [4.67, 1.3], [6, 0.6], [6.62, 1.15], [7.83, 1.2], [9.06, 0.65], [9.73, 1.4], [11.15, 0.6]] },
  { name: 'gull', id: 538015, start: 0.1, seconds: 3.8, highPass: 600, cries: [[0.2, 1.55], [2.55, 1.32]] },
];
const ffmpeg = (args, input) => execFileSync('ffmpeg', ['-v', 'error', '-y', ...args], { input, maxBuffer: 1 << 28 });
const floats = bytes => new Float32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
const raw = ['-ac', '1', '-ar', String(rate), '-f', 'f32le'];

const parts = cuts.map(({ id, start, seconds, highPass, filter }) => {
  const file = readdirSync(folder).find(name => name.replace(/^fs/, '').startsWith(`${id}.`));
  if (!file) throw new Error(`Recording ${id} is not in ${folder}`);
  return floats(ffmpeg(['-ss', String(start), '-t', String(seconds), '-i', `${folder}/${file}`, '-af', `highpass=f=${highPass}:p=2,highpass=f=${highPass}:p=2${filter ? `,${filter}` : ''}`, ...raw, '-']));
});
const all = new Float32Array(parts.reduce((sum, part) => sum + part.length + gap, 0));
const starts = []; let end = 0;
for (const part of parts) { all.set(part, end); starts.push(end); end += part.length + gap; }
const out = `${import.meta.dirname}/sea.opus`;
ffmpeg([...raw, '-i', '-', '-c:a', 'libopus', '-b:a', '48k', '-map_metadata', '-1', '-fflags', '+bitexact', out], Buffer.from(all.buffer));

// Measured on what players will hear, after the compression.
const heard = floats(ffmpeg(['-i', out, ...raw, '-']));
const loudness = (from, length) => Math.sqrt(heard.subarray(from, from + length).reduce((sum, x) => sum + x * x, 0) / length);
const index = {};
cuts.forEach(({ name, start, cries, sharpest = Infinity }, n) => {
  if (cries) {
    (index[name] ??= []).push(...cries.map(([from, seconds]) => {
      const at = starts[n] + Math.round((from - start) * rate), length = Math.round(seconds * rate);
      return [at, Number((1 / loudness(at, length)).toPrecision(3)), length];
    }));
    return;
  }
  const grains = [], last = starts[n] + parts[n].length - GRAIN.reach;
  for (let at = starts[n]; at < last; at += GRAIN.hop / 2) {
    let energy = 1e-9, change = 1e-9, bends = 1e-9, bend = 0;
    for (let i = at; i < at + GRAIN.length; i++) { energy += heard[i] ** 2; change += (heard[i + 1] - heard[i]) ** 2; }
    for (let i = at + 1; i < at + GRAIN.reach; i++) { const x = heard[i + 1] - 2 * heard[i] + heard[i - 1]; bends += x * x; bend = Math.max(bend, Math.abs(x)); }
    if (bend > sharpest * Math.sqrt(bends / GRAIN.reach)) continue;
    grains.push({ at, rms: Math.sqrt(energy / GRAIN.length), lively: Math.log(energy) + 0.5 * Math.log(change) });
  }
  const mean = Math.sqrt(grains.reduce((sum, grain) => sum + grain.rms ** 2, 0) / grains.length);
  grains.sort((a, b) => a.lively - b.lively);
  // The game sets the loudness; a piece keeps a third of its own.
  index[name] = grains.map(({ at, rms }) => [at, Number(((mean / rms) ** 0.67 / mean).toPrecision(3))]);
});
writeFileSync(`${import.meta.dirname}/sea.json`, `${JSON.stringify(index)}\n`);
console.log(Object.entries(index).map(([name, grains]) => `${name}: ${grains.length} pieces`).join(', '));
