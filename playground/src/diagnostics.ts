type MapShader = { name: string; constants?: Record<string, number> };

const atmosphere = (output: number): MapShader =>
  ({ name: "atmosphere_conditions", constants: { ATMOSPHERE_CONDITION_OUTPUT: output } });
const windFlow = (output: number): MapShader =>
  ({ name: "wind_flow", constants: { WIND_FLOW_OUTPUT: output } });
const terrain = (output: number): MapShader =>
  ({ name: "terrain_geometry", constants: { TERRAIN_GEOMETRY_OUTPUT: output } });
const ocean = (output: number): MapShader =>
  ({ name: "water_ocean_forcing", constants: { OCEAN_FORCING_OUTPUT: output } });

// The maps of the world's causes, by the names of the capture tool's
// `--diagnostic`, which also draws the ones only its tests read.
export const mapShaders = {
  surface_air_temperature: { name: "surface_air_temperature" },
  atmosphere_water_vapor: atmosphere(0),
  pressure_full_anomaly: { name: "pressure_anomaly" },
  weather_lift: atmosphere(3),
  weather_low_coverage: atmosphere(4),
  weather_deck_cover: atmosphere(8),
  weather_rain: atmosphere(6),
  wind_surface: { name: "wind_surface_motion" },
  wind_upper: windFlow(0),
  wind_terrain_shelter: { name: "wind_terrain_shelter" },
  terrain_elevation: terrain(0),
  terrain_slope: terrain(1),
  climate_composition: { name: "climate_surface", constants: { CLIMATE_SURFACE_OUTPUT: 1 } },
  material_vegetation: { name: "material_vegetation" },
  water_tide_height: { name: "water_tide_height" },
  water_ocean_current: ocean(0),
  water_significant_wave_height: ocean(1),
  water_wave_direction: ocean(2),
  lighting_cloud_transmittance: {
    name: "lighting_cloud_shadow",
    constants: { CLOUD_SHADOW_OUTPUT: 0 },
  },
  weather_sky_fraction: atmosphere(10),
} satisfies Record<string, MapShader>;

export type MapId = keyof typeof mapShaders;
export type DiagnosticSelection = "scene" | MapId;

export const mapGroups: ReadonlyArray<{ label: string; maps: ReadonlyArray<[MapId, string]> }> = [
  { label: "Weather", maps: [
    ["surface_air_temperature", "Air temperature, ±40 °C"],
    ["atmosphere_water_vapor", "Water in the air, 0–80 g/kg"],
    ["pressure_full_anomaly", "Pressure, ±30 hPa"],
    ["weather_lift", "Rising air"],
    ["weather_low_coverage", "Low cloud"],
    ["weather_deck_cover", "Cloud deck"],
    ["weather_rain", "Rain"],
    ["wind_surface", "Wind at the sea"],
    ["wind_upper", "Wind aloft"],
    ["wind_terrain_shelter", "Shelter from land"],
  ] },
  { label: "Land and climate", maps: [
    ["terrain_elevation", "Height, ±12 m"],
    ["terrain_slope", "Slope"],
    ["climate_composition", "Warmth, snow and ice as red, green and blue"],
    ["material_vegetation", "Plants"],
  ] },
  { label: "Sea", maps: [
    ["water_tide_height", "Tide, ±2 m"],
    ["water_ocean_current", "Current"],
    ["water_significant_wave_height", "Wave height, 0–6 m"],
    ["water_wave_direction", "Wave direction, brighter with height"],
  ] },
  { label: "Light", maps: [
    ["lighting_cloud_transmittance", "Sun through cloud"],
    ["weather_sky_fraction", "Sky seen from the ground"],
  ] },
];
