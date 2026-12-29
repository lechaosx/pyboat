import { deadZoneAround, saveDeadZone, savedDeadZone, SteeringKeys, StickRests, usualDeadZone, widestDeadZone } from "./steering";
import "./style.css";
import { SailingAudio } from "./audio";
import { onlyCompatibleGraphics } from "./compatible-graphics";
import { reloadIfOutdated } from "./freshness";
import { forgetGraphicsSpeed, hasSlowGraphics, rememberSlowGraphics } from "./graphics-speed";
import { direct, firstGamepad, GamepadPresses, leftStick, press as pressFocused } from "./gamepad";
import { Helm } from "./helm";
import { trialOn } from "./trial-choice";
import engineUrl from "../../crates/browser/pkg-production/browser_bg.wasm?url";

declare const ENGINE_BYTES: number;

const canvas = document.querySelector<HTMLCanvasElement>("#game")!;
const status = document.querySelector<HTMLElement>("#status")!;
const welcome = document.querySelector<HTMLElement>("#welcome")!;
const welcomeTitle = document.querySelector<HTMLElement>("#welcome-title")!;
const settings = document.querySelector<HTMLElement>("#settings")!;
const graphicsOpen = document.querySelector<HTMLButtonElement>("#graphics-open")!;
const graphicsClose = document.querySelector<HTMLButtonElement>("#graphics-close")!;
const menuButton = document.querySelector<HTMLButtonElement>("#menu-open")!;
const joinForm = document.querySelector<HTMLFormElement>("#join-form")!;
const nickname = document.querySelector<HTMLInputElement>("#nickname")!;
const joinButton = document.querySelector<HTMLButtonElement>("#join")!;
const captain = document.querySelector<HTMLElement>("#captain")!;
const leaveButton = document.querySelector<HTMLButtonElement>("#leave")!;
const salvageOffer = document.querySelector<HTMLElement>("#salvage-offer")!;
const salvageButton = document.querySelector<HTMLButtonElement>("#salvage")!;
const runBar = document.querySelector<HTMLElement>("#run")!;
const runHold = runBar.querySelector<HTMLElement>(".hold")!;
const runCargo = document.querySelector<HTMLElement>("#run-cargo")!;
const runWater = document.querySelector<HTMLElement>("#run-water")!;
const runTrouble = document.querySelector<HTMLElement>("#run-trouble")!;
const runFinish = document.querySelector<HTMLButtonElement>("#run-finish")!;
const runCoins = document.querySelector<HTMLElement>("#run-coins")!;
const traderMark = document.querySelector<HTMLElement>("#trader")!;
const actions = document.querySelector<HTMLElement>("#actions")!;
const rowButton = document.querySelector<HTMLButtonElement>("#row")!;
const throwButton = document.querySelector<HTMLButtonElement>("#throw")!;
const copyLinkButton = document.querySelector<HTMLButtonElement>("#copy-link")!;
const fps = document.querySelector<HTMLElement>("#fps")!;
const graphicsForm = document.querySelector<HTMLFormElement>("#graphics-form")!;
const graphicsNote = document.querySelector<HTMLElement>("#graphics-note")!;
const graphicsDrawn = document.querySelector<HTMLOutputElement>("#graphics-drawn")!;
const graphicsSettings = ["picture", "quality", "resolution", "fps"];
const course = document.querySelector<HTMLElement>("#course")!;
const watch = document.querySelector<HTMLElement>("#watch")!;
const watched = document.querySelector<HTMLButtonElement>("#watched")!;
const watchPrevious = document.querySelector<HTMLButtonElement>("#watch-previous")!;
const watchNext = document.querySelector<HTMLButtonElement>("#watch-next")!;
const captains = document.querySelector<HTMLElement>("#captains")!;
const errorDetails = document.querySelector<HTMLDetailsElement>("#error-details")!;
const errorMessage = document.querySelector<HTMLElement>("#error-message")!;
const lostMessage = document.querySelector<HTMLElement>("#lost")!;
const steeringHint = document.querySelector<HTMLElement>("#steering-hint")!;
const simpleOnlyNote = document.querySelector<HTMLElement>("#simple-only")!;
const pictureFailedNote = document.querySelector<HTMLElement>("#picture-failed")!;
const scale = document.querySelector<HTMLElement>("#scale")!;
const scaleLabel = document.querySelector<HTMLElement>("#scale-label")!;
const scaleLine = document.querySelector<HTMLElement>("#scale-line")!;
const graphicsStorageKey = "graphics-settings";
let savedGraphics = new URLSearchParams();
try { savedGraphics = new URLSearchParams(localStorage.getItem(graphicsStorageKey) ?? ""); } catch { /* Session settings still work without storage. */ }
const graphicsOverrides = new URLSearchParams(location.search);
// Kept while the realistic picture starts, unless the page is left or hidden or waits
// for the server. So a visit that finds it follows one that the browser ended, often
// for lack of memory.
const realisticStartKey = "realistic-start";
let realisticStarts = false;
let startWaits = false;
let diedStarting = false;
function markRealisticStart(starts: boolean): void {
  realisticStarts = starts;
  try {
    if (starts && !startWaits && !document.hidden) localStorage.setItem(realisticStartKey, "started");
    else localStorage.removeItem(realisticStartKey);
  } catch { /* Then the next visit starts as this one did. */ }
}
try {
  diedStarting = localStorage.getItem(realisticStartKey) !== null && !graphicsOverrides.has("picture");
  if (diedStarting) {
    savedGraphics.set("picture", "simple");
    localStorage.setItem(graphicsStorageKey, savedGraphics.toString());
  }
} catch { /* Without storage there is no mark. */ }
markRealisticStart(false);
document.addEventListener("visibilitychange", () => markRealisticStart(realisticStarts));
window.addEventListener("pagehide", () => markRealisticStart(false));
const stickDeadZone = document.querySelector<HTMLInputElement>("#stick-dead-zone")!;
document.querySelector<HTMLOptionElement>("#stick-dead-zone-default option")!.value = String(usualDeadZone);
stickDeadZone.style.setProperty("--mark", String(usualDeadZone / widestDeadZone));
stickDeadZone.valueAsNumber = savedDeadZone();
function showDeadZone(): void {
  stickDeadZone.ariaValueText = document.querySelector("output[for=stick-dead-zone]")!.textContent = `${Math.round(stickDeadZone.valueAsNumber * 100)}%`;
}
showDeadZone();
stickDeadZone.addEventListener("input", () => {
  showDeadZone();
  saveDeadZone(stickDeadZone.valueAsNumber);
});
const gameCanvas = canvas;
const audio = new SailingAudio();
audio.setActive(false);
document.querySelector("#sound-settings")!.append(audio.element);
const names = ["Swift", "Quiet", "Brave", "Wandering", "Lucky", "Salty"];
const ships = ["Gull", "Tern", "Albatross", "Mariner", "Petrel", "Heron"];
const suggestName = (): string => `${names[Math.floor(Math.random() * names.length)]} ${ships[Math.floor(Math.random() * ships.length)]} ${Math.floor(Math.random() * 90) + 10}`;
const newName = suggestName();
const nameStorageKey = "captain-name";
nickname.placeholder = newName;
try { nickname.value = localStorage.getItem(nameStorageKey) || newName; } catch { nickname.value = newName; }
// The server takes no control characters, such as a pasted tab.
const typedName = (): string => nickname.value.replace(/\p{Cc}+/gu, " ").trim();
function rememberName(): void {
  try { localStorage.setItem(nameStorageKey, typedName()); } catch { /* The name still applies this visit. */ }
}
function settleName(): void {
  nickname.value = typedName() || newName;
  rememberName();
}
nickname.addEventListener("input", rememberName);
const suggestion = new RegExp(`^(${names.join("|")}) (${ships.join("|")}) \\d\\d$`);
/** A gamepad's A suggests another name, but never in place of a typed one. */
function offerNames(): void {
  if (!typedName() || suggestion.test(typedName())) captain.dataset["pad"] = "A: another name";
  else delete captain.dataset["pad"];
}
offerNames();
nickname.addEventListener("input", offerNames);

