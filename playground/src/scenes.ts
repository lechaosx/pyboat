import benchScenarios from "./bench-scenarios.json" with { type: "json" };

// Views worth returning to, by their bench scenario, and the course a dinghy
// starts on where the view is about one.
const known: ReadonlyArray<[id: string, name: string, title: string, course?: number]> = [
  ["boat-shallows", "Dinghy", "A dinghy over a 3 m deep bed", 90],
  ["reef-coast", "Reef coast", "Reef, rocks and beach"],
  ["archipelago-overview", "Islands", "Many islands from high up"],
  ["twilight-sun-moon", "Low Sun", "Low Sun and Moon over an island"],
  ["gale-open-ocean", "Gale", "A strong gale on the open sea"],
  ["storm-rain", "Storm", "Rain on the sea by day"],
  ["polar-ice-edge", "Ice edge", "The ice edge in summer"],
  ["boat-wake", "Wake", "A dinghy in a fresh breeze, ready to run ahead", 90],
];

export type KnownScene = {
  id: string; name: string; title: string; image: string;
  seed: string; x: number; y: number; view: number; time: number; course: number | undefined;
};

export const knownScenes: KnownScene[] = known.map(([id, name, title, course]) => {
  const scenario = benchScenarios.find((scenario) => scenario.id === id)!;
  return {
    id, name, title, course,
    image: new URL(`./scenes/${id}.jpg`, import.meta.url).href,
    seed: scenario.seed,
    x: scenario.cameraM[0]!,
    y: scenario.cameraM[1]!,
    view: scenario.viewHeightM,
    time: scenario.worldTimeSeconds,
  };
});
