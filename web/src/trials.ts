/** A feature that isn't finished or decided, for trying out in the published game. */
export interface Trial {
  name: string;
  /** What trying it should answer. */
  question: string;
  /** The day it began, as YYYY-MM-DD. */
  begun: string;
}

/**
 * Every trial there is. The key turns it on in an address, as in `?trial=key`.
 * It is one lowercase word and never used again, because devices keep the names
 * of ended trials and would start the new one unasked.
 *
 * The page asks `trialOn(key)` in one place, to remove a button or to pass the
 * engine an argument, and most of the trial lives in files of its own. Those
 * files, and every name that other files use, join the key and `trial`: for the
 * key `night` that is `night-trial.wgsl`, `night_trial` or `NIGHT_TRIAL`.
 *
 * The server and other players don't know who tries what, so a trial can't
 * change the match's world, physics or messages. Other players' shader programs
 * stay the same too: a shared shader asks a constant that is false unless the
 * trial sets it before the shader is built.
 *
 * A trial ends when it becomes part of the game or is dropped:
 * 1. Delete its entry here, then what the page's build names, down to the
 *    engine's parameter.
 * 2. If it is dropped, delete its own files, then what Rust names.
 * 3. Remove or rename what `git grep -iE 'night.?trial'` still finds, with its
 *    key. Compilers don't report HTML, styles, shader code or engine methods
 *    without a caller.
 */
export const trials = {
  simple: {
    name: "Simple graphics",
    question: "Can you sail and fight as well with plain shapes, and do they start and run well on a weak phone? Most graphics settings don’t affect them.",
    begun: "2026-12-24",
  },
  night: {
    name: "Clearer night",
    question: "Can you make out coasts and unlit boats, and does it still feel like night?",
    begun: "2026-12-24",
  },
  bright: {
    name: "Brighter daylight",
    question: "Does a sunny day look as bright as you remember one, and do snow, sails and foam keep their shapes?",
    begun: "2026-12-25",
  },
  surf: {
    name: "Surf on beaches",
    question: "Do waves that break on sandy beaches, and the dark wet sand they leave, look right and still run smoothly? Boats don’t feel them yet.",
    begun: "2026-12-25",
  },
} satisfies Record<string, Trial>;
