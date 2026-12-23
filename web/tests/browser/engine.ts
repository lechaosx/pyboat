// Stands in for the WebAssembly engine, which needs a server and minutes to
// start here. A test sets what `window.engine` answers and reads its `calls`.
export class BrowserGame {
  state = "connecting";
  roster: [string, string][] = [];
  calls: string[] = [];
  /** Called when the page asks who is at sea, which it does with every new state. */
  seen = (): void => {};

  static async create(_canvas: unknown, _saved: unknown, progress: () => Promise<void>): Promise<BrowserGame> {
    await progress();
    await new Promise<void>((started) => { window.startEngine = started; });
    return window.engine = new BrowserGame();
  }

  session_state() { return this.state; }
  players() { this.seen(); return this.roster; }
  spectate(id: string) { this.calls.push(`spectate ${id}`); }
  join(name: string) { this.calls.push(`join ${name}`); this.state = "joining"; }
  leave_boat() { this.calls.push("leave"); this.state = "leaving"; }
  reconnect() { this.calls.push("reconnect"); this.state = "connecting"; }
  supports_leaving_boat() { return true; }
  needs_reload() { return false; }
  status() { return "Connection lost."; }
  graphics_settings() { return "quality=medium&waves=medium&material=medium&caustics=soft&renderScale=&pixelRatio=2&fps=60&autoResolution=0&effectiveRenderScale=1"; }
  presented_frames() { return performance.now() / 17; }
  scale_bar_width_px() { return 96; }
  scale_bar_label() { return "4 m"; }
  rudder_angle_rad() { return 0; }
  set_player_input() {}
  set_graphics_settings() {}
  release_controls() {}
  frame() {}
  dispose() {}
}
