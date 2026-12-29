import { pointerVector, SteeringKeys, worldSteering } from "./steering";

const pointerRadiusPx = 64;

/**
 * The player's hands on the helm: the steering keys, and a drag of a finger or
 * the mouse from where it touches the sea. A wheel there shows the rudder.
 */
export class Helm {
  private readonly keys = new SteeringKeys();
  private readonly canvas: HTMLCanvasElement;
  private readonly element = document.createElement("div");
  private readonly wheel: SVGElement;
  private pointer: { id: number; vector: [number, number] } | undefined;

  /** `steers` tells whether a key or a pointer that goes down on `target` steers now. */
  constructor(canvas: HTMLCanvasElement, steers: (target: EventTarget | null) => boolean) {
    this.canvas = canvas;
    this.element.className = "pointer-helm";
    this.element.hidden = true;
    this.element.setAttribute("aria-hidden", "true");
    this.element.innerHTML = `<svg class="helm-wheel" viewBox="0 0 140 140">
    <defs>
      <linearGradient id="helm-wood" x2="1" y2="1"><stop stop-color="#f3c47a"/><stop offset=".45" stop-color="#aa652e"/><stop offset="1" stop-color="#633517"/></linearGradient>
      <radialGradient id="helm-brass"><stop stop-color="#ffe3a0"/><stop offset=".6" stop-color="#c99d50"/><stop offset="1" stop-color="#775326"/></radialGradient>
    </defs>
    <g stroke="#4c2a18" stroke-width="10" stroke-linecap="round">
      <path d="M70 12V128 M12 70H128 M29 29L111 111 M29 111L111 29"/>
    </g>
    <g stroke="url(#helm-wood)" stroke-width="7" stroke-linecap="round">
      <path d="M70 12V128 M12 70H128 M29 29L111 111 M29 111L111 29"/>
    </g>
    <circle cx="70" cy="70" r="42" fill="none" stroke="#4c2a18" stroke-width="15"/>
    <circle cx="70" cy="70" r="42" fill="none" stroke="url(#helm-wood)" stroke-width="11"/>
    <circle cx="70" cy="70" r="47" fill="none" stroke="#ddb566" stroke-width="1.5"/>
    <circle cx="70" cy="70" r="37" fill="none" stroke="#ddb566" stroke-width="1.5"/>
    <circle cx="70" cy="70" r="12" fill="url(#helm-brass)" stroke="#61401f" stroke-width="2"/>
    <circle cx="70" cy="70" r="4" fill="#835a2d"/>
    <path d="M67 10H73V22H67Z" fill="#f7d896"/>
  </svg><span class="helm-direction"></span>`;
    canvas.parentElement!.append(this.element);
    this.wheel = this.element.querySelector<SVGElement>(".helm-wheel")!;
    const direction = this.element.querySelector<HTMLElement>(".helm-direction")!;

    window.addEventListener("keydown", event => { if (steers(event.target) && this.keys.press(event)) event.preventDefault(); });
    window.addEventListener("keyup", event => { if (this.keys.release(event.code) && steers(event.target)) event.preventDefault(); });
    for (const type of ["blur", "resize"]) window.addEventListener(type, () => this.release());
    document.addEventListener("visibilitychange", () => this.release());
    let start = { x: 0, y: 0 };
    canvas.addEventListener("pointerdown", event => {
      if (!steers(event.target) || !event.isPrimary || event.button !== 0 || this.pointer) return;
      this.pointer = { id: event.pointerId, vector: [0, 0] };
      start = { x: event.clientX, y: event.clientY };
      canvas.setPointerCapture(event.pointerId);
      this.element.style.left = `${event.clientX}px`;
      this.element.style.top = `${event.clientY}px`;
      direction.style.transform = "translate(0, 0)";
      this.element.hidden = false;
      event.preventDefault();
    });
    canvas.addEventListener("pointermove", event => {
      if (this.pointer?.id !== event.pointerId) return;
      const [x, y] = this.pointer.vector = pointerVector(
        (event.clientX - start.x) / pointerRadiusPx,
        (event.clientY - start.y) / pointerRadiusPx,
      );
      direction.style.transform = `translate(${x * pointerRadiusPx}px, ${-y * pointerRadiusPx}px)`;
      event.preventDefault();
    });
    for (const type of ["pointerup", "pointercancel", "lostpointercapture"] as const) {
      canvas.addEventListener(type, event => { if (this.pointer?.id === event.pointerId) this.releasePointer(); });
    }
  }

  /** What the boat is told: ahead and to port by the keys, east and north by a drag and the gamepad's `stick`. */
  orders(stick?: readonly number[]): [forward: number, turn: number, east: number, north: number] {
    return [this.keys.axis("KeyW", "KeyS"), this.keys.axis("KeyA", "KeyD"), ...worldSteering(stick, this.pointer?.vector ?? [0, 0])];
  }

  /** Turns the wheel with the rudder, whose angle runs counterclockwise. */
  showRudder(angleRad: number): void {
    this.wheel.style.transform = `rotate(${-angleRad}rad)`;
  }

  /** Lets go of everything that is held. */
  release(): void {
    this.keys.clear();
    this.releasePointer();
  }

  releasePointer(): void {
    const id = this.pointer?.id;
    this.pointer = undefined;
    this.element.hidden = true;
    if (id === undefined || !this.canvas.hasPointerCapture(id)) return;
    try {
      this.canvas.releasePointerCapture(id);
    } catch (error) {
      // The browser can retire the pointer before clearing its capture state.
      if (!(error instanceof DOMException) || error.name !== "NotFoundError") throw error;
    }
  }
}