let atSea = (): boolean => false;
function updatePage(): void {
  if (import.meta.env.PROD) void reloadIfOutdated(import.meta.url, () => !atSea() && !sailWhenReady);
}
updatePage();

function firstInteraction(): void {
  void audio.start();
}
// A drag to steer ends without a click, and Safari counts a gamepad's press only
// while it reports the gamepad.
const interactions = ["click", "keydown", "pointerup", "gamepadconnected"];
for (const interaction of interactions) window.addEventListener(interaction, firstInteraction);
window.addEventListener("pageshow", event => { if (event.persisted) location.reload(); });
const stick = (): [number, number] => leftStick(stickDeadZone.valueAsNumber);
const stickPicture = document.querySelector<SVGElement>("#stick-picture")!;
const stickState = document.querySelector<HTMLElement>("#stick-state")!;
const stickHelp = document.querySelector<HTMLElement>("#stick-help")!;
const stickCalibrate = document.querySelector<HTMLButtonElement>("#stick-calibrate")!;
// The steering keys only move the picture's dot there.
const triedKeys = new SteeringKeys();
let stickRests = new StickRests();
settings.addEventListener("keydown", event => {
  // A list would take the letter for the start of a choice.
  if (triedKeys.press(event) && !(event.target instanceof HTMLInputElement && event.target.type === "number")) event.preventDefault();
});
window.addEventListener("keyup", event => { triedKeys.release(event.code); });
window.addEventListener("blur", () => triedKeys.clear());
stickCalibrate.addEventListener("click", () => {
  stickDeadZone.valueAsNumber = deadZoneAround(stickRests.farthest!);
  stickDeadZone.dispatchEvent(new Event("input"));
});
/** Shows, while the settings are open, where the stick is and whether that steers. */
function drawStick(timeMs: number): void {
  if (settings.hidden) return;
  requestAnimationFrame(drawStick);
  const gamepad = firstGamepad();
  const keyed: [number, number] = [triedKeys.axis("KeyD", "KeyA"), triedKeys.axis("KeyS", "KeyW")];
  const byKeys = keyed.some(Boolean);
  const [x = 0, y = 0] = byKeys ? keyed.map(value => value / Math.hypot(...keyed)) : gamepad?.axes ?? [];
  const steers = byKeys || stick().some(Boolean);
  if (gamepad) stickRests.watch(timeMs, gamepad.axes);
  // Drawn at its true share of the way, a drift would hardly leave the middle.
  const away = (share: number): number => 100 * Math.sqrt(Math.min(1, share));
  const length = Math.hypot(x, y), scale = length && away(length) / length;
  const set = (selector: string, attributes: Record<string, string>): void => {
    const part = stickPicture.querySelector(selector)!;
    for (const [name, value] of Object.entries(attributes)) part.setAttribute(name, value);
  };
  const farthest = stickRests.farthest;
  set(".zone", { r: String(away(stickDeadZone.valueAsNumber)) });
  set(".farthest", { r: String(away(farthest ?? 0)) });
  stickPicture.querySelector(".farthest")!.toggleAttribute("hidden", !farthest);
  set(".push", { d: steers ? `M0 0 ${x * scale} ${y * scale}` : "" });
  set(".dot", { cx: String(x * scale), cy: String(y * scale) });
  stickPicture.classList.toggle("steers", steers);
  const say = (element: HTMLElement, text: string): void => { if (element.textContent !== text) element.textContent = text; };
  const share = `${Math.round(Math.min(1, length) * 100)}%`;
  say(stickState, byKeys ? "Keys always push all the way, so they steer" : !gamepad ? "No gamepad found" : steers ? `At ${share}, outside: steers` : `At ${share}, inside: doesn’t steer`);
  say(stickHelp, gamepad ? "Let the stick spring back a few times. The dashed ring marks the farthest of its last five stops."
    : "Connect a gamepad and press a button on it, or try the picture with W, A, S and D.");
  stickCalibrate.hidden = farthest === undefined;
  if (farthest !== undefined) say(stickCalibrate, `Set to ${Math.round(deadZoneAround(farthest) * 100)}%, just past it`);
}
const gamepadPresses = new GamepadPresses();
/** The panel whose controls a gamepad uses; none while the boat sails or is about to. */
function openPanel(): HTMLElement | undefined {
  if (captains.matches(":popover-open")) return captains;
  if (!settings.hidden) return settings;
  return welcome.hidden || joinButton.disabled ? undefined : welcome;
}
const stickActs = (): boolean => gamepadPresses.stickActs(firstGamepad(), openPanel(), stickDeadZone.valueAsNumber);
function readGamepad(timeMs: number): void {
  const gamepad = firstGamepad(), panel = openPanel();
  const presses = gamepadPresses.read(gamepad, timeMs, stickActs() && panel !== undefined);
  const escape = (): void => { window.dispatchEvent(new KeyboardEvent("keydown", { code: "Escape", cancelable: true })); };
  for (const press of presses) {
    if (press === "menu") escape();
    else if (press === "back") {
      if (panel === captains) captains.hidePopover();
      else if (panel) escape();
    } else if (press === "previous" || press === "next") {
      const button = press === "next" ? watchNext : watchPrevious;
      if (button.checkVisibility()) button.click();
    } else if (press === "finish") {
      if (runFinish.checkVisibility()) runFinish.click();
    } else if (!panel) continue;
    else if (press !== "accept") direct(panel, press);
    else if (document.activeElement === nickname && "pad" in captain.dataset) {
      nickname.value = suggestName();
      rememberName();
    } else if (!pressFocused(panel)) (panel === welcome ? joinButton : panel.querySelector("button"))?.click();
  }
  if (presses.length || stick().some(Boolean)) useInput("gamepad");
  requestAnimationFrame(readGamepad);
}
// Browsers reveal a gamepad when the player first presses something on it.
window.addEventListener("gamepadconnected", () => requestAnimationFrame(readGamepad), { once: true });

const coins = (count: number): string => `${count} ${count === 1 ? "coin" : "coins"}`;

