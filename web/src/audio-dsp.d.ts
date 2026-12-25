export type SoundBoat = { id: number; x: number; y: number; speed: number; load: number; heave: number; water?: number };
export type SoundState = {
  /** Apparent, and over the land around, in m/s. */
  wind: number; openWind: number;
  /** Significant height in m. */
  waves: number;
  /** In mm/h. */
  rain: number;
  /** How much of the sea is open. */
  water: number;
  /** How much of the surroundings is overgrown land, how far to the right (1) or left (-1), and how much of it chirps. */
  leaves: number; leavesPan: number; crickets: number;
  /** In °C. */
  air: number;
  boats: SoundBoat[]; shores: { x: number; y: number; strength: number }[]; gulls: { x: number; y: number; height: number }[];
};
export function spatialGain(x: number, y: number): { gain: number; pan: number; cutoff: number };
export type ThunderSound = { x: number; y: number; strength: number; distance: number };
export type Layer = 'hull' | 'slap' | 'sail' | 'creak' | 'wind' | 'rain' | 'surf' | 'thunder' | 'impact' | 'leaves' | 'gulls' | 'crickets';
/** Start sample and gain of each piece, from calm to lively, and the length of a cry. */
export type Grains = [at: number, gain: number, length?: number][];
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
