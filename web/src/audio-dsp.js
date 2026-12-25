// The sound of sailing, made on the audio thread. The page sends a few physical
// numbers some 20 times a second and single events; the turbulence, bubbles
// and flapping between them are made here, so a stalled page only holds the
// last state.
//
// Events (drops, slaps, snaps) are added once into a ring buffer that plays
// out later. Textures are recordings cut into pieces, or noise in bands whose
// loudness wanders as in recordings, because the ear knows a texture by its
// bands' envelopes (McDermott & Simoncelli 2011, Neuron 71, 926).

const TAU = 2 * Math.PI, BLOCK = 128, HALF = BLOCK / 2, RING = 1 << 17, MASK = RING - 1;
const clamp = (x, low = 0, high = 1) => Math.min(high, Math.max(low, x));
const smoothstep = (from, to, x) => { const t = clamp((x - from) / (to - from)); return t * t * (3 - 2 * t); };

// The 8 m near field bounds finite sources; the low-pass supplies a distance
// cue rather than calibrated atmospheric absorption.
export function spatialGain(x, y) {
  const distance = Math.hypot(x, y);
  return { gain: 1 / Math.sqrt(1 + (distance / 8) ** 2), pan: x / Math.max(4, distance), cutoff: 12000 / (1 + distance / 35) };
}
// Equal-power gains for a place from -1 (left) to 1 (right).
function ears(pan, gain) {
  const angle = (clamp(pan, -1, 1) + 1) * Math.PI / 4;
  return [Math.cos(angle) * gain, Math.sin(angle) * gain];
}

// Within 0.1 % of tanh up to 1, and cheaper.
function bend(x) { const square = x * x; return clamp(x * (15 + square) / (15 + 6 * square), -1, 1); }

class Random {
  constructor(seed) { this.state = seed >>> 0 || 1; }
  uniform() {
    let x = this.state; x ^= x << 13; x ^= x >>> 17; x ^= x << 5; this.state = x >>> 0;
    return this.state / 4294967296;
  }
  normal() { return Math.sqrt(-2 * Math.log(this.uniform() + 1e-12)) * Math.cos(TAU * this.uniform()); }
  /** Seconds until the next of events that come `rate` times a second. */
  wait(rate) { return -Math.log(this.uniform() + 1e-12) / rate; }
}

/**
 * A broad band of noise, different in each ear, whose loudness wanders. It
 * holds little above 5 kHz, so half the rate is enough.
 */
class Band {
  constructor(rate, hz, q, random) {
    this.rate = rate; this.random = random; this.tune(hz, q);
    this.memory = new Float64Array(6); this.gain = 0; this.slow = 0; this.middle = 0; this.fast = 0;
  }
  tune(hz, q) {
    this.g = Math.tan(Math.PI * Math.min(hz, this.rate * 0.45) / this.rate);
    this.k = 1 / q; this.a = 1 / (1 + this.g * (this.g + this.k));
  }
  // Log-normal wander in three ranges of speed, around 0.3, 3 and 20 Hz.
  wander(dt, slow, middle, fast) {
    const { random } = this;
    this.slow += -this.slow * dt * 2 + slow * Math.sqrt(4 * dt) * random.normal();
    this.middle += -this.middle * dt * 18 + middle * Math.sqrt(36 * dt) * random.normal();
    this.fast += -this.fast * dt * 120 + fast * Math.sqrt(Math.min(1, 240 * dt)) * random.normal();
    return Math.exp(this.slow + this.middle + this.fast - 0.5 * (slow * slow + middle * middle + fast * fast));
  }
  add(left, right, noiseLeft, noiseRight, gain, panLeft = 1, panRight = 1) {
    if (this.gain < 1e-7 && gain < 1e-7) { this.gain = gain; return; }
    const { g, k, a, memory } = this, smooth = 1 - Math.exp(-4 * g), step = (gain - this.gain) / HALF;
    let level = this.gain, [bandL, lowL, bandR, lowR, softL, softR] = memory;
    for (let i = 0; i < HALF; i++) {
      level += step;
      let high = (noiseLeft[i] - (k + g) * bandL - lowL) * a, band = g * high + bandL; bandL = g * high + band;
      let low = g * band + lowL; lowL = g * band + low; softL += (band * k - softL) * smooth; left[i] += softL * level * panLeft;
      high = (noiseRight[i] - (k + g) * bandR - lowR) * a; band = g * high + bandR; bandR = g * high + band;
      low = g * band + lowR; lowR = g * band + low; softR += (band * k - softR) * smooth; right[i] += softR * level * panRight;
    }
    memory[0] = bandL; memory[1] = lowL; memory[2] = bandR; memory[3] = lowR; memory[4] = softL; memory[5] = softR; this.gain = gain;
  }
}

/** A narrow band of noise at the full rate, the same in both ears. */
class Whistle extends Band {
  add(left, right, noise, gain) {
    if (this.gain < 1e-7 && gain < 1e-7) { this.gain = gain; return; }
    const { g, k, a, memory } = this, step = (gain - this.gain) / BLOCK;
    let level = this.gain, [wide, low] = memory;
    for (let i = 0; i < BLOCK; i++) {
      level += step;
      const high = (noise[i] - (k + g) * wide - low) * a, band = g * high + wide; wide = g * high + band;
      const below = g * band + low; low = g * band + below; const out = band * k * level; left[i] += out; right[i] += out;
    }
    memory[0] = wide; memory[1] = low; this.gain = gain;
  }
}

// Blocks after which no wood here is heard any more: twice the longest ring.
const RUNG_OUT = 100;

