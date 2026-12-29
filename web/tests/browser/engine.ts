// Stands in for the WebAssembly engine, which needs a server and minutes to
// start here. A test sets what `window.engine` answers and reads its `calls`.
export class BrowserGame {
  state = "connecting";
  roster: [string, string][] = [];
  calls: string[] = [];
  /** When the last news came, for a test that lets them stop. */
  heardMs?: number;
  /** Called when the page asks who is at sea, which it does with every new state. */
  seen = (): void => {};

  constructor(private saved: string, readonly boatKey: string, readonly simpleOnly: boolean, private readonly slowPhone: boolean) {}

  static async create(_canvas: HTMLCanvasElement, graphics: string, boatKey: string, simpleOnly: boolean, slowPhone: boolean): Promise<BrowserGame> {
    await new Promise<void>((started) => { window.startEngine = started; });
    return window.engine = new BrowserGame(graphics, boatKey, simpleOnly, slowPhone);
  }

  session_state() { return this.state; }
  players() { this.seen(); return this.roster; }
  spectate(id: string) { this.calls.push(`spectate ${id}`); }
  join(name: string) { this.calls.push(`join ${name}`); this.state = "joining"; }
  leave_boat() { this.calls.push("leave"); this.state = "leaving"; }
  reconnect() { this.calls.push("reconnect"); delete this.run; this.state = "connecting"; }
  seek_boat() { this.calls.push("seek boat"); this.state = "connecting"; }
  forget_boat(key: string) { this.calls.push(`forget boat ${key}`); }
  last_heard_ms() { return this.heardMs ?? Date.now(); }
  supports_leaving_boat() { return true; }
  /** The kilos aboard, the shares that they and the water take, and whether the hold is full, the boat lost and aground. */
  run?: number[];
  actions = [false, false];
  start_salvage() { this.calls.push("salvage"); this.run = [0, 0, 0, 0, 0, 0, 1, 80, 0, 40, 0]; this.state = "loading"; }
  prepare_salvage() {}
  set_salvage_actions(oars: boolean, throws: boolean) { this.actions = [oars, throws]; }
  finish_salvage() { this.calls.push("finish"); }
  salvage_state() { return this.run; }
  graphics_settings() {
    const chosen = { ...Object.fromEntries(new URLSearchParams(this.saved)), ...Object.fromEntries(new URLSearchParams(location.search)) };
    const picture = this.stays ?? (this.simpleOnly ? "simple" : chosen["picture"] ?? (this.slowPhone ? "simple" : "realistic"));
    return `picture=${picture}&quality=${chosen["quality"] ?? "medium"}&resolution=${chosen["resolution"] ?? "auto"}&fps=${chosen["fps"] ?? 60}`;
  }
  change = "";
  picture_change() { return this.change; }
  /** The picture that stays after the other failed. */
  stays?: string;
  drawn_resolution() { return [1280, 720]; }
  presented_frames() { return performance.now() / 17; }
  scale_bar_width_px() { return 96; }
  scale_bar_label() { return "4 m"; }
  rudder_angle_rad() { return 0; }
  set_player_input() {}
  set_graphics_settings(saved: string) { this.saved = saved; }
  tooSlow = false;
  phone_is_too_slow() { return this.tooSlow; }
  /** How often the page let the engine start with a better preset. */
  raises = 0;
  raise_default_quality() { this.raises += 1; return false; }
  release_controls() {}
  frame() {}
  sound_scene() { return new Float32Array(52); }
  dispose() {}
}
