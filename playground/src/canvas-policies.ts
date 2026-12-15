export const canvasPolicies: Record<string, { label: string; description: string }> = {
  "angle-canvas": {
    label: "Angle then canvas",
    description: "Changes sail angle first and gathers canvas when angle alone cannot give the requested drive.",
  },
  strict: {
    label: "Strict canvas cap",
    description: "Gathers canvas to reserve enough torque to move or hold the loaded boom.",
  },
  tapered: {
    label: "Tapered canvas cap",
    description: "Gathers progressively as the sailor pushes harder against the loaded boom.",
  },
  "strict-hold-side": {
    label: "Strict cap + hold side",
    description: "Keeps the boom on its current side while backing close to headwind when that side can still drive astern.",
  },
  "strict-retained-side": {
    label: "Strict cap + retained side",
    description: "Keeps the chosen side while backing. Switches when only the other side can drive astern.",
  },
};
