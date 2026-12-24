import test from 'node:test';
import assert from 'node:assert/strict';
import { GRAIN, SeaSoundDSP, spatialGain, type Grains, type Layer, type SoundBoat, type SoundState } from '../src/audio-dsp.js';

const calm: SoundState = { wind: 0, waves: 0, rain: 0, water: 1, boats: [], shores: [] };
const boat = (values: Partial<SoundBoat> = {}): SoundBoat => ({ id: 1, x: 0, y: 0, speed: 0, load: 0, heave: 0, water: 1, ...values });
const drawing = 0.8, loose = 0;
const energy = (samples: Float32Array): number => samples.reduce((sum, x) => sum + x * x, 0);

/** Noise in place of the recordings. */
function recorded(dsp: SeaSoundDSP): SeaSoundDSP {
  const samples = new Float32Array(GRAIN.reach * 12).map((_, i) => Math.sin(i * i * 0.37) * 0.1);
  const grains: Grains = Array.from({ length: 11 }, (_, i) => [i * GRAIN.reach, 10]);
  dsp.setRecordings(samples, { hull: grains, lap: grains, sand: grains, rain: grains, deck: grains });
  return dsp;
}
function only(...names: Layer[]): SeaSoundDSP {
  const dsp = recorded(new SeaSoundDSP(48000, 7));
  for (const name of Object.keys(dsp.layers) as Layer[]) dsp.layers[name] = names.includes(name) ? 1 : 0;
  return dsp;
}
function play(dsp: SeaSoundDSP, seconds: number): [Float32Array, Float32Array] {
  const blocks = Math.ceil(seconds * 48000 / 128), left = new Float32Array(blocks * 128), right = new Float32Array(blocks * 128);
  dsp.render(left, right);
  return [left, right];
}
function heard(layer: Layer, state: Partial<SoundState>, seconds = 4): [left: number, right: number] {
  const dsp = only(layer);
  dsp.setState({ ...calm, ...state });
  const [left, right] = play(dsp, seconds);
  return [energy(left), energy(right)];
}

test('local sound falls with distance and preserves left/right', () => {
  const near = spatialGain(2, 0), far = spatialGain(40, 0);
  assert.ok(near.gain > far.gain);
  assert.equal(spatialGain(-2, 0).pan, -near.pan);
  assert.equal(spatialGain(0, 0).pan, 0);
  assert.ok(far.cutoff < near.cutoff);
});
test('a storm with everything at once stays finite and within range, before and after the recordings load', () => {
  const dsp = new SeaSoundDSP(48000, 42);
  const storm: SoundState = { wind: 28, waves: 6, rain: 80, water: 1, boats: [boat({ speed: 5, load: loose }), boat({ id: 2, x: 6, speed: 5 })], shores: [{ x: -15, y: 5, strength: 1 }] };
  for (const part of [0, 1, 2]) {
    if (part === 1) recorded(dsp);
    dsp.setState(part === 2 ? calm : storm);
    dsp.queueThunder({ x: 300, y: 0, strength: 1, distance: 1200 });
    dsp.queueImpact({ x: 1, y: 0, strength: 1 });
    dsp.slap(2);
    for (const samples of play(dsp, 3)) {
      assert.ok(samples.every(x => Number.isFinite(x) && Math.abs(x) <= 1));
      assert.ok(energy(samples) > 0);
    }
  }
});
test('an uninitialized scene stays silent', () => {
  for (const samples of play(recorded(new SeaSoundDSP(48000, 7)), 1)) assert.ok(samples.every(x => x === 0));
});
test('a loose sail is much louder than one that draws', () => {
  const [flapping] = heard('sail', { wind: 9, boats: [boat({ load: loose })] }), [quiet] = heard('sail', { wind: 9, boats: [boat({ load: drawing })] });
  assert.ok(flapping > 30 * quiet, `${flapping} and ${quiet}`);
});
test('water along the hull grows with speed and is missing on land and in ice', () => {
  const at = (speed: number, water = 1): number => heard('hull', { boats: [boat({ speed, water })] })[0];
  assert.ok(at(0) > 0 && at(4) > 2 * at(2));
  assert.equal(at(3, 0), 0);
});
test('the sea laps quietly where there is no boat', () => {
  const [sea] = heard('hull', {}), [sailing] = heard('hull', { boats: [boat({ speed: 3 })] });
  assert.ok(sea > 0 && sailing > 5 * sea, `${sea} and ${sailing}`);
  assert.equal(heard('hull', { water: 0 })[0], 0);
});
test('another boat is heard from its side, also from land', () => {
  const [left, right] = heard('hull', { water: 0, boats: [boat({ water: 0 }), boat({ id: 2, x: 6, speed: 3 })] });
  assert.ok(right > left && left > 0);
});
test('the order of the boats changes nothing', () => {
  const boats = [boat(), boat({ id: 2, x: -3, speed: 3 }), boat({ id: 3, x: 4, speed: 3 })];
  assert.deepEqual(heard('hull', { boats }), heard('hull', { boats: [...boats].reverse() }));
});
test('surf comes from the side of the shore', () => {
  const [left, right] = heard('surf', { shores: [{ x: -30, y: 5, strength: 0.6 }] }, 12);
  assert.ok(left > 2 * right && left > 0, `${left} and ${right}`);
});
test('a joint creaks when the load on it changes, not while it holds', () => {
  const dsp = only('creak'), at = (load: number): number => { dsp.setState({ ...calm, wind: 9, boats: [boat({ load })] }); return energy(play(dsp, 2)[0]); };
  assert.equal(at(0.2), 0); assert.ok(at(0.9) > 0);
});
test('thunder comes from its side and stops when cancelled', () => {
  const dsp = only('thunder');
  dsp.queueThunder({ x: 3000, y: 0, strength: 1, distance: 3600 });
  const [left, right] = play(dsp, 3);
  assert.ok(energy(right) > energy(left) && energy(left) > 0);
  dsp.resetThunder(); play(dsp, 1);
  assert.ok(play(dsp, 1).every(samples => energy(samples) < 1e-12));
});
test('hull impacts preserve distance and stereo, and stop on suspension', () => {
  const impact = (x: number): [number, number] => {
    const dsp = only('impact');
    dsp.queueImpact({ x, y: 0, strength: 0.3 });
    const [left, right] = play(dsp, 0.02), result: [number, number] = [energy(left), energy(right)];
    dsp.resetEvents(); play(dsp, 1);
    assert.ok(play(dsp, 1).every(samples => energy(samples) < 1e-12));
    return result;
  };
  const near = impact(4), far = impact(80);
  assert.ok(near[1] > near[0]);
  assert.ok(near[1] > far[1] && far[1] > 0);
});