/** Resonances of a wooden thing, fed by whatever strikes or rubs it. */
class Wood {
  constructor(rate, modes) {
    this.modes = modes.map(([hz, seconds, gain]) => {
      const decay = Math.exp(-6.91 / (seconds * rate));
      return { a: 2 * decay * Math.cos(TAU * hz / rate), b: -decay * decay, c: gain * (1 - decay) * 2, y1: 0, y2: 0 };
    });
    this.input = new Float32Array(RING); this.block = new Float32Array(BLOCK); this.quiet = Infinity; this.x1 = 0; this.x2 = 0;
  }
  stop() { this.input.fill(0); for (const mode of this.modes) mode.y1 = mode.y2 = 0; this.quiet = Infinity; }
  add(at, left, right, gainLeft, gainRight) {
    const { input, block } = this; let any = false;
    for (let i = 0; i < BLOCK; i++) { const p = (at + i) & MASK; block[i] = input[p]; input[p] = 0; any ||= block[i] !== 0; }
    this.quiet = any ? 0 : this.quiet + 1;
    if (this.quiet > RUNG_OUT) return;
    for (const mode of this.modes) {
      const { a, b, c } = mode; let { y1, y2 } = mode, { x1, x2 } = this;
      for (let i = 0; i < BLOCK; i++) {
        const x = block[i], y = c * (x - x2) + a * y1 + b * y2; x2 = x1; x1 = x; y2 = y1; y1 = y;
        left[i] += y * gainLeft; right[i] += y * gainRight;
      }
      mode.y1 = Math.abs(y1) < 1e-20 ? 0 : y1; mode.y2 = y2;
    }
    this.x1 = block[BLOCK - 1]; this.x2 = block[BLOCK - 2];
  }
}

// Pieces of 0.26 s overlap by half. `reach` is how far one may read, with its
// random shift and speed.
const HOP = 6144, LENGTH = 2 * HOP;
export const GRAIN = { hop: HOP, length: LENGTH, reach: Math.ceil(LENGTH * 1.07 + HOP * 0.3) };
const FADE = new Float32Array(LENGTH + 1).map((_, i) => Math.sin(Math.PI * i / LENGTH));

/**
 * A texture from a recording: always the piece whose liveliness fits, but none
 * used shortly before (concatenative synthesis, Schwarz 2006). Two streams
 * from one mono recording make it wide; one, panned, is a source somewhere.
 */
class Texture {
  constructor(random, streams = 2) {
    this.random = random; this.left = 0; this.right = 0;
    this.streams = Array.from({ length: streams }, () => ({ wait: random.uniform() * HOP, pieces: [] }));
  }
  add(recording, left, right, gainLeft, gainRight, lively) {
    const { random, left: fromLeft, right: fromRight } = this;
    this.left = gainLeft; this.right = gainRight;
    // At least 27 dB under a calm sea.
    if (Math.max(fromLeft, fromRight, gainLeft, gainRight) < 1e-4) { for (const stream of this.streams) stream.pieces.length = 0; return; }
    this.streams.forEach((stream, index) => {
      if ((stream.wait -= BLOCK) <= 0) {
        stream.wait += HOP;
        stream.pieces = stream.pieces.filter(piece => piece.age < LENGTH);
        stream.pieces.push(this.pick(recording, lively));
      }
      for (const piece of stream.pieces) {
        if (this.streams.length === 1 || index === 0) this.mix(piece, left, fromLeft, gainLeft);
        if (this.streams.length === 1 || index === 1) this.mix(piece, right, fromRight, gainRight);
        piece.age += BLOCK;
      }
    });
  }
  pick({ samples, grains, used }, lively) {
    const { random } = this; let n, tries = 0;
    do n = Math.floor(clamp(lively + (0.22 + tries * 0.02) * (random.uniform() - 0.5), 0, 0.999) * grains.length);
    while (used.includes(n) && tries++ < 40);
    used.push(n); if (used.length > grains.length / 3) used.shift();
    const [at, gain] = grains[n];
    return { samples, at: at + random.uniform() * HOP * 0.3, gain, age: 0, speed: 0.94 + 0.12 * random.uniform() };
  }
  mix({ samples, at, gain, age, speed }, out, from, to) {
    const count = Math.min(BLOCK, LENGTH - age), step = (to - from) * gain / BLOCK;
    let place = at + age * speed, level = from * gain;
    for (let i = 0; i < count; i++) {
      const n = place | 0, x = samples[n];
      out[i] += (x + (samples[n + 1] - x) * (place - n)) * FADE[age + i] * level; place += speed; level += step;
    }
  }
}

// Drops at least `least` mm wide that reach a square metre each second at
// `rate` mm/h, and their widths: Marshall & Palmer 1948, falling as fast as
// Atlas et al. 1973 measured.
function rainDrops(rate, least) {
  const slope = 4.1 * rate ** -0.21, table = []; let sum = 0;
  for (let width = least; width < 6; width += 0.05) {
    sum += 8000 * Math.exp(-slope * width) * (9.65 - 10.3 * Math.exp(-0.6 * width)) * 0.05; table.push([width, sum]);
  }
  return { perSquareMetre: sum, width: u => table.find(entry => entry[1] >= u * sum)?.[0] ?? 6 };
}

const CALM = { wind: 0, waves: 0, rain: 0, speed: 0, water: 0, attack: 1, load: 0, hoisted: 0, washLeft: 0, washRight: 0, openWind: 0, leaves: 0, leavesPan: 0, crickets: 0, air: 0 };

