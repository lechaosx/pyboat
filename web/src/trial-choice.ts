import { trials, type Trial } from "./trials";

const storageKey = "trials";

/**
 * This page's address with other parameters for the trials. The engine reads the
 * rest undecoded, so it stays as written; `URLSearchParams` would encode it.
 */
function address(...trialParameters: string[]): string {
  const others = location.search.slice(1).split("&").filter(parameter => parameter && !parameter.startsWith("trial="));
  const search = [...others, ...trialParameters].join("&");
  return location.pathname + (search && `?${search}`);
}

const named = new URLSearchParams(location.search).get("trial");
let chosen = named ?? "";
try {
  if (named === null) chosen = localStorage.getItem(storageKey) ?? "";
  else {
    localStorage.setItem(storageKey, named);
    // Otherwise the address would undo every later choice on a reload.
    history.replaceState(null, "", address());
  }
} catch { /* Without storage the choice stays in the address. */ }
const on = new Set(chosen.split(","));

/** Whether this page runs with the trial. The answer never changes while it is open. */
export const trialOn = (key: keyof typeof trials): boolean => on.has(key);

const section = document.querySelector<HTMLElement>("#trial-settings")!;
const reload = document.querySelector<HTMLButtonElement>("#trial-reload")!;
const boxes = Object.entries<Trial>(trials).map(([key, { name, question, begun }]) => {
  const row = document.createElement("label"), box = document.createElement("input"), text = document.createElement("span"), hint = document.createElement("span");
  row.className = "switch";
  hint.className = "hint";
  hint.textContent = `${question} Since ${new Date(begun).toLocaleDateString("en", { dateStyle: "long", timeZone: "UTC" })}.`;
  text.append(name, hint);
  box.type = "checkbox";
  box.name = key;
  box.defaultChecked = on.has(key);
  box.ariaLabel = name;
  box.ariaDescription = hint.textContent;
  row.append(box, text);
  reload.before(row);
  return box;
});
section.hidden = !boxes.length;
section.addEventListener("change", () => { reload.hidden = boxes.every(box => box.checked === box.defaultChecked); });
reload.addEventListener("click", () => location.replace(address(`trial=${boxes.filter(box => box.checked).map(box => box.name).join(",")}`)));
