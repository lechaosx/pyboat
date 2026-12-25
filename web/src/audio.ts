import workletUrl from './audio-worklet.js?worker&url';
import recordingsUrl from '../sounds/sea.opus?url';
import indexUrl from '../sounds/sea.json?url';
import type { Grains, SoundState } from './audio-dsp.js';

const storageKey = 'sound-settings';

export function decodeSoundScene(data: Float32Array): SoundState {
  const [wind = 0, waves = 0, rain = 0, water = 0, openWind = 0, leaves = 0, leavesPan = 0, crickets = 0, air = 0] = data;
  const state: SoundState = { wind, waves, rain, water, openWind, leaves, leavesPan, crickets, air, boats: [], shores: [], gulls: [] };
  for (let i = 0; i < 4; i++) {
    const start = 9 + i * 7;
    if (data[start]) state.boats.push({ id: data[start]!, x: data[start + 1]!, y: data[start + 2]!, speed: data[start + 3]!, load: data[start + 4]!, heave: data[start + 5]!, water: data[start + 6]! });
    const shore = 37 + i * 3;
    if (data[shore + 2]) state.shores.push({ x: data[shore]!, y: data[shore + 1]!, strength: data[shore + 2]! });
  }
  // They follow the thunder and the impacts.
  for (let i = 52 + 4 * (data[50] ?? 0) + 3 * (data[51] ?? 0); i < data.length; i += 3) state.gulls.push({ x: data[i]!, y: data[i + 1]!, height: data[i + 2]! });
  return state;
}