export class SeaSoundDSP {
  constructor(rate, seed = 1234567) {
    this.rate = rate; this.dt = BLOCK / rate; this.position = 0;
    const random = this.random = new Random(seed), band = (hz, q) => new Band(rate / 2, hz, q, random);
    this.layers = { hull: 1, slap: 1, sail: 1, creak: 1, wind: 1, rain: 1, surf: 1, thunder: 1, impact: 1, leaves: 1, gulls: 1, crickets: 1 };
    this.drift = Object.fromEntries(Object.keys(this.layers).map((name, i) => [name, { level: 1.6 * random.normal(), seconds: 41 + 9 * i }]));
    this.ring = [new Float32Array(RING), new Float32Array(RING)];
    this.noise = [new Float32Array(HALF), new Float32Array(HALF)]; this.whistling = new Float32Array(BLOCK);
    // What the bands add up to, and its last value in the block before.
    this.bands = [new Float32Array(HALF), new Float32Array(HALF)]; this.bandsBefore = [0, 0];
    this.recordings = {};
    this.hullWater = new Texture(random); this.laps = new Texture(random); this.wash = new Texture(random, 1);
    this.rainOnSea = new Texture(random); this.rainOnDeck = new Texture(random);
    this.windBands = [90, 180, 360, 720, 1440].map(hz => band(hz, 0.8));
    // Wires and ropes of 3 to 6 mm.
    this.wires = [0.0032, 0.004, 0.0055].map(width => ({ width, band: new Whistle(rate, 400, 26, random), drift: 0 }));
    this.leech = band(260, 0.7); this.rustle = band(1300, 0.8);
    this.coast = [-0.75, 0, 0.75].map(pan => ({ pan, ears: ears(pan, 1.4), water: new Texture(random, 1), thump: band(150, 0.7) }));
    // Hull planks and the air under a small foredeck; estimated, not measured.
    this.planks = new Wood(rate, [[118, 0.13, 0.5], [173, 0.12, 0.8], [248, 0.1, 1], [352, 0.08, 0.9], [505, 0.06, 0.7], [716, 0.045, 0.5]]);
    // Two joints that creak: a wooden one and a rope drawn round a block.
    this.joints = [
      { modes: [[238, 0.1, 0.8], [415, 0.09, 1], [633, 0.07, 0.9], [1010, 0.06, 0.7], [1480, 0.045, 0.5], [2230, 0.035, 0.3], [3350, 0.025, 0.15]], rate: 34, rasp: 0.15, pan: -0.12, level: 1, share: 0.6 },
      { modes: [[310, 0.035, 0.5], [720, 0.03, 0.8], [1240, 0.028, 1], [1950, 0.022, 0.8], [2900, 0.016, 0.5], [4300, 0.012, 0.25]], rate: 85, rasp: 0.5, pan: 0.15, level: 0.45, share: 1 },
    ].map(joint => ({ ...joint, wood: new Wood(rate, joint.modes), held: undefined, next: 0.3 }));
    this.foliage = new Texture(random); this.shore = { leaves: 0, leavesPan: 0, crickets: 0 };
    this.crickets = Array.from({ length: 5 }, () => ({ hz: 4100 + 500 * random.uniform(), pace: 0.9 + 0.25 * random.uniform(), wait: random.uniform(), pan: 0.8 * (random.uniform() - 0.5), near: 0.3 + 0.7 * random.uniform() }));
    this.now = { ...CALM }; this.from = { ...CALM }; this.target = undefined; this.blend = 1; this.glide = 0.05;
    this.lowLeft = 0; this.lowRight = 0; this.loudness = 0; this.limit = 1;
    this.resetEvents();
  }

  setRecordings(samples, index) {
    for (const [name, grains] of Object.entries(index)) this.recordings[name] = { samples, grains, used: [] };
  }

  resetThunder() { this.storms = []; }
  /** Stops everything that is still sounding from single events. */
  resetEvents() {
    this.resetThunder(); this.long = []; this.breakers = []; this.cries = []; for (const part of this.ring) part.fill(0);
    this.planks.stop(); for (const joint of this.joints) { joint.wood.stop(); joint.held = undefined; }
    this.boat = undefined; this.climb = [0, 0]; this.surge = 0; this.chop = 0; this.slapWait = 0; this.chopWait = 1; this.surfWait = [];
    this.flap = 0; this.flapSide = 1; this.snapWait = 0; this.drawing = 1;
  }

  /** The scene as it is now; it glides there over the time since the last one. */
  setState(state, elapsedSeconds = 0.05) {
    const own = state.boats.find(boat => Math.hypot(boat.x, boat.y) < 0.01), next = { ...CALM, wind: state.wind, waves: state.waves, rain: state.rain, water: state.water, openWind: state.openWind, leaves: state.leaves, leavesPan: state.leavesPan, crickets: state.crickets, air: state.air };
    let left = 0, right = 0;
    for (const boat of state.boats) {
      if (boat === own) continue;
      const { gain, pan } = spatialGain(boat.x, boat.y), [l, r] = ears(pan, gain * (boat.water ?? 1) * (0.1 + washOf(boat.speed)));
      left += l * l; right += r * r;
    }
    next.washLeft = Math.sqrt(left); next.washRight = Math.sqrt(right);
    if (own) {
      const across = 5 * own.load / Math.sqrt(Math.max(1e-6, 1 - own.load ** 2));
      next.speed = own.speed; next.water = own.water ?? 1; next.hoisted = 1;
      next.attack = Math.asin(clamp(across / Math.max(state.wind, 0.01), -1, 1));
      // Force on a flat plate of 4.5 m² across the wind, in units of 300 N.
      next.load = 0.0184 * state.wind * across;
      if (this.boat?.id === own.id) this.meetWave((own.heave - this.boat.heave) / Math.max(elapsedSeconds, 0.01), next, elapsedSeconds);
    }
    this.boat = own && { id: own.id, heave: own.heave };
    this.shores = state.shores; this.gulls = state.gulls;
    // A cry stays with its bird, the one within 5 m of where it was a moment
    // ago, and ends in its last place once that bird has left.
    for (const cry of this.cries) {
      const from = gull => Math.hypot(gull.x - cry.gull.x, gull.y - cry.gull.y);
      cry.gull = this.gulls.filter(gull => from(gull) < 5).sort((a, b) => from(a) - from(b))[0] ?? cry.gull;
    }
    this.from = { ...(this.target ? this.now : next) }; this.target = next; this.blend = 0; this.glide = clamp(elapsedSeconds, 0.02, 0.5);
    this.wanderLayers(this.glide);
  }
  // Compromise: the water's rise under the boat stands in for its rise at the
  // bow over what the hull follows, so long swell slaps a little too.
  meetWave(climb, next, elapsed) {
    const [older, last] = this.climb;
    this.surge += (clamp(climb / 0.9, -1, 1.5) - this.surge) * Math.min(1, elapsed * 7);
    this.chop += (Math.abs(climb) - this.chop) * Math.min(1, elapsed / 4);
    this.slapWait -= elapsed;
    if (last > older && last > climb && last > 0.15 && this.slapWait < 0 && next.water > 0) {
      this.slap(0.5 * last + 0.12 * next.speed); this.slapWait = 0.6;
    }
    this.climb = [last, climb];
  }