type Input = "keys" | "touch" | "gamepad";
let lastInput: Input = matchMedia("(pointer: coarse)").matches ? "touch" : "keys";
/** The hints name the controls of the input in use, and only a pointer hides the focus. */
function useInput(input: Input): void {
  lastInput = input;
  document.body.dataset["input"] = input;
}
window.addEventListener("pointerdown", event => useInput(event.pointerType === "touch" ? "touch" : "keys"));
// Typing a name says nothing: a phone's keyboard presses keys too.
window.addEventListener("keydown", event => { if (event.target !== nickname) useInput("keys"); });
const steeredStorageKey = "steered-with";
const steeredWith = new Set<string>();
try { for (const input of localStorage.getItem(steeredStorageKey)?.split(" ") ?? []) steeredWith.add(input); } catch { /* The hint shows again. */ }
/** Hints how to steer, until the player first does with the input in use. */
function hintSteering(sailing: boolean, steering: boolean): void {
  if (steering && !steeredWith.has(lastInput)) {
    steeredWith.add(lastInput);
    try { localStorage.setItem(steeredStorageKey, [...steeredWith].join(" ")); } catch { /* The hint shows again next visit. */ }
  }
  steeringHint.hidden = !sailing || steeredWith.has(lastInput);
  for (const hint of steeringHint.children) (hint as HTMLElement).hidden = (hint as HTMLElement).dataset["input"] !== lastInput;
}
function showPanel(panel: "home" | "settings" | "play"): void {
  welcome.hidden = panel !== "home";
  settings.hidden = panel !== "settings";
  menuButton.hidden = panel !== "play";
}
// Set sail works from the first moment. Pressed while the game loads or the
// match is full, it stays pressed as long as the player stays with the page:
// nobody is put to sea who may be away.
let sailWhenReady = false;
let showPress = (): void => { joinButton.textContent = sailWhenReady ? "Sailing when it’s ready" : "Set sail"; };
function setSailWhenReady(wanted: boolean): void {
  sailWhenReady = wanted;
  joinButton.classList.toggle("waiting", wanted);
  showPress();
  // Sailing waits while the name is being edited.
  if (wanted) joinButton.focus();
}
// The name can keep the focus after its editing, as when Android's Back hides
// the keyboard, so it holds sailing up only for a moment.
let editedNameAtMs = -Infinity;
for (const event of ["focus", "input"]) nickname.addEventListener(event, () => { editedNameAtMs = performance.now(); });
const editingName = (): boolean => document.activeElement === nickname && performance.now() - editedNameAtMs < 3000;
let pressedAtMs = -Infinity;
/** A second press takes the first back; Enter in the name only finishes the name. */
function pressEarly(): void {
  const nowMs = performance.now();
  // The second half of a double-click.
  if (nowMs - pressedAtMs < 500) return;
  pressedAtMs = nowMs;
  setSailWhenReady(!sailWhenReady || document.activeElement === nickname);
}
function takeBackPress(): void {
  if (sailWhenReady) setSailWhenReady(false);
}
window.addEventListener("blur", takeBackPress);
document.addEventListener("visibilitychange", takeBackPress);
// A held Enter presses again with every repeat of the key, and Space, which rows
// in a run, presses a button that got the focus meanwhile when it is let go.
joinForm.addEventListener("keydown", event => { if (event.repeat && [" ", "Enter"].includes(event.key)) event.preventDefault(); });
let submit = pressEarly;
joinForm.addEventListener("submit", event => { event.preventDefault(); submit(); });
if ("pressed" in joinForm.dataset && document.hasFocus()) pressEarly();
else if (matchMedia("(pointer: fine)").matches) joinButton.focus();
function showFailure(title: string, message: string, detail: unknown, action = "Reload", act = (): void => location.reload()): void {
  showPanel("home");
  for (const element of [course, captain, leaveButton, salvageOffer, copyLinkButton, watch, runBar, traderMark, actions, lostMessage, steeringHint, simpleOnlyNote, pictureFailedNote]) element.hidden = true;
  welcomeTitle.textContent = title; status.textContent = message;
  errorMessage.textContent = String(detail); errorDetails.hidden = false;
  sailWhenReady = false; joinButton.classList.remove("waiting");
  joinButton.disabled = false; joinButton.textContent = action;
  submit = act;
  canvas.classList.add("still");
  audio.setActive(false);
  joinButton.focus();
}
let prepareSettings = (): void => {};
function closeSettings(): void {
  showPanel("home");
  graphicsOpen.focus();
}
graphicsOpen.addEventListener("click", () => {
  prepareSettings();
  showPanel("settings");
  settings.scrollTop = 0;
  stickRests = new StickRests();
  requestAnimationFrame(drawStick);
  graphicsClose.focus();
});
graphicsClose.addEventListener("click", closeSettings);
window.addEventListener("keydown", event => {
  if (event.code !== "Escape") return;
  if (settings.hidden) { takeBackPress(); return; }
  event.preventDefault();
  if (!event.repeat) closeSettings();
});
async function copyLink(button: HTMLButtonElement, label: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(location.href);
    button.textContent = "Link copied";
  } catch { button.textContent = "Copy it from the address bar"; }
  setTimeout(() => { button.textContent = label; }, 2000);
}
copyLinkButton.addEventListener("click", () => void copyLink(copyLinkButton, "Copy link for a friend"));

// Browsers hide both on a page that is neither https nor local.
const missing = [!navigator.gpu && "WebGPU", !("WebTransport" in window) && "WebTransport"].filter(Boolean).join(" and ");
let stopGame = (error: unknown): void => {
  console.error(error);
  if (missing && !isSecureContext) showFailure("The game needs https", "Browsers only run it over a secure connection.", error, "Open with https", () => { location.protocol = "https:"; });
  // Every browser on an iPhone or iPad runs on the system's own engine.
  else if (missing) showFailure("This browser can’t run the game", `It lacks ${missing}. Update the browser and the system, or open the link in Chrome on a computer or an Android phone.`, error, "Copy link", () => void copyLink(joinButton, "Copy link"));
  else if (/no graphics adapter/.test(String(error)) && matchMedia("(pointer: coarse)").matches) showFailure("The browser can’t use this phone’s graphics", "Update the phone and Chrome, then open the game in Chrome. It can’t use every phone’s graphics yet, so if that doesn’t help, play on another device.", `${error}. Older phones need Chrome 146 or newer.`, "Try again");
  else if (/no graphics adapter/.test(String(error))) showFailure("No graphics hardware found", "Turn on graphics acceleration in the browser’s settings, or try another browser or device.", error, "Try again");
  else if (/not enough memory|out of memory/i.test(String(error))) showFailure("Not enough graphics memory", "Close other tabs and programs, then try again.", error, "Try again");
  else showFailure("The game didn’t start", "Check your internet connection and try again.", error, "Try again");
};
// The engine also runs between frames, where only the window sees it crash.
function stopIfCrashed(error: unknown): void {
  if (error instanceof WebAssembly.RuntimeError) stopGame(error);
}
window.addEventListener("error", event => stopIfCrashed(event.error));
window.addEventListener("unhandledrejection", event => stopIfCrashed(event.reason));
// The boat's places along the course, in shares of the course's size.
const courseLine = document.querySelector<SVGPathElement>("#course-line")!;
const places = Array.from({ length: 41 }, (_, place) => courseLine.getPointAtLength(courseLine.getTotalLength() * place / 40));
const courseParts: [selector: string, frames: string[]][] = [
  [".boat", places.map(({ x, y }, place) => {
    const before = places[Math.max(0, place - 1)]!, after = places[Math.min(40, place + 1)]!;
    return `translate(${x}cqw, ${y}cqh) rotate(atan2(${after.y - before.y}cqh, ${after.x - before.x}cqw))`;
  })],
  // Two opposite moves uncover the line behind the boat.
  [".sailed", places.map(({ x }) => `translateX(${Math.min(0, x - 100)}cqw)`)],
  [".sailed svg", places.map(({ x }) => `translateX(${Math.max(0, 100 - x)}cqw)`)],
];
let voyage: Animation[] = [];
/**
 * Sails the boat to a share of its course. The browser moves it by itself, so
 * it doesn't stop while the page is busy.
 */
