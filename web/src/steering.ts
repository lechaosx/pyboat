export function pointerVector(dx: number, dy: number): [number, number] {
  const scale = Math.max(1, Math.hypot(dx, dy));
  return [dx / scale, dy === 0 ? 0 : -dy / scale];
}

/**
 * The left stick without its dead zone: a circle, as in Microsoft's XInput
 * guide, with the travel beyond its edge rescaled to start from zero.
 */
export function withDeadZone([x = 0, y = 0]: readonly number[], deadZone: number): [number, number] {
  const length = Math.hypot(x, y);
  const scale = length > deadZone ? (length - deadZone) / (1 - deadZone) / length : 0;
  return [x * scale, y * scale];
}

/** The widest dead zone on offer: with more, half of the stick's travel is lost. */
export const widestDeadZone = .3;

// Between Unity's 12.5% and the 24% XInput suggests for Xbox sticks.
export const usualDeadZone = .15;
const deadZoneStorageKey = "stick-dead-zone";

/** The dead zone chosen on this device. */
export function savedDeadZone(): number {
  try {
    const saved = localStorage.getItem(deadZoneStorageKey);
    if (saved && Number.isFinite(Number(saved))) return Math.min(widestDeadZone, Math.max(0, Number(saved)));
  } catch { /* The default still works without storage. */ }
  return usualDeadZone;
}

export function saveDeadZone(deadZone: number): void {
  try { localStorage.setItem(deadZoneStorageKey, String(deadZone)); } catch { /* The choice still applies this visit. */ }
}

/** The dead zone for a stick that comes to rest this far from its middle. */
export function deadZoneAround(rest: number): number {
  // A stick that rests at 7% now may rest a little farther out next time.
  return Math.min(widestDeadZone, Math.ceil(Math.round((rest + .02) * 1000) / 10) / 100);
}

/**
 * Watches where a stick comes to rest when it is let go. A stick that springs
 * back stops in a different place each time, and the farthest one counts. A
 * thumb can also hold it still, so only the last few rests do.
 */
export class StickRests {
  private readonly rests: number[] = [];
  private at: readonly [number, number] = [0, 0];
  private sinceMs = Infinity;
  private counted = false;

  watch(timeMs: number, [x = 0, y = 0]: readonly number[]): void {
    if (this.sinceMs === Infinity || Math.hypot(x - this.at[0], y - this.at[1]) > .02) {
      this.at = [x, y];
      this.sinceMs = timeMs;
      this.counted = false;
    }
    const length = Math.hypot(x, y);
    // Farther out, somebody is holding it.
    if (this.counted || timeMs - this.sinceMs < 300 || length > widestDeadZone) return;
    this.counted = true;
    this.rests.push(length);
    if (this.rests.length > 5) this.rests.shift();
  }

  /** The farthest of the last five rests, from 0 in the middle to 1. */
  get farthest(): number | undefined {
    return this.rests.length ? Math.max(...this.rests) : undefined;
  }
}

export function worldSteering(
  gamepadAxes: readonly number[] | undefined,
  pointer: [number, number],
): [number, number] {
  return [pointer[0] + (gamepadAxes?.[0] ?? 0), pointer[1] - (gamepadAxes?.[1] ?? 0)];
}

const steeringKeys = new Set(["KeyW", "KeyS", "KeyA", "KeyD"]);

/** The steering keys held down. */
export class SteeringKeys {
  private readonly held = new Set<string>();

  /** Returns whether the press steers; with a modifier it belongs to the browser. */
  press({ code, metaKey, ctrlKey, altKey }: Pick<KeyboardEvent, "code" | "metaKey" | "ctrlKey" | "altKey">): boolean {
    // macOS doesn't report keys let go while Cmd is held.
    if (metaKey) this.clear();
    if (metaKey || ctrlKey || altKey || !steeringKeys.has(code)) return false;
    this.held.add(code);
    return true;
  }

  /** Returns whether the key was steering. */
  release(code: string): boolean {
    return this.held.delete(code);
  }

  clear(): void {
    this.held.clear();
  }

  axis(positive: string, negative: string): number {
    return Number(this.held.has(positive)) - Number(this.held.has(negative));
  }
}