  /* ---- single events ---- */

  /** A decaying sine; `rise` is how much its pitch climbs meanwhile. */
  sine(hz, decay, amplitude, pan, delay = 0, attack = 0, rise = 0) {
    const { rate } = this; if (hz > rate * 0.4) return;
    const [gainLeft, gainRight] = ears(pan, amplitude), shrink = Math.exp(-decay / rate), angle = TAU * hz / rate, turn = angle * rise * decay / rate;
    const voice = {
      left: Math.min(RING - 8192, Math.ceil(5 / decay * rate)), gainLeft, gainRight, up: attack ? 1 - Math.exp(-1 / (attack * rate)) : 1, envelope: 0,
      turn, cos: Math.cos(turn), sin: Math.sin(turn), stepX: Math.cos(angle) * shrink, stepY: Math.sin(angle) * shrink, x: 1, y: 0,
    };
    let wait = Math.floor(delay * rate);
    if (voice.left < 1024) this.swing(voice, ...this.ring, this.position + wait, voice.left);
    // A slap's dozens of bubbles would otherwise all be made in one block.
    else this.long.push((l, r) => { const from = Math.min(BLOCK, wait); wait -= from; this.swing(voice, l, r, from, BLOCK - from); return voice.left > 0; });
  }
  swing(voice, left, right, at, count) {
    const { gainLeft, gainRight, up, turn, cos, sin } = voice; count = Math.min(count, voice.left); voice.left -= count;
    let { envelope, stepX, stepY, x, y } = voice;
    for (let i = 0; i < count; i++, at++) {
      envelope += (1 - envelope) * up; left[at & MASK] += y * gainLeft * envelope; right[at & MASK] += y * gainRight * envelope;
      const nextX = x * stepX - y * stepY; y = x * stepY + y * stepX; x = nextX;
      if (turn) { const s = stepX * cos - stepY * sin; stepY = stepX * sin + stepY * cos; stepX = s; }
    }
    Object.assign(voice, { envelope, stepX, stepY, x, y });
  }
  /** A bubble of `radius` m rings (Minnaert 1933) and dies away (van den Doel 2005). */
  bubble(radius, amplitude, pan, delay, rise = 0) { this.sine(3.26 / radius, 0.13 / radius + 0.0072 * radius ** -1.5, amplitude, pan, delay, 0, rise); }
  /** Noise between `low` and `high` Hz, in both ears or `into` a wooden thing. */
  burst(low, high, attack, decay, amplitude, pan, delay = 0, into = undefined) {
    const { rate } = this, [gainLeft, gainRight] = into ? [amplitude, 0] : ears(pan, amplitude), start = Math.floor(delay * rate);
    const voice = {
      left: Math.ceil((attack * 2 + decay * 5) * rate), high: 1 - Math.exp(-TAU * high / rate), low: 1 - Math.exp(-TAU * low / rate),
      up: 1 - Math.exp(-1 / (attack * rate)), down: Math.exp(-1 / (decay * rate)), gainLeft, gainRight, memory: new Float64Array([0, 0, 0, 0, 0, 0, 0, 1]),
    };
    if (into) this.rush(voice, into.input, undefined, this.position + start, MASK, voice.left);
    else if (voice.left < 6000) this.rush(voice, this.ring[0], this.ring[1], this.position + start, MASK, voice.left);
    // A long one is made block by block, or a single block would have to make a second of sound.
    else { let wait = start; this.long.push((l, r) => { if ((wait -= BLOCK) < 0) this.rush(voice, l, r, 0, BLOCK - 1, BLOCK); return voice.left > 0; }); }
  }
  rush(voice, left, right, at, mask, count) {
    const { high, low, up, down, gainLeft, gainRight, memory } = voice; count = Math.min(count, voice.left); voice.left -= count;
    let [l0, l1, l2, r0, r1, r2, rise, fall] = memory, x = this.random.state;
    for (let i = 0; i < count; i++, at++) {
      rise += (1 - rise) * up; fall *= down; const envelope = rise * fall, p = at & mask;
      x ^= x << 13; x ^= x >>> 17; x ^= x << 5; l0 += (x / 2147483648 - l0) * high; l1 += (l0 - l1) * high; l2 += (l1 - l2) * low;
      left[p] += (l1 - l2) * envelope * gainLeft;
      if (!right) continue;
      x ^= x << 13; x ^= x >>> 17; x ^= x << 5; r0 += (x / 2147483648 - r0) * high; r1 += (r0 - r1) * high; r2 += (r1 - r2) * low;
      right[p] += (r1 - r2) * envelope * gainRight;
    }
    memory.set([l0, l1, l2, r0, r1, r2, rise, fall]); this.random.state = x >>> 0 || 1;
  }