function sailCourse(share: number, durationMs: number, slowing = false): void {
  const from = voyage[0]?.effect?.getComputedTiming().progress ?? .05;
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const way = Array.from({ length: 101 }, (_, step) => {
    const time = (still ? Math.floor(step / 10) * 10 : step) / 100;
    return share - (share - from) * (slowing ? Math.exp(-7 * time) : 1 - time);
  });
  for (const part of voyage) part.cancel();
  voyage = courseParts.map(([selector, frames]) => course.querySelector(selector)!.animate(
    { transform: frames },
    { duration: still && !slowing ? 0 : durationMs, easing: `linear(${way.join()})`, fill: "forwards" },
  ));
}
sailCourse(.05, 0);
/**
 * Downloads the engine only to see how far it is. The import after it finds the
 * file in the browser's cache, under an address that lets the browser keep the
 * compiled code too.
 */
async function downloadEngine(): Promise<void> {
  const slow = setTimeout(() => { status.textContent = "Downloading the game…"; }, 500);
  try {
    const reader = (await fetch(engineUrl)).body!.getReader();
    for (let bytes = 0, chunk; !(chunk = await reader.read()).done;) {
      bytes += chunk.value.length;
      const share = Math.min(1, bytes / ENGINE_BYTES);
      sailCourse(.05 + share * .25, 250);
      course.ariaValueNow = String(Math.round(share * 100));
    }
  } catch { /* The import tries again and reports what is wrong. */ }
  clearTimeout(slow);
  status.textContent = "Drawing the sea…";
  // Nobody can tell how long the browser builds the shaders: from a few seconds
  // to most of a minute, nearly all of it for two of them. The boat only slows
  // down.
  sailCourse(.84, 40_000, true);
  course.ariaValueNow = null;
}
const newBoatKey = (): string => crypto.randomUUID().replaceAll("-", "");
let keepsBoatKey = false;
/**
 * The secret by which the server knows whose boat it keeps after a connection
 * ends. It is stored, so a page that is reloaded, or closed and opened again,
 * returns to its boat. A second page beside it is a player of its own.
 */
