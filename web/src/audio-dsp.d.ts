export type SoundBoat = { id: number; x: number; y: number; speed: number; load: number; heave: number; water?: number };
/** Apparent wind in m/s, significant wave height in m, rain in mm/h, and how much of the sea is open. */
export type SoundState = { wind: number; waves: number; rain: number; water: number; boats: SoundBoat[]; shores: { x: number; y: number; strength: number }[] };
export function spatialGain(x: number, y: number): { gain: number; pan: number; cutoff: number };
export type ThunderSound = { x: number; y: number; strength: number; distance: number };
export type Layer = 'hull' | 'slap' | 'sail' | 'creak' | 'wind' | 'rain' | 'surf' | 'thunder' | 'impact';
/** Start sample and gain of each piece, from calm to lively. */
export type Grains = [at: number, gain: number][];
export const GRAIN: { hop: number; length: number; reach: number };
export class SeaSoundDSP {
  constructor(rate: number, seed?: number);
  layers: Record<Layer, number>;
  setRecordings(samples: Float32Array, index: Record<string, Grains>): void;
  /** The bow meets a wave, `speed` in m/s. */
  slap(speed: number, pan?: number): void;
  queueThunder(event: ThunderSound): void;
  resetThunder(): void;
  queueImpact(event: { x: number; y: number; strength: number }): void;
  resetEvents(): void;
  setState(state: SoundState, elapsedSeconds?: number): void;
  render(left: Float32Array, right: Float32Array): void;
}