  /** The bow meets a wave at `speed` m/s: planks thud, water spreads, caught air bubbles up. */
  slap(speed, pan = 0) {
    const { random } = this, hard = clamp(speed / 0.8) ** 1.2 * this.gain('slap'), soft = 0.006 + 0.014 * random.uniform();
    if (!hard) return;
    this.burst(60, 700, soft * 0.6, 0.012 + 0.01 * random.uniform(), 2 * hard, 0, 0, this.planks);
    this.burst(180, 700 + 1800 * hard, soft * 1.5, 0.06 + 0.12 * hard, 0.9 * hard, pan);
    this.burst(200, 900, 0.05, 0.12 + 0.1 * hard, 0.7 * hard, -pan, 0.06 + 0.08 * random.uniform());
    this.burst(800, 5500, 0.07, 0.14 + 0.2 * hard, 0.34 * hard, pan * 0.6, 0.03);
    const count = 6 + 40 * hard, size = 0.0022 + 0.0045 * random.uniform();
    for (let i = 0; i < count; i++) {
      const radius = clamp(size * Math.exp(0.55 * random.normal()), 0.0006, 0.016), amplitude = 0.16 * hard ** 0.7 * random.uniform() ** 2.2;
      this.bubble(radius, amplitude, pan + 0.5 * (random.uniform() - 0.5), 0.05 + 0.3 * random.uniform() * random.uniform(), random.uniform() < 0.4 ? 0.12 : 0);
    }
  }
  queueImpact({ x, y, strength }) {
    const { gain, pan, cutoff } = spatialGain(x, y), hard = gain * strength * this.gain('impact'); if (!hard) return;
    const thud = ears(pan, 1);
    this.burst(50, Math.min(900, cutoff), 0.005, 0.03, 4 * hard, 0, 0, this.planks); this.planksAt = thud;
    this.burst(90, Math.min(1500, cutoff), 0.005, 0.05, 1.4 * hard, pan); this.burst(500, Math.min(4500, cutoff), 0.002, 0.02, 0.45 * hard, pan, 0.004);
  }
  /** A joint gives way by `amount` (0 to 1) as the load on it changes. */
  creak(joint, amount) {
    const { random, rate } = this, { input } = joint.wood, length = 0.12 + 0.5 * amount * (0.6 + random.uniform());
    const first = joint.rate * (0.8 + 0.7 * random.uniform()), last = first * (random.uniform() < 0.6 ? 1.5 + random.uniform() : 0.55);
    let time = 0.002, stick = 1;
    while (time < length) {
      const hz = first * (last / first) ** (time / length), envelope = Math.sin(Math.PI * Math.min(1, time / length * 1.15 + 0.04)) ** 0.6;
      stick += (random.uniform() - 0.5) * 0.8 + (1 - stick) * 0.3;
      const strength = joint.level * amount ** 0.8 * envelope * clamp(stick, 0.15, 1.8) * 0.9, at = this.position + Math.floor(time * rate);
      // Each slip is a tiny knock with a scrape after it.
      const knock = 6 + Math.floor(10 * random.uniform());
      for (let i = 0; i < knock; i++) input[(at + i) & MASK] += strength * Math.sin(Math.PI * i / knock);
      for (let i = 0; i < rate / hz / 2; i++) input[(at + knock + i) & MASK] += strength * joint.rasp * 0.25 * (random.uniform() * 2 - 1) * Math.exp(-i / 60);
      time += (1 + 0.22 * random.normal()) / hz;
    }
  }
  /**
   * Lightning is a crooked line of kilometres, heard piece by piece: its
   * loudness over time is how much of it lies at each distance (Ribner & Roy
   * 1982). The page sends it when its first sound arrives.
   */
  queueThunder({ x, y, strength, distance }) {
    const { random } = this, near = Math.max(1, Math.hypot(x, y)), base = Math.sqrt(Math.max(0, distance ** 2 - near ** 2)), parts = new Float32Array(500);
    let east = 0, north = 0, turnEast = 0, turnNorth = 0;
    // The stroke between cloud and sea, then weaker branches sideways inside the cloud.
    for (let i = 0; i < 420; i++) {
      const inside = i > 80, step = inside ? 45 : 9;
      turnEast = turnEast * 0.93 + 0.3 * random.normal(); turnNorth = turnNorth * 0.93 + 0.3 * random.normal(); east += turnEast * step; north += turnNorth * step;
      const away = Math.hypot(x + east, y + north, (base + 2500) * (inside ? 1 : i / 80)), at = Math.max(0, (away - near + 700) / 340 / 0.05);
      for (let j = 0; j < 12 && at + j < 500; j++) parts[Math.floor(at + j)] += (inside ? 0.35 : 1) * Math.exp(-j / 4) * (0.4 + random.uniform()) / (away + 400);
    }
    // Compromise: thunder near by drowns the sea and cracks like a shot. Here
    // it swells over a quarter of a second to about the loudness of a loose
    // sail, so that it doesn't startle.
    const loud = parts.subarray(Math.max(0, parts.findIndex(part => part > 0))), cutoff = 110 + 1000 * Math.exp(-near / 2500), most = Math.max(...loud);
    let swell = 0; for (let i = 0; i < loud.length; i++) { swell += (loud[i] / most - swell) * 0.2; loud[i] = 2.6 * strength * swell / (1 + distance / 1000); }
    this.storms.push({
      time: 0, parts: loud, ears: ears(x / near * 0.6, 1.4),
      bands: [70, 140, 280, 560, 1120].map(hz => ({ tilt: 1 / (1 + (hz / cutoff) ** 2), band: new Band(this.rate / 2, hz, 0.8, random) })),
    });
  }

  /* ---- what goes on all the time ---- */

  gain(name) { return this.layers[name] * 10 ** (this.drift[name].level / 20); }
  // Every layer wanders by itself, over a minute or so, as the sliders of a
  // good noise machine do, so that a long sail never sounds the same.
  wanderLayers(dt) {
    for (const drift of Object.values(this.drift)) drift.level += -drift.level * dt / drift.seconds + 1.6 * Math.sqrt(2 * dt / drift.seconds) * this.random.normal();
  }

