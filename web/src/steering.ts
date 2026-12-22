export function pointerVector(dx: number, dy: number): [number, number] {
  const scale = Math.max(1, Math.hypot(dx, dy));
  return [dx / scale, dy === 0 ? 0 : -dy / scale];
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