function boatKey(): Promise<string> {
  const newKey = newBoatKey();
  return new Promise(resolve => {
    const locked = async (): Promise<void> => navigator.locks.request("boat", { ifAvailable: true }, lock => {
      if (!lock) { resolve(newKey); return; }
      let key = newKey;
      keepsBoatKey = true;
      try {
        key = localStorage.getItem("boat-key") ?? newKey;
        localStorage.setItem("boat-key", key);
      } catch { /* The boat is lost with this page. */ }
      resolve(key);
      // The page holds the lock for as long as it is there.
      return new Promise<never>(() => {});
    });
    // Browsers refuse locks where they block the site's storage.
    locked().catch(() => resolve(newKey));
  });
}
try {
  if (missing) throw new Error(`${missing} unavailable`);
  // The download hides the time this takes.
  const asked = onlyCompatibleGraphics(navigator.gpu).then(async only =>
    [only, !only && matchMedia("(pointer: coarse)").matches && await hasSlowGraphics(navigator.gpu)] as const);
  await downloadEngine();
  const { BrowserGame } = await import("browser");
  const [simpleOnly, slowPhone] = await asked;
  markRealisticStart(!simpleOnly && (graphicsOverrides.get("picture") ?? savedGraphics.get("picture") ?? (slowPhone ? "simple" : "realistic")) === "realistic");
  const game = await BrowserGame.create(canvas, savedGraphics.toString(), await boatKey(), simpleOnly, slowPhone, trialOn("night"), trialOn("bright"), trialOn("surf"));
  document.querySelector<HTMLFieldSetElement>("#graphics-controls")!.disabled = false;
  simpleOnlyNote.hidden = !simpleOnly;
  if (simpleOnly) for (const setting of document.querySelectorAll<HTMLElement>("#graphics-pictures, #trial-settings")) setting.hidden = true;
  let previousTimeMs = performance.now();
  let lastPresentedFrames = game.presented_frames();
  let quickFrames = 0;
  let fpsStart: { timeMs: number; frames: number } | undefined;
  let sailed = false;
  let tooSlow = false;
  let pictureChange = "";
  let drawnPicture = new URLSearchParams(game.graphics_settings()).get("picture")!;
  let shownPixelRatio = 0;
  let currentState = "";
  atSea = () => currentState === "joining" || playing() || currentState === "salvaged";
  const aboard = (state = currentState): boolean => state === "playing" || state === "returning";
  const playing = (): boolean => aboard() || currentState === "salvaging";
  let renderingStopped = false;
  let pageEnded = false;
  let nextRosterMs = 0;
  let lastRoster = "";
  let selectedPlayer: string | undefined;
  // What keeps the player from the sea for now. The page tries again by itself
  // as long as it is in view.
  const troubles: Partial<Record<string, [title: string, message: string]>> = {
    unreachable: ["Can’t reach the server", "Check your internet connection. The server may also be restarting. The page keeps trying."],
    lost: ["Connection lost", "Check your internet connection. The page keeps trying."],
    restarting: ["The server is restarting", "A new match begins in a moment. The page keeps trying."],
    full: ["The match is full", "The page keeps trying to get in."],
    rejected: ["The server ended the connection", "It couldn’t read what this page sent. The page keeps trying. If this comes back, reload the page."],
    incompatible: ["Waiting for the server’s update", "The game was just updated and its server follows. The page keeps trying."],
  };
  let trouble: string | undefined;
  let troubleSinceMs = 0;
  let retryAtMs = 0;
  let lostBoat = false;
  let matchEnded = false;
  // The server keeps a boat for 30 s after it notices the loss, so for at least
  // as long after the last news.
  const boatKeptMs = 30_000;
  let newsMs = 0;
  /** When the page last came back from sleep, in which it could hear nothing. */
  let wokenMs = 0;
  let aliveMs = Date.now();
  // A sleeping page's timers stand still. Late pictures alone are no sleep: a
  // slow graphics chip takes seconds for one, while the page hears everything.
  function noticeSleep(): void {
    const nowMs = Date.now();
    // A clock that was set back would leave the waking in the future.
    if (nowMs - aliveMs > 3000 || nowMs < wokenMs) wokenMs = nowMs;
    aliveMs = nowMs;
  }
  setInterval(noticeSleep, 1000);
  let soughtAtMs = -Infinity;
  let gaveUpBoat = false;

  function endSession(): void {
    if (pageEnded) return;
    pageEnded = true; clearInput(); audio.setActive(false); game.dispose();
    for (const interaction of interactions) window.removeEventListener(interaction, firstInteraction);
  }
  window.addEventListener("pagehide", endSession, { once: true });
  if (import.meta.hot) import.meta.hot.dispose(endSession);
  function inputEnabled(): boolean {
    return playing() && !menuButton.hidden && document.hasFocus() && !document.hidden;
  }
  function setMenu(open: boolean): void {
    clearInput();
    showPanel(open ? "home" : "play");
    if (open) joinButton.focus();
  }
  prepareSettings = (): void => {
    if (renderingStopped) return;
    clearInput();
    updateGraphicsForm();
  };
  menuButton.addEventListener("click", () => setMenu(true));

  function updateGraphicsForm(): void {
    const values = new URLSearchParams(game.graphics_settings());
    shownPixelRatio = devicePixelRatio;
    // Where two resolutions draw the same on this screen, one button stands for both.
    // The simple picture has 1.5 pixels per CSS pixel at least, as far as the screen has them.
    const simple = values.get("picture") === "simple";
    document.querySelector<HTMLElement>("#graphics-resolutions")!.hidden = simple && shownPixelRatio <= 1.5;
    for (const element of document.querySelectorAll<HTMLElement>(".realistic-only")) element.hidden = simple;
    document.querySelector<HTMLElement>("#graphics-slow")!.hidden = !simple || savedGraphics.has("picture") || graphicsOverrides.has("picture");
    const [twins, shown]: [string[], string?] = simple ? [["half", "window"], "auto"] : shownPixelRatio <= 1 ? [["window"], "full"] : shownPixelRatio === 2 ? [["half"], "window"] : [[]];
    if (twins.includes(values.get("resolution")!)) values.set("resolution", shown!);
    for (const input of document.querySelectorAll<HTMLInputElement>("input[name=resolution]")) input.disabled = input.parentElement!.hidden = twins.includes(input.value);
    const screenRate = graphicsForm.querySelector<HTMLInputElement>("input[name=fps][value='0']")!;
    document.querySelector("#graphics-automatic")!.textContent = values.get("fps") === "0" ? "keeps the window’s size at the screen’s frame rate" : "lowers the resolution to hold the frame rate";
    screenRate.disabled = screenRate.parentElement!.hidden = quickFrames < 30 && values.get("fps") !== "0";
    for (const name of graphicsSettings) (graphicsForm.elements.namedItem(name) as RadioNodeList).value = values.get(name)!;
  }
  function storeGraphics(): void {
    const stored = new URLSearchParams(savedGraphics);
    // Building the realistic picture can end a weak phone's page, which must then open again.
    const chosen = (graphicsForm.elements.namedItem("picture") as RadioNodeList).value;
    if (!renderingStopped && chosen === "realistic" && drawnPicture === "simple") stored.set("picture", "simple");
    try {
      if (stored.size) localStorage.setItem(graphicsStorageKey, stored.toString());
      else localStorage.removeItem(graphicsStorageKey);
      const overridden = graphicsSettings.some(name => new URLSearchParams(location.search).has(name));
      graphicsNote.textContent = `Saved ${renderingStopped ? "for the next visit" : "on this device"}.${overridden ? " URL options apply again on reload." : ""}`;
    } catch { graphicsNote.textContent = "Applied for this visit. Device storage is unavailable."; }
  }
  function applyGraphics(): void {
    if (!renderingStopped) {
      game.set_graphics_settings(savedGraphics.toString(), graphicsOverrides.toString());
      updateGraphicsForm();
    }
    storeGraphics();
  }
  function tellPictureFailed(picture: string): void {
    const other = picture === "simple" ? "realistic" : "simple";
    graphicsNote.textContent = pictureFailedNote.textContent = `This device couldn’t draw the ${other} picture, so the ${picture} one is on.${other === "realistic" ? " To try again, close other tabs and programs first." : ""}`;
    pictureFailedNote.hidden = false;
  }
  if (diedStarting) tellPictureFailed("simple");
  /** Tells how the other picture comes along, and takes back a choice that failed. */
  function showPictureChange(): void {
    const before = pictureChange;
    pictureChange = game.picture_change();
    if (pictureChange === before) return;
    const picture = new URLSearchParams(game.graphics_settings()).get("picture")!;
    pictureFailedNote.hidden = true;
    if (pictureChange === "building") {
      graphicsNote.textContent = `Getting the ${picture} picture ready…`;
      return;
    }
    drawnPicture = picture;
    if (pictureChange === "failed") {
      graphicsOverrides.delete("picture");
      savedGraphics.set("picture", picture);
      updateGraphicsForm();
    }
    storeGraphics();
    if (pictureChange === "failed") tellPictureFailed(picture);
    else if (before === "building") graphicsNote.textContent = `The ${picture} picture is on.`;
  }
  updateGraphicsForm();
  graphicsForm.addEventListener("submit", event => event.preventDefault());
  // A click also comes from the keyboard and a gamepad, and unlike a change from
  // the choice already shown, which must then stay the player's own.
  graphicsForm.addEventListener("click", ({ target }) => {
    if (!(target instanceof HTMLInputElement)) return;
    const { name, value } = target;
    graphicsOverrides.delete(name);
    savedGraphics.set(name, value);
    applyGraphics();
  });
  document.querySelector("#graphics-reset")!.addEventListener("click", () => {
    for (const name of graphicsSettings) graphicsOverrides.delete(name);
    savedGraphics = new URLSearchParams(); applyGraphics();
    forgetGraphicsSpeed();
  });

  /** From now on nothing brings the player back to the boat they had. */
  function giveUpBoat(): void {
    const key = newBoatKey();
    if (keepsBoatKey) try { localStorage.setItem("boat-key", key); } catch { /* The next visit has a new key then as well. */ }
    gaveUpBoat = true;
    lostMessage.hidden = true;
    game.forget_boat(key);
    game.reconnect();
  }
  /**
   * The engine's state, or `returning` once the player's boat has been silent for
   * a second, until it is back or given up.
   */
  function sessionState(): string {
    const state = game.session_state();
    if (state === "playing") newsMs = game.last_heard_ms();
    else if (!aboard() || gaveUpBoat || !["lost", "unreachable", "connecting", "loading"].includes(state)) { lostMessage.hidden = true; return state; }
    const nowMs = Date.now();
    // As with the waking, after a clock was set back.
    newsMs = Math.min(newsMs, nowMs);
    const leftMs = Math.max(newsMs + boatKeptMs, wokenMs + 10_000) - nowMs;
    // A server that has just answered may be about to show the boat.
    if (state !== "playing" && leftMs <= (state === "loading" ? -4000 : 0)) { giveUpBoat(); return "lost"; }
    lostMessage.hidden = nowMs - Math.max(newsMs, wokenMs) < 1000;
    const seconds = leftMs > 0 ? String(Math.ceil(leftMs / 1000)) : "", count = lostMessage.querySelector("b")!;
    if (count.textContent !== seconds) count.textContent = seconds;
    return state === "playing" && lostMessage.hidden ? state : "returning";
  }
  function seekBoat(timeMs: number): void {
    const state = game.session_state();
    // A handshake that lost its packets waits ever longer before it repeats them.
    if (state === "playing" || state === "loading" || timeMs - soughtAtMs < (state === "connecting" ? 4000 : 1000)) return;
    soughtAtMs = timeMs;
    game.seek_boat();
  }
  window.addEventListener("online", () => { soughtAtMs = -Infinity; });
  function updateSession(): void {
    const next = sessionState();
    if (next === currentState) return;
    const previous = currentState, previousTrouble = trouble;
    const typing = document.activeElement === nickname;
    currentState = next;
    lastRoster = "";
    const connecting = currentState === "connecting" || currentState === "loading";
    if (currentState in troubles) {
      const nowMs = performance.now();
      if (!previousTrouble) troubleSinceMs = nowMs;
      // A server that restarts can't be reached for a moment.
      trouble = previousTrouble === "restarting" && currentState === "unreachable" && nowMs - troubleSinceMs < 60_000 ? previousTrouble : currentState;
      // A trouble that lasts, such as a full match, is worth fewer requests.
      retryAtMs = nowMs + (nowMs - troubleSinceMs < 180_000 ? 5000 : 30_000);
      // A connection that had long fallen silent is replaced at once.
      if (!previousTrouble && currentState === "lost" && !gaveUpBoat) retryAtMs -= Date.now() - game.last_heard_ms();
      if (!previousTrouble) { lostBoat = aboard(previous); matchEnded = false; }
      if (currentState === "restarting") matchEnded = true;
      if (trouble !== "full") takeBackPress();
      // A server that stopped for an update needs the page published with it.
      if (trouble !== previousTrouble || trouble === "incompatible") updatePage();
    } else if (!connecting) {
      trouble = undefined;
      if (!canvas.classList.contains("shown")) sailCourse(1, 900);
      canvas.classList.add("shown");
    }
    canvas.classList.toggle("still", trouble !== undefined);
    if (currentState === "playing") lostBoat = gaveUpBoat = false;
    else if (currentState === "returning") { lostBoat = true; matchEnded = false; }
    // A page that returns to its boat, or that was pressed while a run loaded,
    // can still hold a press.
    if (playing()) takeBackPress();
    // Someone else took the last place.
    if (previous === "joining" && (currentState === "ready" || currentState === "crowded") && document.hasFocus()) setSailWhenReady(true);
    if (currentState === "salvaged") game.prepare_salvage(Math.random());
    showStart();
    updatePlayers();
    // After leaving the boat a reload interrupts nothing; after sinking it would
    // hide why the player is no longer sailing.
    if (currentState === "ready" && previous === "leaving") updatePage();
    // Losing the boat and getting it back changes nothing for the player's hands.
    if (aboard() && aboard(previous)) return;
    if (playing()) setMenu(false);
    else if (currentState === "dead" || currentState === "salvaged" || (previous === "returning" && settings.hidden) || (trouble && !previousTrouble && !typing && settings.hidden)) setMenu(true);
    else {
      clearInput();
      if (currentState === "ready" && previous === "leaving" && !welcome.hidden) joinButton.focus();
    }
  }
  showPress = (): void => {
    lastRoster = "";
    showStart();
    updatePlayers();
  };
  function showStart(): void {
    const run = game.salvage_state(), salvaging = currentState === "salvaging", salvaged = currentState === "salvaged";
    runBar.hidden = actions.hidden = !salvaging;
    if (!salvaging) traderMark.hidden = true;
    salvageOffer.hidden = run !== undefined || aboard() || currentState === "leaving";
    if (run && (salvaging || salvaged)) {
      const [aboard, earned, , , , lost] = run;
      welcomeTitle.textContent = salvaging ? "Salvage run" : lost ? "Your boat went down" : "Run finished";
      status.textContent = salvaging ? "The run waits for you." : `${earned ? `You earned ${coins(earned)}.` : "You sold nothing."}${lost ? " What was aboard is adrift now, for someone else to find." : aboard ? ` Cargo for another ${aboard} was still aboard.` : ""}`;
      for (const element of [course, captain, copyLinkButton, errorDetails]) element.hidden = true;
      joinButton.disabled = false;
      joinButton.textContent = salvaging ? "Keep sailing" : "Sail again";
      leaveButton.hidden = false;
      leaveButton.textContent = salvaging ? "Finish the run" : "Leave the run";
      return;
    }
    leaveButton.textContent = "Leave boat";
    const playing = aboard(), leaving = currentState === "leaving", dead = currentState === "dead";
    const busy = leaving || currentState === "joining";
    const crowded = currentState === "crowded", full = crowded || trouble === "full";
    const [title, message] = crowded ? ["The match is full", "Every boat is taken. Watch the others, or wait for a place."] : (trouble && troubles[trouble]) || [playing ? "At the helm" : dead ? "Your boat sank" : "Under sail", playing ? "The sea doesn’t pause. Your boat drifts until you’re back." : busy || dead ? "" : currentState === "connecting" ? "Connecting…" : "Drawing the sea…"];
    welcomeTitle.textContent = title;
    // A server that hears nothing notices the loss after 30 seconds and then
    // keeps the boat for 30 more.
    const boatWaits = trouble && lostBoat && !gaveUpBoat && !matchEnded && Date.now() - game.last_heard_ms() < 60_000;
    status.textContent = full && sailWhenReady ? "You set sail as soon as there is a place for you." : boatWaits ? `${message} If that works soon, you usually get your boat back.` : trouble && lostBoat && gaveUpBoat && !matchEnded ? `Your boat is gone. ${message}` : message;
    errorDetails.hidden = true;
    course.hidden = trouble !== undefined;
    captain.hidden = playing || trouble !== undefined;
    nickname.disabled = busy;
    joinButton.textContent = full ? sailWhenReady ? "Stop waiting" : "Wait for a place"
      : trouble ? currentState in troubles ? "Try now" : "Trying…"
      : sailWhenReady ? "Sailing when it’s ready" : playing ? "Keep sailing" : leaving ? "Leaving…" : busy ? "Setting sail…" : dead ? "Set sail again" : "Set sail";
    joinButton.disabled = busy;
    leaveButton.hidden = !playing || !game.supports_leaving_boat();
  }
  function watchPlayer(id: string): void {
    selectedPlayer = id;
    game.spectate(id);
    updatePlayers();
  }
  function updatePlayers(): void {
    const players = game.players() as [string, string][];
    const visiting = currentState === "ready" || currentState === "crowded", choosing = visiting || currentState === "dead";
    // A lost connection empties the list until the next one is there.
    if (!trouble && (!choosing || !players.some(([id]) => id === selectedPlayer))) selectedPlayer = undefined;
    // The server shows the boat with the first id to those who chose none.
    // After sinking the picture stays where the boat went down.
    if (visiting && !selectedPlayer && players.length) return watchPlayer(players.map(([id]) => id).sort()[0]!);
    const key = JSON.stringify([players, currentState, selectedPlayer]);
    if (key === lastRoster) return;
    lastRoster = key;
    const playing = aboard();
    watch.hidden = !(choosing || playing) || !players.length;
    if (watch.hidden && captains.matches(":popover-open")) captains.hidePopover();
    copyLinkButton.hidden = currentState !== "ready" || players.length > 0;
    if (currentState === "ready") status.textContent = lostBoat ? matchEnded ? "The server restarted and a new match began. A new boat is ready." : "You lost the connection to your boat. A new one is ready." : players.length ? "" : "Nobody else is out right now. The sea is yours.";
    watchPrevious.hidden = watchNext.hidden = playing || players.length < (selectedPlayer ? 2 : 1);
    const name = document.createElement("b");
    name.textContent = players.find(([id]) => id === selectedPlayer)?.[1] ?? "";
    watched.replaceChildren(...selectedPlayer ? ["Watching ", name, players.length > 1 ? `, one of ${players.length} at sea` : ", alone at sea"] : [`${players.length} at sea`]);
    const focused = [...captains.children].indexOf(document.activeElement!);
    captains.replaceChildren(...players.map(([id, name]) => {
      const button = document.createElement("button"); button.type = "button"; button.textContent = name;
      button.disabled = playing;
      button.setAttribute("aria-pressed", String(id === selectedPlayer));
      button.addEventListener("click", () => { captains.hidePopover(); watchPlayer(id); });
      return button;
    }));
    // The rebuilt list keeps the focus in the same place.
    if (focused >= 0) ((captains.children[Math.min(focused, players.length - 1)] as HTMLElement | undefined) ?? joinButton).focus({ preventScroll: true });
  }
  function watchNeighbor(step: number): void {
    const ids = (game.players() as [string, string][]).map(([id]) => id);
    const next = selectedPlayer ? ids.indexOf(selectedPlayer) + step : step > 0 ? 0 : -1;
    if (ids.length) watchPlayer(ids.at(next % ids.length)!);
  }
  watchPrevious.addEventListener("click", () => watchNeighbor(-1));
  watchNext.addEventListener("click", () => watchNeighbor(1));
  function startSalvage(): void {
    clearInput();
    takeBackPress();
    sailed = true;
    game.start_salvage(Math.random(), Number(new URLSearchParams(location.search).get("view")) || 40);
    updateSession();
  }
  salvageButton.addEventListener("click", startSalvage);
  salvageButton.disabled = false;
  game.prepare_salvage(Math.random());
  function reconnect(): void {
    game.reconnect();
    if (selectedPlayer) game.spectate(selectedPlayer);
    updateSession();
  }
  submit = () => {
    try {
      clearInput();
      if (trouble === "incompatible") location.reload();
      else if (playing()) setMenu(false);
      else if (currentState === "salvaged") startSalvage();
      else if (currentState === "ready" || currentState === "dead") {
        setSailWhenReady(false);
        settleName();
        game.join(nickname.value);
        updateSession();
      } else if (!trouble || trouble === "full") pressEarly();
      else if (currentState in troubles) reconnect();
    } catch (error) {
      if (error instanceof WebAssembly.RuntimeError) { stopGame(error); return; }
      status.textContent = "That did not work. Please try again."; errorDetails.hidden = false; errorMessage.textContent = String(error);
    }
  };
  const leave = (): void => {
    try {
      clearInput();
      if (currentState === "salvaging") game.finish_salvage();
      else if (game.salvage_state()) game.reconnect();
      else if (currentState === "returning") { giveUpBoat(); lostBoat = false; }
      else game.leave_boat();
      updateSession();
    } catch (error) {
      if (error instanceof WebAssembly.RuntimeError) { stopGame(error); return; }
      status.textContent = "That did not work. Please try again."; errorDetails.hidden = false; errorMessage.textContent = String(error);
    }
  };
  leaveButton.addEventListener("click", leave);
  runFinish.addEventListener("click", leave);
  // The run's two buttons, by what holds them: a key, a finger or the mouse.
  const heldActions = new Set<string>();
  const actionKeys = ["Space", "KeyE"];
  for (const button of [rowButton, throwButton]) {
    button.addEventListener("pointerdown", event => {
      if (event.button !== 0 || !inputEnabled()) return;
      event.preventDefault();
      // The finger may slide off a button that it holds.
      button.setPointerCapture(event.pointerId);
      heldActions.add(button.id);
    });
    for (const end of ["pointerup", "pointercancel", "lostpointercapture"]) button.addEventListener(end, () => { heldActions.delete(button.id); });
    button.addEventListener("contextmenu", event => event.preventDefault());
  }
  const helm = new Helm(canvas, inputEnabled);

  function clearInput(): void {
    helm.release();
    heldActions.clear();
    // After a panic inside a call into the engine, later calls throw.
    if (!renderingStopped) game.set_player_input(0, 0, 0, 0);
  }

  window.addEventListener("keydown", (event) => {
    if (event.code === "Escape" && playing() && !event.defaultPrevented && !captains.matches(":popover-open")) {
      event.preventDefault();
      if (!event.repeat) setMenu(Boolean(welcome.hidden));
      return;
    }
    if (inputEnabled() && currentState === "salvaging" && actionKeys.includes(event.code) && !event.ctrlKey && !event.metaKey && !event.altKey) {
      heldActions.add(event.code);
      event.preventDefault();
    }
  });
  window.addEventListener("keyup", (event) => {
    if (heldActions.delete(event.code)) event.preventDefault();
  });
  window.addEventListener("blur", clearInput);
  window.addEventListener("resize", clearInput);
  document.addEventListener("visibilitychange", () => {
    // A hidden page's timers may run on, but it takes no news.
    if (!document.hidden) wokenMs = Date.now();
    if (!document.hidden || pageEnded) return;
    clearInput();
    game.release_controls();
    fpsStart = undefined;
    fps.hidden = true;
  });

  stopGame = (error: unknown): void => {
    console.error(error);
    pageEnded = true; renderingStopped = true; currentState = "";
    clearInput();
    try { game.dispose(); } catch { /* A crashed engine cannot tidy up. */ }
    if (error instanceof WebAssembly.RuntimeError) showFailure("The game stopped", "Something in it failed. Reload to sail again.", error);
    else showFailure("The graphics stopped", `The browser lost the graphics device. Reload to sail again.${drawnPicture === "realistic" ? " If it happens again, choose the simple picture in the settings." : ""}`, error);
  };

  let shownRun = "";
  function showRun([aboard, earned, cargoShare, waterShare, full, , breath, traderEastM, traderNorthM, viewHeightM, aground, leaks, rising, unattended, pushing, ashore, heavy, mended, damaged]: Iterable<number>): void {
    rowButton.style.setProperty("--breath", breath!.toFixed(2));
    // The mark stands near the edge of the view, clear of the hold and the
    // buttons, while the trader is beyond that, and by the trader while the hold
    // is full.
    const { clientWidth: width, clientHeight: height } = gameCanvas;
    const x = traderEastM! * height / viewHeightM!, y = -traderNorthM! * height / viewHeightM!;
    const beyond = Math.max(Math.abs(x) / (width / 2 - 40), Math.abs(y) / (height / 2 - (y < 0 ? 84 : 120)));
    traderMark.hidden = beyond < 1 && !full;
    traderMark.style.translate = `calc(${x / Math.max(beyond, 1)}px - 50%) calc(${y / Math.max(beyond, 1)}px - 50%)`;
    const traderM = Math.round(Math.hypot(traderEastM!, traderNorthM!));
    if (shownRun === (shownRun = [aboard, earned, waterShare!.toFixed(2), full, aground, leaks, rising, unattended, pushing, ashore, heavy, mended, damaged, traderM, lastInput].join(" "))) return;
    runFinish.hidden = !aground;
    throwButton.hidden = !aboard;
    rowButton.lastElementChild!.textContent = aground || pushing ? "Push off" : "Row";
    traderMark.classList.toggle("wanted", Boolean(full));
    traderMark.lastElementChild!.textContent = full ? `Sell here · ${traderM} m` : `${traderM} m`;
    const [rowKey, throwKey] = { keys: ["Space", "E"], gamepad: ["RT", "X"], touch: ["", ""] }[lastInput];
    rowButton.firstElementChild!.textContent = rowKey!;
    throwButton.firstElementChild!.textContent = throwKey!;
    runCoins.textContent = coins(earned!);
    runTrouble.textContent = mended ? damaged ? "Being mended" : "Hull mended"
      : leaks ? unattended ? "Holed, nobody bailing" : "Holed, filling"
      : ashore ? "Pushing ashore" : heavy ? "Too heavy to push" : pushing ? "Crew pushing"
      : waterShare! > .02 ? unattended ? "Nobody bailing" : rising ? "Taking on water" : "Crew bailing"
      : aground ? "Aground" : full ? "Hold full" : aboard ? `+${aboard} aboard` : "";
    runCargo.style.width = `${100 * cargoShare!}%`;
    runWater.style.width = `${100 * waterShare!}%`;
    runHold.ariaValueNow = String(Math.round(100 * (cargoShare! + waterShare!)));
    runHold.ariaValueText = [runCoins.textContent, runTrouble.textContent].filter(Boolean).join(", ");
  }

  function frame(timeMs: number): void {
    if (pageEnded) return;
    const elapsedSeconds = (timeMs - previousTimeMs) / 1000;
    previousTimeMs = timeMs;
    noticeSleep();
    // Quick frames in a row prove a display faster than 60 Hz. Slow ones prove
    // nothing, because browsers call less often while the graphics chip is busy.
    if (quickFrames < 30) {
      quickFrames = elapsedSeconds < .014 ? quickFrames + 1 : 0;
      if (quickFrames === 30) updateGraphicsForm();
    }
    try {
      const orders = helm.orders(inputEnabled() && stickActs() ? stick() : undefined);
      game.set_player_input(...orders);
      const buttons = inputEnabled() ? firstGamepad()?.buttons : undefined;
      const rows = heldActions.has("Space") || heldActions.has("row") || (buttons?.[7]?.pressed ?? false);
      const throws = heldActions.has("KeyE") || heldActions.has("throw") || (buttons?.[2]?.pressed ?? false);
      game.set_salvage_actions(rows, throws);
      rowButton.classList.toggle("held", rows);
      throwButton.classList.toggle("held", throws);
      hintSteering(inputEnabled(), orders.some(Boolean));
      // The run, unlike the match, waits while the menu is open.
      const salvageWaits = currentState === "salvaging" && Boolean(menuButton.hidden);
      // The programs are built by now, and without a connection nothing is drawn, but
      // the first pictures can still end the page.
      const state = game.session_state(), waits = state === "connecting" || state in troubles;
      if (realisticStarts && waits !== startWaits) {
        startWaits = waits;
        markRealisticStart(true);
      }
      game.frame(elapsedSeconds, Math.min(elapsedSeconds, (Date.now() - wokenMs) / 1000), salvageWaits);
      updateSession();
      if (currentState === "salvaging") showRun(game.salvage_state()!);
      if (currentState === "returning") seekBoat(timeMs);
      if (currentState in troubles && timeMs >= retryAtMs) reconnect();
      // Only before anyone sails, so the picture never changes under a player.
      sailed ||= atSea();
      if (!sailed && game.raise_default_quality(savedGraphics.toString(), graphicsOverrides.toString())) updateGraphicsForm();
      if (!tooSlow && game.phone_is_too_slow()) {
        tooSlow = true;
        rememberSlowGraphics();
      }
      showPictureChange();
      const connected = ["ready", "crowded", "playing", "returning", "dead", "joining", "leaving", "salvaging", "salvaged"].includes(currentState);
      if (sailWhenReady && document.hasFocus() && (currentState === "ready" || currentState === "dead") && !editingName()) submit();
      audio.setActive(connected);
      if (audio.due(timeMs)) audio.update(game.sound_scene(timeMs / 1000, audio.playbackEpoch, salvageWaits));
      if (timeMs >= nextRosterMs) { updatePlayers(); nextRosterMs = timeMs + 250; }
      if (!settings.hidden) {
        graphicsDrawn.textContent = game.drawn_resolution().join(" × ");
        if (devicePixelRatio !== shownPixelRatio) updateGraphicsForm();
      }
      const frames = game.presented_frames();
      // The first pictures take memory too, and a browser may end the page only some
      // frames later. `PROOF_FRAMES` in web.rs is as many.
      if (realisticStarts && frames >= 30) markRealisticStart(false);
      // Another picture counts from zero.
      const drawn = frames !== lastPresentedFrames;
      if (drawn) helm.showRudder(game.rudder_angle_rad());
      if (connected) {
        if (!document.hidden && drawn) {
          if (!fpsStart || frames < fpsStart.frames) fpsStart = { timeMs, frames };
          else if (timeMs - fpsStart.timeMs >= 1000) {
            const rate = (frames - fpsStart.frames) * 1000 / (timeMs - fpsStart.timeMs);
            fps.textContent = `${rate < 1 ? rate.toPrecision(1) : Math.round(rate)} FPS`;
            fps.hidden = false;
            fpsStart = { timeMs, frames };
          }
        }
        const width = game.scale_bar_width_px();
        if (drawn && Number.isFinite(width) && width > 0) {
          scale.hidden = false; scaleLabel.textContent = game.scale_bar_label(); scaleLine.style.width = `${width}px`;
        }
      } else {
        fpsStart = undefined;
        fps.hidden = true;
      }
      lastPresentedFrames = frames;
    } catch (error) { stopGame(error); return; }
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
} catch (error) {
  stopGame(error);
}