export class SailingAudio {
  playbackEpoch = 0;
  private wasRunning = false;
  private context: AudioContext | undefined;
  private processor: AudioWorkletNode | undefined;
  private master: GainNode | undefined;
  private starting: Promise<void> | undefined;
  private active = true;
  private nextUpdate = 0;
  private lastUpdate: number | undefined;
  private elapsedSeconds = 0.05;
  private volume = 0.6;
  private muted = false;
  private enabled = false;
  private loading = false;
  private settling: number | undefined;
  private readonly trouble: HTMLElement;
  readonly element = document.createElement('section');
  constructor() {
    this.element.className = 'sound-controls';
    this.element.innerHTML = `<h3>Sound</h3>
      <div class="setting">
        <label for="sound-volume">Volume</label><output for="sound-volume"></output>
        <input id="sound-volume" class="slider" type="range" min="0" max="1" step="0.05" />
      </div>
      <label class="switch"><input id="sound-mute" type="checkbox" /><span>Mute</span></label>
      <p class="hint" role="status" hidden></p>`;
    const volume = this.element.querySelector<HTMLInputElement>('#sound-volume')!, mute = this.element.querySelector<HTMLInputElement>('#sound-mute')!;
    this.trouble = this.element.querySelector('p')!;
    try {
      const saved: unknown = JSON.parse(localStorage.getItem(storageKey) ?? '{}');
      if (saved && typeof saved === 'object') {
        if ('volume' in saved && typeof saved.volume === 'number' && Number.isFinite(saved.volume)) this.volume = Math.min(1, Math.max(0, saved.volume));
        if ('muted' in saved && typeof saved.muted === 'boolean') this.muted = saved.muted;
      }
    } catch { /* Device storage is optional. */ }
    const showVolume = (): void => { volume.ariaValueText = this.element.querySelector('output')!.textContent = `${Math.round(this.volume * 100)}%`; };
    volume.value = String(this.volume); mute.checked = this.muted; showVolume();
    volume.addEventListener('input', () => { this.volume = Number(volume.value); showVolume(); this.changed(); });
    mute.addEventListener('change', () => { this.muted = mute.checked; this.changed(); });
    window.addEventListener('blur', () => this.syncPlayback());
    window.addEventListener('focus', () => this.syncPlayback());
    document.addEventListener('visibilitychange', () => this.syncPlayback());
  }
  private changed(): void {
    try { localStorage.setItem(storageKey, JSON.stringify({ volume: this.volume, muted: this.muted })); } catch { /* Changes still apply this visit. */ }
    this.syncPlayback(); void this.start();
  }
  /** Browsers allow sound only from a press, so every press calls this until it has worked. */
  async start(): Promise<void> {
    if (this.starting || this.muted) return this.starting;
    if (this.enabled) { this.syncPlayback(); return; }
    this.starting = this.initialize();
    await this.starting; this.starting = undefined;
  }
  private async initialize(): Promise<void> {
    try {
      // A sea can lag a little, and a longer buffer keeps slow phones from stuttering. The recordings are
      // cut at 48 kHz.
      const context = new AudioContext({ latencyHint: 'playback', sampleRate: 48000 }); this.context = context;
      context.addEventListener('statechange', () => { if (context.state === 'running') this.tell(''); });
      // Inside the press, so before anything is awaited. It never settles where the browser doesn't
      // count the press, and a later one tries again.
      context.resume().catch(() => {});
      await context.audioWorklet.addModule(workletUrl);
      this.processor = new AudioWorkletNode(context, 'sailing-sea', { numberOfInputs: 0, numberOfOutputs: 1, outputChannelCount: [2] });
      this.master = context.createGain(); this.master.gain.value = 0;
      this.processor.connect(this.master); this.master.connect(context.destination);
      this.enabled = true; this.tell('');
      this.syncPlayback();
    } catch (error) {
      await this.context?.close().catch(() => {}); this.context = undefined;
      this.tell(`Sound could not start. The next press tries again. ${String(error)}`);
    }
  }
  private tell(trouble: string): void {
    this.trouble.textContent = trouble; this.trouble.hidden = !trouble;
  }
  setActive(active: boolean): void {
    if (this.active === active) return;
    this.active = active; this.syncPlayback();
  }
  /** Water, rain, surf, leaves and gulls. They wait until the game can be played, and the rest sounds without them. */
  private async loadRecordings(context: AudioContext, processor: AudioWorkletNode): Promise<void> {
    this.loading = true;
    try {
      const download = async (url: string): Promise<Response> => {
        const response = await fetch(url, { priority: 'low' });
        if (!response.ok) throw new Error(`${response.status} for ${url}`);
        return response;
      };
      const [sound, grains] = await Promise.all([
        download(recordingsUrl).then(response => response.arrayBuffer()),
        download(indexUrl).then(response => response.json() as Promise<Record<string, Grains>>),
      ]).catch((error: unknown) => {
        // Not sooner, or every key held down would ask a troubled server again.
        window.setTimeout(() => { this.loading = false; this.syncPlayback(); }, 30_000);
        throw error;
      });
      // A browser that can't decode them now never will, so nothing below tries again.
      const decoded = await context.decodeAudioData(sound);
      // Copied a little per frame: all 28 MB at once would hold up the picture.
      const samples = new Float32Array(decoded.length), share = 1 << 18;
      for (let at = 0; at < samples.length; at += share) {
        await new Promise(requestAnimationFrame);
        decoded.copyFromChannel(samples.subarray(at, at + share), 0, at);
      }
      processor.port.postMessage({ recordings: { samples, index: grains } }, [samples.buffer]);
    } catch (error) { console.warn('The recorded sounds are missing.', error); }
  }
  private audible(): boolean {
    return this.active && !this.muted && this.volume > 0 && !document.hidden && document.hasFocus();
  }
  private syncPlayback(): void {
    const { context, master, processor } = this;
    if (!context || !master || !processor || !this.enabled) return;
    window.clearTimeout(this.settling);
    const audible = this.audible();
    if (audible && !this.loading) void this.loadRecordings(context, processor);
    // Swells up, so that the first press startles nobody, and goes out without a click.
    master.gain.setTargetAtTime(audible ? this.volume : 0, context.currentTime, audible && !this.wasRunning ? 0.6 : 0.03);
    if (audible) {
      context.resume().catch(() => {});
      // Not every browser counts a gamepad's button as a press.
      this.settling = window.setTimeout(() => { if (context.state !== 'running') this.tell('Your browser plays sound only after a click, a tap or a key press.'); }, 500);
      return;
    }
    this.wasRunning = false;
    this.settling = window.setTimeout(() => { this.tell(''); processor.port.postMessage({ resetEvents: true }); void context.suspend(); }, 180);
  }
  due(now: number): boolean {
    if (!this.enabled || !this.audible() || this.context?.state !== 'running' || now < this.nextUpdate) return false;
    if (!this.wasRunning) { this.playbackEpoch++; this.wasRunning = true; }
    this.elapsedSeconds = this.lastUpdate === undefined ? 0.05 : (now - this.lastUpdate) / 1000;
    this.lastUpdate = now; this.nextUpdate = now + 50; return true;
  }
  update(scene: Float32Array): void {
    const thunder = [];
    let offset = 52;
    for (let n = 0; n < (scene[50] ?? 0); n++, offset += 4) thunder.push({ x: scene[offset]!, y: scene[offset+1]!, strength: scene[offset+2]!, distance: scene[offset+3]! });
    const impacts = [];
    for (let n = 0; n < (scene[51] ?? 0); n++, offset += 3) impacts.push({ x: scene[offset]!, y: scene[offset+1]!, strength: scene[offset+2]! });
    this.processor?.port.postMessage({ state: decodeSoundScene(scene), elapsedSeconds: this.elapsedSeconds, resetThunder: Boolean(scene[49]), thunder, impacts });
  }
}
