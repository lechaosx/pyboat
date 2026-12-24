// node build.mjs FOLDER: makes sea.opus and sea.json from the recordings named in README.md.
import { execFileSync } from 'node:child_process';
import { readdirSync, writeFileSync } from 'node:fs';
import { GRAIN } from '../src/audio-dsp.js';

const folder = process.argv[2], rate = 48000, gap = rate / 5;
// Where the recording is steady, and the high-pass that takes away rumble and handling noise.
const cuts = {
  hull: { id: 360631, start: 6, seconds: 30, highPass: 70 },
  lap: { id: 851577, start: 6, seconds: 20, highPass: 180 },
  sand: { id: 470648, start: 200, seconds: 30, highPass: 90 },
  rain: { id: 572429, start: 60, seconds: 14, highPass: 300 },
  deck: { id: 849790, start: 10, seconds: 14, highPass: 200 },
};
const ffmpeg = (args, input) => execFileSync('ffmpeg', ['-v', 'error', '-y', ...args], { input, maxBuffer: 1 << 28 });
const floats = bytes => new Float32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
const raw = ['-ac', '1', '-ar', String(rate), '-f', 'f32le'];

const parts = Object.values(cuts).map(({ id, start, seconds, highPass }) => {
  const file = readdirSync(folder).find(name => name.replace(/^fs/, '').startsWith(`${id}.`));
  if (!file) throw new Error(`Recording ${id} is not in ${folder}`);
  return floats(ffmpeg(['-ss', String(start), '-t', String(seconds), '-i', `${folder}/${file}`, '-af', `highpass=f=${highPass}:p=2,highpass=f=${highPass}:p=2`, ...raw, '-']));
});
const all = new Float32Array(parts.reduce((sum, part) => sum + part.length + gap, 0));
const starts = []; let end = 0;
for (const part of parts) { all.set(part, end); starts.push(end); end += part.length + gap; }
const out = `${import.meta.dirname}/sea.opus`;
ffmpeg([...raw, '-i', '-', '-c:a', 'libopus', '-b:a', '48k', '-map_metadata', '-1', '-fflags', '+bitexact', out], Buffer.from(all.buffer));

// Measured on what players will hear, after the compression.
const heard = floats(ffmpeg(['-i', out, ...raw, '-']));
const index = Object.fromEntries(Object.keys(cuts).map((name, n) => {
  const grains = [], last = starts[n] + parts[n].length - GRAIN.reach;
  for (let at = starts[n]; at < last; at += GRAIN.hop / 2) {
    let energy = 1e-9, change = 1e-9;
    for (let i = at; i < at + GRAIN.length; i++) { energy += heard[i] ** 2; change += (heard[i + 1] - heard[i]) ** 2; }
    grains.push({ at, rms: Math.sqrt(energy / GRAIN.length), lively: Math.log(energy) + 0.5 * Math.log(change) });
  }
  const mean = Math.sqrt(grains.reduce((sum, grain) => sum + grain.rms ** 2, 0) / grains.length);
  grains.sort((a, b) => a.lively - b.lively);
  // The game sets the loudness; a piece keeps a third of its own.
  return [name, grains.map(({ at, rms }) => [at, Number(((mean / rms) ** 0.67 / mean).toPrecision(3))])];
}));
writeFileSync(`${import.meta.dirname}/sea.json`, `${JSON.stringify(index)}\n`);
console.log(Object.entries(index).map(([name, grains]) => `${name}: ${grains.length} pieces`).join(', '));