  hull(left, right) {
    const { random, now, recordings: { hull, lap } } = this, gain = this.gain('hull') * now.water, surge = clamp(1 + 0.25 * this.surge, 0.7, 1.4);
    // Compromise: in a fresh wind the simulated sea holds only waves longer
    // than the boat, so the chop that slaps the bow comes at random, as strong
    // as the steepness every wind sea reaches makes it (Phillips 1958).
    this.chopWait -= this.dt * (0.35 + 0.22 * now.speed) * smoothstep(4.5, 9, now.wind) * now.water * now.hoisted;
    if (this.chopWait < 0) { this.chopWait = random.wait(1); this.slap(0.2 * Math.sqrt(2 * random.wait(1)) + 0.1 * now.speed * random.uniform(), 0.5 * (random.uniform() - 0.5)); }
    if (!hull) return;
    // A still boat laps, as does the sea with nobody on it; one under way washes and hisses.
    const still = gain * 0.009 * clamp(0.25 + this.chop / 0.3) * (1 - smoothstep(0.5, 1.4, now.speed)) * surge;
    this.laps.add(lap, left, right, still, still, clamp(0.45 + 0.4 * this.surge));
    const flow = gain * 0.046 * washOf(now.speed) * surge ** 0.8;
    this.hullWater.add(hull, left, right, flow, flow, clamp(now.speed / 3.4) * 0.8 + 0.22 * clamp(surge - 0.7));
    const others = this.gain('hull') * 0.05;
    this.wash.add(hull, left, right, others * now.washLeft, others * now.washRight, 0.5);
  }
  sail() {
    const { random, now, dt } = this, gain = this.gain('sail') * now.hoisted, wind = now.wind;
    // Cloth is quiet once the wind meets it at an angle that fills it.
    const before = this.drawing; this.drawing += (smoothstep(0.05, 0.2, Math.abs(now.attack)) - before) * Math.min(1, dt * 9);
    const loose = 1 - this.drawing, press = (wind / 6) ** 2 / (1 + (wind / 14) ** 2);
    if (gain && before < 0.55 && this.drawing >= 0.55) {
      this.sine(58, 16, 0.34 * press * gain, 0, 0, 0.012); this.burst(90, 700, 0.02, 0.055, 0.55 * press * gain, 0); this.burst(700, 4200, 0.006, 0.03, 0.2 * press * gain, 0, 0.015);
    }
    // A loose sail waves like a flag, at about 0.8 of the wind's speed over its width of 1.4 m.
    const beat = 0.8 * wind / 1.4, swing = Math.abs(Math.sin(this.flap));
    this.flap += dt * Math.PI * beat * (1 + 0.5 * random.normal()); this.snapWait -= dt * loose;
    if (gain && this.snapWait <= 0 && loose > 0.08 && beat > 0.2) {
      this.snapWait = (0.45 + 0.55 * random.uniform() + 0.5 * random.uniform() ** 4) / beat;
      const hard = Math.exp(0.55 * random.normal()) * loose * press * gain, side = this.flapSide = -this.flapSide;
      this.sine(75 + 70 * random.uniform(), 38, 0.11 * hard, 0.1 * side, 0, 0.006);
      this.burst(110, 380 + 500 * random.uniform(), 0.012, 0.03 + 0.05 * random.uniform(), 3 * hard, 0.15 * side);
      this.burst(500, 2400, 0.004, 0.016 + 0.03 * random.uniform(), 0.45 * hard, 0.15 * side, 0.01);
      if (random.uniform() < 0.3) this.burst(1000, 6000, 0.0006, 0.007, 0.7 * hard, 0.2 * side, 0.012 * random.uniform());
    }
    const [noiseLeft, noiseRight] = this.noise, [left, right] = this.bands;
    this.leech.add(left, right, noiseRight, noiseLeft, gain * press * (0.02 + 0.3 * loose * (0.2 + swing)) * this.leech.wander(dt, 0.2, 0.4, 0.3));
    this.rustle.add(left, right, noiseLeft, noiseRight, gain * press * 0.035 * loose * (0.1 + swing ** 2) * this.rustle.wander(dt, 0.2, 0.5, 0.6));
    for (let many = gain && loose * wind * 9 * dt; many > random.uniform(); many--)
      this.burst(900, 5000, 0.0003, 0.0012 + 0.003 * random.uniform(), gain * press * 0.3 * random.uniform() ** 3 * (0.3 + swing), 0.4 * (random.uniform() - 0.5), dt * random.uniform());
  }
  creaks(left, right) {
    const { random, now } = this, gain = this.gain('creak');
    for (const joint of this.joints) {
      // Load builds up in a joint until it gives a little and holds again.
      const load = joint.share * now.load; joint.held ??= load;
      if (now.hoisted && Math.abs(load - joint.held) > joint.next) { this.creak(joint, clamp(Math.abs(load - joint.held) * 0.55 + 0.12)); joint.held = load; joint.next = 0.22 + 0.6 * random.uniform(); }
      joint.wood.add(this.position, left, right, gain * (1 - joint.pan), gain * (1 + joint.pan));
    }
  }
  wind(left, right) {
    const { now, dt, random, whistling, bands: [bandsLeft, bandsRight] } = this, wind = now.wind, [noiseLeft, noiseRight] = this.noise;
    // Flow past edges grows about with the cube of its speed; eased, because
    // ears and small speakers can't take 40 dB between a breeze and a storm.
    const level = this.gain('wind') * 0.19 * (wind / 8) ** 2.1 / (1 + (wind / 16) ** 1.4), tilt = [1.6, 1.1, 0.7, 0.33, 0.12];
    this.windBands.forEach((band, i) => band.add(bandsLeft, bandsRight, noiseRight, noiseLeft, wind && level * tilt[i] * (wind / 8) ** (0.25 * (i - 2)) * band.wander(dt, 0.28, 0.16, 0.05)));
    // Eddies leave a wire 0.2 U / width times a second (Strouhal 1878).
    const singing = smoothstep(5, 17, wind) * (wind / 12) ** 2;
    if (singing) { let x = random.state; for (let i = 0; i < BLOCK; i++) { x ^= x << 13; x ^= x >>> 17; x ^= x << 5; whistling[i] = x / 2147483648; } random.state = x >>> 0 || 1; }
    for (const wire of this.wires) {
      wire.drift += (-0.8 * wire.drift + 0.1 * random.normal()) * dt * 8; wire.band.tune(clamp(0.2 * wind * Math.exp(wire.drift) / wire.width, 60, 4000), 26);
      wire.band.add(left, right, whistling, this.gain('wind') * 0.05 * singing * wire.band.wander(dt, 0.5, 0.35, 0.1));
    }
  }
  rain(left, right) {
    const { now: { rain: rate }, random, dt, recordings } = this, wet = rate > 0.05, gain = wet ? this.gain('rain') : 0;
    if (recordings.rain) {
      const level = gain * 0.062 * (rate / 10) ** 0.6, heavy = wet ? clamp(0.2 + 0.28 * Math.log(rate)) : 0;
      this.rainOnSea.add(recordings.rain, left, right, level * 0.55, level * 0.55, heavy); this.rainOnDeck.add(recordings.deck, left, right, level * 0.38, level * 0.38, heavy);
    }
    if (!gain) return;
    if (!this.drops || Math.abs(this.drops.rate / rate - 1) > 0.05) this.drops = { rate, sea: rainDrops(rate, 2), deck: rainDrops(rate, 1) };
    // Single drops nearby, a fifth of them all; the recordings hold the rest.
    // Those over 2 mm trap a bubble in the sea (Medwin et al. 1992).
    for (let many = this.drops.sea.perSquareMetre * 1.2 * dt; many > random.uniform(); many--) {
      const width = this.drops.sea.width(random.uniform()), near = 0.25 + 0.75 * random.uniform();
      this.bubble(0.00045 * width * Math.exp(0.35 * random.normal()), gain * 0.03 * (width / 3) ** 2 * near * near * random.uniform(), 1.8 * (random.uniform() - 0.5), dt * random.uniform(), random.uniform() < 0.5 ? 0.15 : 0);
    }
    for (let many = this.drops.deck.perSquareMetre * 0.44 * dt; many > random.uniform(); many--) {
      const width = this.drops.deck.width(random.uniform()), hit = gain * 0.034 * (width / 2) ** 2.6, pan = random.uniform() - 0.5, delay = dt * random.uniform();
      this.sine(620 + 2300 * random.uniform() ** 1.5, 260 + 300 * random.uniform(), hit * 0.7, pan, delay); this.burst(900, 7000, 0.0002, 0.0012, hit * 1.2, pan, delay);
    }
  }
  surf(left, right) {
    const { recordings: { sand }, random, dt } = this, gain = this.gain('surf'); if (!sand) return;
    // Compromise: breakers come at random, in sets, as high as the waves off
    // the coast allow, instead of when a drawn crest arrives.
    this.sets = (this.sets ?? 0) + (-(this.sets ?? 0) * dt / 9 + 0.35 * Math.sqrt(2 * dt / 9) * random.normal());
    (this.shores ?? []).forEach((shore, i) => {
      this.surfWait[i] = (this.surfWait[i] ?? random.wait(0.4)) - dt; if (this.surfWait[i] > 0) return;
      this.surfWait[i] = 2 + 3 * random.uniform();
      const height = 0.7 * shore.strength * Math.exp(this.sets) * (0.4 + 0.7 * random.uniform());
      if (height > 0.08) this.breakers.push({ x: shore.x + 16 * (random.uniform() - 0.5), y: shore.y, height: Math.min(height, 2.5), long: 0.8 + 0.5 * random.uniform(), time: 0 });
    });
    const sums = this.coast.map(() => ({ thump: 0, water: 0 }));
    this.breakers = this.breakers.filter(wave => (wave.time += dt) < 9 * wave.long);
    for (const { x, y, height, long, time } of this.breakers) {
      const distance = Math.hypot(x, y, 4), near = 0.7 / (1 + distance / 14) ** 1.15, t = time / long;
      // It falls over, runs up the beach and drains back. Compromise: loudness
      // follows the height weakly, or a 2 m breaker would drown the boat.
      const loud = near * height ** 0.6, fall = t < 0.4 ? Math.sin(Math.PI * t / 0.8) ** 2 : Math.exp(-(t - 0.4) / (0.35 + 0.25 * height));
      const run = smoothstep(0.15, 0.9, t) * Math.exp(-Math.max(0, t - 0.9) / 0.95), drain = smoothstep(1.5, 3, t) * Math.exp(-Math.max(0, t - 3) / 1.3);
      this.coast.forEach(({ pan }, i) => {
        const share = Math.max(0, 1 - Math.abs(x / distance * 0.9 - pan) / 0.75);
        sums[i].thump += share * loud * fall * 0.5; sums[i].water += (share * loud * (0.7 * fall + 0.4 * run + 0.1 * drain)) ** 2;
      });
    }
    this.coast.forEach(({ ears: [panLeft, panRight], water, thump }, i) => {
      const level = Math.sqrt(sums[i].water);
      thump.add(...this.bands, this.noise[0], this.noise[1], gain * 0.8 * sums[i].thump * thump.wander(dt, 0.15, 0.3, 0.25), panLeft, panRight);
      water.add(sand, left, right, gain * 0.33 * level * panLeft, gain * 0.33 * level * panRight, clamp(0.15 + 1.1 * Math.sqrt(level * 3)));
    });
  }
  ashore(left, right) {
    const { random, now, dt, shore, recordings } = this;
    // The coast is looked up once a second, and a wood is not heard in steps.
    for (const name in shore) shore[name] += (now[name] - shore[name]) * dt / 1.5;
    // The rustle grows about with the square of the wind over the land, whose
    // lee the boat may lie in.
    const wind = now.openWind, rustle = this.gain('leaves') * 0.044 * shore.leaves * (wind / 7) ** 1.9 / (1 + (wind / 14) ** 1.2);
    if (recordings.leaves) this.foliage.add(recordings.leaves, left, right, rustle * (1 - 0.8 * shore.leavesPan), rustle * (1 + 0.8 * shore.leavesPan), clamp(wind / 13));
    // Compromise: five crickets stand for a whole shore's.
    const loud = 0.18 * shore.crickets; if (loud < 1e-4) return;
    for (const cricket of this.crickets) {
      if ((cricket.wait -= dt) > 0) continue;
      // Chirps a minute by the air's temperature (Dolbear 1897), which can fall
      // at once in another world while the last chirps fade.
      cricket.wait = 60 / (40 + 7 * Math.max(0, now.air - 10)) * cricket.pace * (1 + 0.12 * random.normal()) + (random.uniform() < 0.06 ? 3 + 5 * random.uniform() : 0);
      for (let i = 0; i < 4; i++) this.sine(cricket.hz * (1 - 0.006 * i), 250, this.gain('crickets') * loud * cricket.near * (0.6 + 0.13 * i), cricket.pan + 0.6 * shore.leavesPan, 0.034 * i, 0.004);
    }
  }
  /** One of the gulls about the view cries every 75 seconds on average, however many there are. */
  cry(left, right) {
    const { random, dt, recordings: { gull: calls } } = this; if (!calls) return;
    if (this.gulls.length && random.uniform() < dt / 75) {
      let n; do n = Math.floor(random.uniform() * calls.grains.length); while (calls.used.includes(n));
      calls.used.push(n); if (calls.used.length > calls.grains.length / 2) calls.used.shift();
      const [at, gain, length] = calls.grains[n];
      this.cries.push({ gull: this.gulls[Math.floor(random.uniform() * this.gulls.length)], at, end: at + length, gain: 0.055 * gain, speed: 0.95 + 0.1 * random.uniform(), low: 0, left: 0, right: 0 });
    }
    this.cries = this.cries.filter(cry => {
      // Compromise: as if from 20 m at least, so that a bird overhead startles nobody.
      const { gain, pan, cutoff } = spatialGain(cry.gull.x, Math.hypot(cry.gull.y, cry.gull.height, 20)), [toLeft, toRight] = ears(pan, gain * cry.gain * this.gain('gulls'));
      const smooth = 1 - Math.exp(-TAU * cutoff / this.rate), stepLeft = (toLeft - cry.left) / BLOCK, stepRight = (toRight - cry.right) / BLOCK, { samples } = calls;
      for (let i = 0; i < BLOCK && cry.at < cry.end; i++, cry.at += cry.speed) {
        const n = Math.floor(cry.at), x = samples[n] + (samples[n + 1] - samples[n]) * (cry.at - n);
        cry.low += (x - cry.low) * smooth; left[i] += cry.low * (cry.left += stepLeft); right[i] += cry.low * (cry.right += stepRight);
      }
      return cry.at < cry.end;
    });
  }
  thunder() {
    const { dt, noise: [noiseLeft, noiseRight], bands: [left, right] } = this, gain = this.gain('thunder');
    this.storms = this.storms.filter(storm => storm.time < storm.parts.length * 0.05);
    for (const storm of this.storms) {
      const at = storm.time / 0.05, n = Math.floor(at), here = storm.parts[n], loud = here + ((storm.parts[n + 1] ?? 0) - here) * (at - n);
      storm.bands.forEach(({ band, tilt }, i) => band.add(left, right, noiseLeft, i ? noiseRight : noiseLeft, gain * loud * tilt * band.wander(dt, 0.3, 0.5, 0.35), storm.ears[0], storm.ears[1]));
      storm.time += dt;
    }
  }

