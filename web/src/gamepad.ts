import { withDeadZone } from "./steering";

// The buttons of the browsers' standard gamepad, by their names on an Xbox pad.
const buttons = { accept: 0, back: 1, finish: 3, previous: 4, next: 5, menu: 9, up: 12, down: 13, left: 14, right: 15 } as const;
export type Press = keyof typeof buttons;
const directions = ["up", "down", "left", "right"] as const;
export type Direction = typeof directions[number];
const isDirection = (press: Press): press is Direction => (directions as readonly Press[]).includes(press);

// Far enough out that neither a drift nor a brush of the stick moves the focus,
// whatever dead zone is set.
const stickOut = .5;
const firstRepeatMs = 450;
const repeatMs = 110;

/** The gamepad in use while the player is with this page. */
export function firstGamepad(): Gamepad | null {
  if (!document.hasFocus() || document.hidden) return null;
  return [...navigator.getGamepads()].find(gamepad => gamepad?.connected && gamepad.axes.length >= 2) ?? null;
}

/** The left stick's push, without its dead zone. */
export function leftStick(deadZone: number): [number, number] {
  const gamepad = firstGamepad();
  return gamepad ? withDeadZone(gamepad.axes, deadZone) : [0, 0];
}

/** Turns a gamepad's state into presses, which a held direction repeats. */
export class GamepadPresses {
  private held = new Set<Press>();
  private repeatAtMs = Infinity;
  private place: HTMLElement | undefined;
  /** How near the middle a stick has come that is still to be let go. */
  private nearest: number | undefined;

  /**
   * Whether the stick may act in this panel, or at the helm without one. A stick
   * that is out while the place changes has to be let go first, at the helm into
   * its dead zone.
   */
  stickActs(pad: Gamepad | null, place: HTMLElement | undefined, deadZone: number): boolean {
    const [x = 0, y = 0] = pad?.axes ?? [];
    const length = Math.hypot(x, y);
    if (place !== this.place) this.nearest = length;
    this.place = place;
    // A worn stick can rest outside its dead zone, so a new push counts too.
    if (this.nearest === undefined || length <= (place ? stickOut : deadZone) || length > this.nearest + .2) this.nearest = undefined;
    else this.nearest = Math.min(this.nearest, length);
    return this.nearest === undefined;
  }

  read(pad: Gamepad | null, timeMs: number, withStick: boolean): Press[] {
    const now = new Set<Press>();
    for (const [press, index] of Object.entries(buttons) as [Press, number][]) if (pad?.buttons[index]?.pressed) now.add(press);
    const [x = 0, y = 0] = withStick && pad ? pad.axes : [];
    if (Math.hypot(x, y) > stickOut) now.add(Math.abs(x) > Math.abs(y) ? x > 0 ? "right" : "left" : y > 0 ? "down" : "up");
    const presses = [...now].filter(press => !this.held.has(press));
    const turned = presses.some(isDirection), directed = [...now].filter(isDirection);
    if (turned) this.repeatAtMs = timeMs + firstRepeatMs;
    else if (timeMs >= this.repeatAtMs) {
      this.repeatAtMs = timeMs + repeatMs;
      presses.push(...directed);
    }
    if (!directed.length) this.repeatAtMs = Infinity;
    this.held = now;
    return presses;
  }
}

function focusable(panel: HTMLElement): HTMLElement[] {
  return [...panel.querySelectorAll<HTMLElement>("button, input, select, summary, a[href]")].filter(control =>
    control.checkVisibility() && !control.matches(":disabled")
    // As with Tab, a row of choices is one stop.
    && !(control instanceof HTMLInputElement && control.type === "radio" && !control.checked && panel.querySelector(`input[type=radio][name="${control.name}"]:checked`)));
}

/** Changes a list, a slider or a row of choices as its arrow keys do. */
function change(control: Element | null, step: 1 | -1): boolean {
  if (control instanceof HTMLSelectElement) {
    const options = [...control.options].filter(option => !option.disabled && !option.hidden);
    const next = options[options.findIndex(option => option.selected) + step];
    if (next) control.value = next.value;
  } else if (control instanceof HTMLInputElement && control.type === "radio") {
    const choices = [...control.closest("form, fieldset, section")!.querySelectorAll<HTMLInputElement>(`input[type=radio][name="${control.name}"]:enabled`)];
    const next = choices[choices.indexOf(control) + step];
    next?.focus();
    next?.click();
    return true;
  } else if (control instanceof HTMLInputElement && (control.type === "range" || control.type === "number")) {
    const next = control.valueAsNumber + step * (Number(control.step) || 1);
    control.valueAsNumber = control.min ? Math.max(Number(control.min), next) : next;
  } else return false;
  for (const type of ["input", "change"]) control.dispatchEvent(new Event(type, { bubbles: true }));
  return true;
}

/** Moves the focus through a panel's controls, or changes the one that has it. */
export function direct(panel: HTMLElement, direction: Direction): void {
  const step = direction === "right" || direction === "down" ? 1 : -1;
  if ((direction === "left" || direction === "right") && change(document.activeElement, step)) return;
  const controls = focusable(panel);
  const at = controls.indexOf(document.activeElement as HTMLElement);
  controls.at(at < 0 ? 0 : (at + step) % controls.length)?.focus();
}

/** Presses the control that has the focus, and says whether there was one. */
export function press(panel: HTMLElement): boolean {
  const control = document.activeElement;
  if (!(control instanceof HTMLElement) || !focusable(panel).includes(control)) return false;
  if (control instanceof HTMLSelectElement) {
    const before = control.value;
    change(control, 1);
    if (control.value === before) {
      control.selectedIndex = -1;
      change(control, 1);
    }
  } else control.click();
  return true;
}
