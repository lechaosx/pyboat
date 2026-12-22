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