  render(left, right) {
    for (let at = 0; at < left.length; at += BLOCK) this.renderBlock(left.subarray(at, at + BLOCK), right.subarray(at, at + BLOCK));
  }
  renderBlock(left, right) {
    const { dt, now, from, target, noise: [noiseLeft, noiseRight], random } = this;
    left.fill(0); right.fill(0); for (const part of this.bands) part.fill(0);
    if (target && this.blend < 1) { this.blend = Math.min(1, this.blend + dt / this.glide); for (const name in target) now[name] = from[name] + (target[name] - from[name]) * this.blend; }
    let x = random.state;
    // Weaker by √2, as half the rate puts the same noise into half the spectrum.
    for (let i = 0; i < HALF; i++) {
      x ^= x << 13; x ^= x >>> 17; x ^= x << 5; noiseLeft[i] = x / 3037000500; x ^= x << 13; x ^= x >>> 17; x ^= x << 5; noiseRight[i] = x / 3037000500;
    }
    random.state = x >>> 0 || 1;
    if (target) { this.hull(left, right); this.sail(); this.creaks(left, right); this.wind(left, right); this.rain(left, right); this.surf(left, right); this.ashore(left, right); this.cry(left, right); }
    this.thunder(); this.long = this.long.filter(voice => voice(left, right));
    const [thudLeft, thudRight] = this.planksAt ?? [1, 0.92]; this.planks.add(this.position, left, right, thudLeft, thudRight);
    if (this.planks.quiet > RUNG_OUT) this.planksAt = undefined;
    this.bands.forEach((band, ear) => {
      const out = ear ? right : left; let before = this.bandsBefore[ear];
      for (let i = 0; i < HALF; i++) { const x = band[i]; out[2 * i] += (before + x) / 2; out[2 * i + 1] += x; before = x; }
      this.bandsBefore[ear] = before;
    });
    const [ringLeft, ringRight] = this.ring;
    for (let i = 0; i < BLOCK; i++) { const p = (this.position + i) & MASK; left[i] += ringLeft[p]; right[i] += ringRight[p]; ringLeft[p] = 0; ringRight[p] = 0; }
    this.position = (this.position + BLOCK) & MASK;
    this.mix(left, right);
  }
  mix(left, right) {
    const { dt } = this, high = 1 - Math.exp(-TAU * 40 / this.rate); let power = 0, peak = 0;
    for (let i = 0; i < BLOCK; i++) {
      left[i] -= this.lowLeft += (left[i] - this.lowLeft) * high; right[i] -= this.lowRight += (right[i] - this.lowRight) * high; power += left[i] ** 2 + right[i] ** 2;
    }
    // A slow hand on the fader, as in a film mix: above everyday loudness,
    // 10 dB more come out as 6 dB, over seconds, so gusts still swell.
    this.loudness += (power / (2 * BLOCK) - this.loudness) * dt / 5;
    const ride = 2 * Math.min(1, (this.loudness / 6e-4) ** -0.2);
    for (let i = 0; i < BLOCK; i++) { left[i] *= ride; right[i] *= ride; peak = Math.max(peak, Math.abs(left[i]), Math.abs(right[i])); }
    // Turns everything down for a moment instead of clipping.
    const wanted = peak > 0.5 ? (0.5 + 0.38 * Math.tanh((peak - 0.5) / 0.38)) / peak : 1, last = this.limit; this.limit = wanted < last ? wanted : last + (wanted - last) * dt * 5;
    for (let i = 0; i < BLOCK; i++) { const level = last + (this.limit - last) * Math.min(1, i / 32); left[i] = bend(left[i] * level); right[i] = bend(right[i] * level); }
  }
}
// The noise of broken water against the hull's speed: its power follows what
// the hull loses to it, eased at both ends so that slow boats stay audible.
function washOf(speed) { const v = Math.max(0, speed); return (v / 2) ** 1.6 / (1 + (v / 2.6) ** 1.6); }
