fn visual_hash_unit(value: u32) -> f32 {
    return f32(value >> 8u) / 16777216.0;
}

// Two independent units from the low and high halves of a hash.
fn visual_hash_unit_pair(value: u32) -> vec2<f32> {
    return vec2<f32>(vec2<u32>(value & 0xffffu, value >> 16u)) / 65536.0;
}

fn ocean_current_m_s_from_surface(
    position_m: vec2<f32>,
    terrain_cluster: TerrainNoiseSample,
    terrain_elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
    surface_tide: SurfaceTideSample,
) -> vec2<f32> {
    let latitude_rad = radians(surface_latitude_degrees_at(position_m));
    let cluster = terrain_cluster;
    // The open-water envelope and cos² of latitude stand in for basin geometry
    // bounding the gyres.
    let transition = clamp((cluster.value - 0.02) / 0.46, 0.0, 1.0);
    let open_water = 1.0 - transition * transition * (3.0 - 2.0 * transition);
    let open_water_derivative = select(
        -6.0 * transition * (1.0 - transition) / 0.46,
        0.0,
        transition == 0.0 || transition == 1.0,
    );
    let polar_capacity = pow(cos(latitude_rad), 2.0);
    let basin = open_water * polar_capacity;
    let basin_gradient = open_water_derivative * cluster.gradient * polar_capacity
        + vec2<f32>(
            0.0,
            -open_water * sin(2.0 * latitude_rad)
                * surface_latitude_gradient_rad_per_m_at(position_m),
        );
    let basin_squared = basin * basin;
    let basin_squared_gradient = 2.0 * basin * basin_gradient;

    let gyre = spatiotemporal_fractal_sample(
        OCEAN_CURRENT_NOISE_FIELD,
        position_m,
        0.25 * scene.world_size_m.x,
        noise_time(scene.ocean_current_noise_time),
        3u,
        0.5,
    );
    let hemisphere = sin(latitude_rad);
    let hemisphere_gradient_y_per_m =
        cos(latitude_rad) * surface_latitude_gradient_rad_per_m_at(position_m);
    let base_gradient = 5500.0
        * (hemisphere * (basin_squared * gyre.gradient + gyre.value * basin_squared_gradient)
            + vec2<f32>(
                0.0,
                basin_squared * gyre.value * hemisphere_gradient_y_per_m,
            ));

    let pressure = atmosphere.pressure;
    let pressure_envelope = basin_squared * hemisphere;
    let pressure_envelope_gradient = hemisphere * basin_squared_gradient
        + vec2<f32>(0.0, basin_squared * hemisphere_gradient_y_per_m);
    let weather_gradient = 0.006
        * (pressure_envelope * pressure.gradient_m_s
            + pressure.potential_m2_s * pressure_envelope_gradient);

    let tide = ocean_tide_height_sample(atmosphere, surface_tide);
    let tidal_potential_gradient = 1200.0
        * (basin * tide.gradient + tide.value * basin_gradient);
    let current_m_s = rotate_left(base_gradient + weather_gradient) - tidal_potential_gradient;
    return select(vec2<f32>(0.0), current_m_s, tide.value > terrain_elevation_m);
}

fn ocean_forcing_at(position_m: vec2<f32>) -> vec3<f32> {
    let terrain = procedural_terrain_sample(position_m);
    let atmosphere = surface_atmosphere_sample_at(position_m);
    let tide = surface_tide_sample_at(position_m);
    let forcing = ocean_forcing_from_surface(position_m, terrain.elevation_m, atmosphere, tide);
    return vec3<f32>(
        ocean_current_m_s_from_surface(
            position_m,
            terrain.cluster,
            terrain.elevation_m,
            atmosphere,
            tide,
        ),
        combined_sea_height_m(forcing.sea, background_swell(position_m), forcing.water_depth_m),
    );
}

// The land composition records the share of its covers that wet: sand,
// intertidal ground and rock, where no snow covers them; the share of those
// that is sand or intertidal ground; and its unresolved slope, which the
// water above hides in its own. Compromises: vegetation, whose leaves wet
// too, never darkens; and snow, whose wetting a film over a diffuse surface
// does not describe, is left out. While `surface_baking` is set, it takes
// the dry, snowless, unseasoned state and also records how its colour
// responds to autumn and dormancy, so the scene applies their live amounts
// per pixel.
struct SurfaceBakeFactors {
    wettable_share: f32,
    sediment_share: f32,
    sand_cover: f32,
    unresolved_slope: f32,
    // Colour changes at full autumn and at full dormancy, each alone.
    autumn_color: vec3<f32>,
    dormancy_color: vec3<f32>,
    surface_grade: f32,
    snow_detail_gradient: vec2<f32>,
};

var<private> surface_baking: bool = false;
var<private> surface_bake_factors: SurfaceBakeFactors;

// Snow's relief per unit of the micro-relief field's.
const SNOW_MICRO_RELIEF: f32 = 0.22;

fn snow_color(surface_grade: f32) -> vec3<f32> {
    return mix(
        vec3<f32>(0.72, 0.76, 0.77),
        vec3<f32>(0.96, 0.97, 0.96),
        0.55 + 0.20 * surface_grade,
    );
}

fn seasoned_grass_color(color: vec3<f32>, autumn: f32, dormancy: f32) -> vec3<f32> {
    let autumn_color = mix(color, vec3<f32>(0.52, 0.28, 0.04), 0.62 * autumn);
    return mix(autumn_color, vec3<f32>(0.23, 0.22, 0.15), 0.42 * dormancy);
}

fn seasoned_forest_color(
    color: vec3<f32>,
    autumn: f32,
    dormancy: f32,
    canopy_cluster: f32,
) -> vec3<f32> {
    let autumn_color = mix(
        color,
        vec3<f32>(0.62, 0.18, 0.025),
        0.80 * autumn * (0.45 + 0.55 * canopy_cluster),
    );
    return mix(autumn_color, vec3<f32>(0.12, 0.13, 0.10), 0.32 * dormancy);
}

// The covers that grow on rock at the shore and beneath water, as sRGB
// palette colours, with figures read from secondary sources
// (unverified):
// - Kelp, turf algae, and coral, which look alike from above (Hochberg et
//   al. 2003, Remote Sens. Environ. 85, group coral and algae spectrally):
//   linear 0.09, 0.064 and 0.036 in red, green and blue, within the 0.05-0.20
//   at 550 nm Ma et al. (2021, Remote Sens. 13, 1169) retrieve for coral and
//   algae against sand's 0.35-0.50.
// - Fucoids and barnacles across the tides: olive-brown fucoids reflect
//   about 4-8%. Compromise: one mixed colour stands for every shore, where
//   wave exposure trades fucoids for barnacles and mussels (Lewis 1964,
//   The Ecology of Rocky Shores).
// - The littoral fringe's black lichen, Verrucaria (Hydropunctaria) maura,
//   with cyanobacteria: near black, about 4%.
const SUBTIDAL_BIOTA_COLOR = vec3<f32>(0.33, 0.28, 0.21);
const INTERTIDAL_BIOTA_COLOR = vec3<f32>(0.29, 0.27, 0.19);
const SPLASH_LICHEN_COLOR = vec3<f32>(0.22, 0.22, 0.21);

fn terrain_surface(
    position_m: vec2<f32>,
    elevation_m: f32,
    terrain_gradient: vec2<f32>,
    material_elevation_m: f32,
    material_gradient: vec2<f32>,
    coastal_rock_amount: f32,
    coastal_outcrop_amount: f32,
    coastal_sediment_amount: f32,
    water_height_m: f32,
    surface: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> TerrainSurface {
    let land_color_gate = land_material_color_visibility();
    let solid_color_gate = solid_material_color_visibility();
    if material_feature_visibility().x <= 0.0 {
        return TerrainSurface(
            vec3<f32>(0.16, 0.24, 0.12),
            vec2<f32>(0.0),
            0.0,
            vec2<f32>(0.0),
        );
    }
    let slope = length(material_gradient);
    let is_water = elevation_m < water_height_m;
    let bed_unseen = is_water
        && !water_shows_bed(water_height_m - elevation_m, SEAWATER_OPTICS);
    if bed_unseen && !EVALUATE_ALL_BRANCHES {
        return visual_water_surface(position_m, vec3<f32>(0.0), elevation_m, atmosphere);
    }
    // Ground beneath water keeps the composition it has dry, as the bake
    // holds it, without snow or seasons.
    let dry = surface_baking || is_water;

    var micro_height = TerrainNoiseSample(0.0, vec2<f32>(0.0));
    var micro_unresolved = 0.0;
    if landscape_visibility.z > 0.0 {
        micro_height = material_micro_relief_sample(position_m, 2.5);
        micro_unresolved = material_micro_relief_unresolved_slope(2.5);
    }
    let surface_grade = clamp(
        0.5 + landscape_visibility.z
            * (0.40 * surface + 0.22 * micro_height.value),
        0.0,
        1.0,
    );
    var snow_amount = smoothstep(
        0.10,
        0.55,
        local_snow_cover_from_atmosphere(
            material_elevation_m,
            atmosphere,
        ),
    );
    if dry {
        snow_amount = 0.0;
    }
    let snow_surface = TerrainSurface(
        solid_color_gate.y * snow_color(surface_grade),
        SNOW_MICRO_RELIEF * micro_height.gradient,
        SNOW_MICRO_RELIEF * micro_unresolved,
        vec2<f32>(0.0),
    );
    if snow_amount >= 1.0 && !EVALUATE_ALL_BRANCHES {
        return snow_surface;
    }
    var vegetation = 0.0;
    if landscape_visibility.y > 0.0 {
        vegetation = material_fractal_value(
            VEGETATION_NOISE_FIELD,
            position_m,
            1536.0,
            4u,
        );
    }
    // Exposure and alpine rock lines are compressed to the islands' low relief.
    let altitude_exposure = smoothstep(50.0, 200.0, material_elevation_m);
    let rock_slope_threshold = TERRAIN_CLIFF_SLOPE
        * mix(3.0, 0.8, altitude_exposure)
        * mix(0.72, 1.28, smoothstep(-0.45, 0.45, surface));
    let alpine_rock_line_m = 110.0 + 45.0 * vegetation;
    let slope_rock = smoothstep(
        0.65 * rock_slope_threshold,
        1.35 * rock_slope_threshold,
        slope,
    );
    let outcrop_rock = smoothstep(0.05, 0.65, coastal_outcrop_amount);
    let alpine_rock = smoothstep(
        alpine_rock_line_m - 35.0,
        alpine_rock_line_m + 55.0,
        material_elevation_m,
    );
    let coastal_rock = smoothstep(0.10, 0.82, coastal_rock_amount);

    let beach_sediment = smoothstep(0.08, 0.42, coastal_sediment_amount);
    let beach_bottom_m = mix(-0.15, -4.0, beach_sediment);
    let beach_top_m = mix(-0.15, 1.4, beach_sediment);
    let beach_micro_height_m = mix(
        0.42,
        0.10,
        smoothstep(0.25, 0.85, beach_sediment),
    );
    let beach_color = mix(
        vec3<f32>(0.48, 0.43, 0.33),
        vec3<f32>(0.84, 0.76, 0.50),
        clamp(0.18 + 0.62 * beach_sediment + 0.16 * surface_grade, 0.0, 1.0),
    );
    let above_beach_bottom = smoothstep(
        beach_bottom_m - 0.8,
        beach_bottom_m + 0.3,
        material_elevation_m,
    );
    // Below the beach, the bed's slope bares rock only beyond sand's angle of
    // rest, which the bed's sand cover takes, rather than by the land's cliff
    // rule; the two meet across the beach's lower edge.
    let rock_cover = clamp(
        1.0
            - (1.0 - above_beach_bottom * slope_rock)
                * (1.0 - outcrop_rock)
                * (1.0 - alpine_rock)
                * (1.0 - coastal_rock),
        0.0,
        1.0,
    );
    let beach_elevation = above_beach_bottom * (1.0 - smoothstep(
        beach_top_m - 0.2,
        beach_top_m + 1.5,
        material_elevation_m,
    ));
    // Below the beach, sand covers the bed in proportion to the beach's
    // sediment b against the share of time M the waves move it, b / (b + M
    // (1 - b)), where supply from the beach and export by the waves balance:
    // the beach's share where the waves always move it, filling quiet beds,
    // and none on bare rock. The bed takes it across the beach's lower edge.
    // Compromises: supply and export run at equal rates; and reefs and
    // headlands shelter no bed, as the waves have no fetch.
    let sand_mobility = seabed_mobility(-material_elevation_m).x;
    let bed_sand = beach_sediment
        / max(beach_sediment + sand_mobility * (1.0 - beach_sediment), 1e-6);
    // The bed's sand rests on slopes up to its angle of rest, which is the
    // same under water as in air (Carrigy 1970, Sedimentology 14): 30-35° for
    // natural sands, figures taken from the paper's body as others cite it
    // (unverified; Kleinhans et al. 2011 cite it for 25-45° by grain shape).
    let sediment_capacity = clamp(
        beach_sediment * beach_elevation * (1.0 - smoothstep(0.10, 0.30, slope))
            + bed_sand * (1.0 - above_beach_bottom) * (1.0 - smoothstep(0.577, 0.700, slope)),
        0.0,
        1.0,
    );
    // Intertidal ground spans the astronomical tide's reach; ground the tide
    // never uncovers is bare rock where sand leaves it, taking it across the
    // same width as the beach's lower edge.
    let intertidal_ceiling_m = 0.5 * tide_reference_range_m();
    let tidal_capacity = 1.0 - smoothstep(
        intertidal_ceiling_m - 0.2,
        intertidal_ceiling_m + 1.0,
        material_elevation_m,
    );
    let above_intertidal_floor = smoothstep(
        -intertidal_ceiling_m - 0.8,
        -intertidal_ceiling_m + 0.3,
        material_elevation_m,
    );
    let intertidal_grade = clamp(
        0.20 + 0.42 * surface_grade + 0.22 * coastal_rock_amount,
        0.0,
        1.0,
    );
    let intertidal_color = mix(
        vec3<f32>(0.20, 0.22, 0.18),
        vec3<f32>(0.43, 0.40, 0.31),
        intertidal_grade,
    );
    let intertidal_surface = TerrainSurface(
        land_color_gate.z * intertidal_color,
        mix(0.12, 0.28, coastal_rock_amount) * micro_height.gradient,
        mix(0.12, 0.28, coastal_rock_amount) * micro_unresolved,
        vec2<f32>(0.0),
    );
    let beach_surface = TerrainSurface(
        land_color_gate.w * beach_color,
        beach_micro_height_m * micro_height.gradient,
        beach_micro_height_m * micro_unresolved,
        vec2<f32>(0.0),
    );

    // A treeline compressed to the islands' low relief.
    let tree_line = 1.0 - smoothstep(150.0, 250.0, material_elevation_m);
    let forest_amount = smoothstep(-0.18, 0.35, vegetation)
        * tree_line
        * (1.0 - smoothstep(0.04, 0.08, slope));
    var canopy_detail = TerrainNoiseSample(0.0, vec2<f32>(0.0));
    var canopy_unresolved = 0.0;
    var canopy_cluster = 0.0;
    let canopy_visible = forest_amount > 0.0 && landscape_visibility.y > 0.0;
    if canopy_visible || EVALUATE_ALL_BRANCHES {
        canopy_detail = noise_sample_or_zero(material_fractal_sample(
            CANOPY_DETAIL_NOISE_FIELD,
            position_m,
            56.0,
            3u,
        ), canopy_visible);
        canopy_unresolved = select(
            0.0,
            sqrt(material_fractal_unresolved_slope_variance(56.0, 3u, 3u)),
            canopy_visible,
        );
        canopy_cluster = select(0.0, smoothstep(
            -0.22,
            0.38,
            canopy_detail.value + 0.32 * vegetation,
        ), canopy_visible);
    }
    var grass_color = mix(
        vec3<f32>(0.09, 0.24, 0.10),
        vec3<f32>(0.32, 0.38, 0.17),
        0.20 * surface_grade
            + 0.20 * (0.5 + 0.5 * vegetation)
            + 0.18 * (0.5 + 0.5 * micro_height.value)
            + 0.42 * smoothstep(8.0, 150.0, material_elevation_m),
    );
    var forest_color = mix(
        vec3<f32>(0.03, 0.12, 0.06),
        vec3<f32>(0.09, 0.27, 0.11),
        0.18 + 0.34 * canopy_cluster + 0.18 * (0.5 + 0.5 * micro_height.value),
    );
    var autumn = autumn_vegetation_amount_from_anomaly(
        material_elevation_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    var dormancy = vegetation_dormancy_from_anomaly(
        material_elevation_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    if dry {
        autumn = 0.0;
        dormancy = 0.0;
    }
    let unseasoned_grass_color = grass_color;
    let unseasoned_forest_color = forest_color;
    grass_color = seasoned_grass_color(grass_color, autumn, dormancy);
    forest_color = seasoned_forest_color(forest_color, autumn, dormancy, canopy_cluster);
    let forest_visibility = clamp(
        forest_amount
            * canopy_cluster
            * landscape_visibility.y,
        0.0,
        1.0,
    );
    let vegetation_surface = TerrainSurface(
        land_color_gate.x * (1.0 - forest_visibility) * grass_color
            + land_color_gate.y * forest_visibility * forest_color,
        mix(
            0.45 * micro_height.gradient,
            3.5 * canopy_detail.gradient + 0.24 * micro_height.gradient,
            forest_visibility,
        ),
        mix(
            0.45 * micro_unresolved,
            length(vec2<f32>(3.5 * canopy_unresolved, 0.24 * micro_unresolved)),
            forest_visibility,
        ),
        vec2<f32>(0.0),
    );
    let non_rock_cover = 1.0 - rock_cover;
    let sediment_cover = non_rock_cover * sediment_capacity;
    let non_rock_sediment_cover = non_rock_cover - sediment_cover;
    let tidal_cover = non_rock_sediment_cover * tidal_capacity;
    let intertidal_cover = tidal_cover * above_intertidal_floor;
    let bare_rock_cover = rock_cover + tidal_cover - intertidal_cover;
    let vegetation_cover = non_rock_sediment_cover - tidal_cover;
    var rock_surface = vegetation_surface;
    if bare_rock_cover > 0.0 || EVALUATE_ALL_BRANCHES {
        rock_surface = select_terrain_surface(rock_surface, terrain_rock_surface(
            position_m,
            terrain_gradient,
            material_gradient,
            elevation_m,
        ), bare_rock_cover > 0.0);
        // Rock beneath low water takes the brown cover, at every depth the
        // view shows, since water clear enough to show it lights it above what
        // the cover needs; rock across the tide's band takes seaweed and
        // barnacles, and rock above it black lichen as far as the climate's
        // mean wind sea and swell run up a shore of its slope. Lichen fades
        // above the run-up R that 2% of run-up maxima pass as the share that
        // pass a height z above high water, 0.02^((z/R)²). Compromises: lichen
        // covers the rock fully wherever 2% of maxima reach; the maxima are
        // taken as Rayleigh-distributed, as wave heights are; splash, which
        // reaches many metres higher on exposed cliffs, even tens (Lewis
        // 1964), runs up as on the steepest shore Stockdon et al. fitted; and
        // the swell enters at its root-mean-square height, the wind sea at its
        // mean.
        let mean_sea = wave_climate_mean_sea();
        let swell = background_swell_climate(atmosphere.climate.latitude_degrees);
        let run_up_m = wave_run_up_m(
            combined_sea_height_m(mean_sea, swell, OCEAN_FLOOR_DEPTH_M),
            combined_peak_wavelength_m(mean_sea, swell),
            min(slope, STEEPEST_FITTED_SHORE_SLOPE),
        );
        let reach = max(material_elevation_m - intertidal_ceiling_m, 0.0) / run_up_m;
        let lichen = min(pow(0.02, reach * reach - 1.0), 1.0);
        let above_tides = above_intertidal_floor * (1.0 - tidal_capacity);
        rock_surface.color = solid_color_gate.x * (
            (1.0 - above_intertidal_floor) * SUBTIDAL_BIOTA_COLOR
                + above_intertidal_floor * tidal_capacity * INTERTIDAL_BIOTA_COLOR
                + above_tides * lichen * SPLASH_LICHEN_COLOR
        ) + above_tides * (1.0 - lichen) * rock_surface.color;
    }
    let composed_surface = TerrainSurface(
        vegetation_cover * vegetation_surface.color
            + intertidal_cover * intertidal_surface.color
            + sediment_cover * beach_surface.color
            + bare_rock_cover * rock_surface.color,
        vegetation_cover * vegetation_surface.detail_gradient
            + intertidal_cover * intertidal_surface.detail_gradient
            + sediment_cover * beach_surface.detail_gradient
            + bare_rock_cover * rock_surface.detail_gradient,
        vegetation_cover * vegetation_surface.unresolved_slope
            + intertidal_cover * intertidal_surface.unresolved_slope
            + sediment_cover * beach_surface.unresolved_slope
            + bare_rock_cover * rock_surface.unresolved_slope,
        vec2<f32>(0.0),
    );
    surface_bake_factors.wettable_share = (1.0 - vegetation_cover) * (1.0 - snow_amount);
    surface_bake_factors.sediment_share = (sediment_cover + intertidal_cover)
        / max(1.0 - vegetation_cover, 1e-4);
    surface_bake_factors.sand_cover = sediment_cover;
    surface_bake_factors.unresolved_slope = composed_surface.unresolved_slope;
    if surface_baking {
        // Linear in each amount, so their cross term is dropped.
        let grass_share = land_color_gate.x * vegetation_cover * (1.0 - forest_visibility);
        let forest_share = land_color_gate.y * vegetation_cover * forest_visibility;
        surface_bake_factors.autumn_color = grass_share
            * (seasoned_grass_color(unseasoned_grass_color, 1.0, 0.0) - unseasoned_grass_color)
            + forest_share * (
                seasoned_forest_color(unseasoned_forest_color, 1.0, 0.0, canopy_cluster)
                    - unseasoned_forest_color
            );
        surface_bake_factors.dormancy_color = grass_share
            * (seasoned_grass_color(unseasoned_grass_color, 0.0, 1.0) - unseasoned_grass_color)
            + forest_share * (
                seasoned_forest_color(unseasoned_forest_color, 0.0, 1.0, canopy_cluster)
                    - unseasoned_forest_color
            );
        surface_bake_factors.surface_grade = surface_grade;
        surface_bake_factors.snow_detail_gradient = snow_surface.detail_gradient;
    }
    let land_surface = select_terrain_surface(
        blend_terrain_surface(composed_surface, snow_surface, snow_amount),
        snow_surface,
        snow_amount >= 1.0,
    );
    var water_surface: TerrainSurface;
    if (is_water || EVALUATE_ALL_BRANCHES) && !surface_baking {
        water_surface = visual_water_surface(
            position_m,
            select(composed_surface.color, vec3<f32>(0.0), bed_unseen),
            elevation_m,
            atmosphere,
        );
    }
    return select_terrain_surface(land_surface, water_surface, is_water);
}

// Measured wave-ripple fields break their crests at about 0.037 defects per
// ripple length of crest: the median over Jin et al.'s (2020, Geomorphology
// 363, 107229) 42 laboratory fields of their defects per metre of crestline
// times the field's ripple length, taken as 0.69 of its orbital diameter,
// the median ratio of their equilibrium ripples; their quartiles span
// 0.016-0.062. Compromise: fields grown for hours under steady laboratory
// waves stand for beds under the sea's changing waves.
const SAND_RIPPLE_DEFECTS_PER_LENGTH: f32 = 0.0366;

// The width a of the ripple pattern's kernels, exp(-π r²/a²). Its crests fork
// and end at the zeros of the kernels' sum, 1/(2a²) per unit area as for a
// Gaussian field of its spectrum (Berry and Dennis 2000, Proc. R. Soc. A 456),
// which three kernels per cell reach within 2% by Monte Carlo. Crests λ apart
// carry δ/λ² defects per unit area, so a = λ/√(2δ). Compromise: one width
// serves every depth, so the kernel cells stay fixed across the bed: that of
// the table's ripple length 4 m down, which beds from 1 to 64 m deep keep
// within 10%, so their defects run up to 20% denser than measured there, and
// 28% in the shallowest metre.
const SAND_RIPPLE_KERNEL_WIDTH_M: f32 = SAND_RIPPLES[32].x
    / sqrt(2.0 * SAND_RIPPLE_DEFECTS_PER_LENGTH);
// Cells as wide as the radius where kernels fall to 5% of their peak, Lagae
// et al.'s (2009, ACM Trans. Graph. 28) cut, so the 3 × 3 cells around a
// point hold every kernel within it and leave out only kernels weighing less.
const SAND_RIPPLE_CELL_M: f32 = SAND_RIPPLE_KERNEL_WIDTH_M * sqrt(log(20.0) / PI);

// The distance over which the broad bed's depth contours keep their
// direction: λ/2π, over which the island noise's leading octave advances one
// radian, turning its contours. Waves turn toward the contours only across
// the depth the bed's slope gains over it, which fades their turning out on
// level beds. Compromise: real waves turn along their whole path from deep
// water.
const SAND_RIPPLE_CONTOUR_RADIUS_M: f32 = TERRAIN_BROAD_NOISE_WAVELENGTHS_M[TERRAIN_ISLAND_NOISE]
    / TAU;

// The phase of the ripples at `position_m`, of crests across `direction`
// `wavelength_m` apart: phasor noise (Tricard et al. 2019, ACM Trans. Graph.
// 38), the argument of a sum of Gabor kernels of that frequency, so the
// ripples keep their height while their crests fork and end where the
// kernels disagree. Whole cells, no narrower than `SAND_RIPPLE_CELL_M`,
// divide the world's longitude lap, so the pattern wraps with it.
fn sand_ripple_phase(position_m: vec2<f32>, direction: vec2<f32>, wavelength_m: f32) -> f32 {
    let lap_cells = max(1, i32(floor(scene.world_size_m.x / SAND_RIPPLE_CELL_M)));
    let cell_m = vec2<f32>(scene.world_size_m.x / f32(lap_cells), SAND_RIPPLE_CELL_M);
    let base = vec2<i32>(floor(position_m / cell_m));
    let key = noise_key(SAND_RIPPLE_NOISE_FIELD, 1u);
    var sum = vec2<f32>(0.0);
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let cell = base + vec2<i32>(dx, dy);
            var hash = hash32(
                key
                    ^ (u32(positive_mod(cell.x, lap_cells)) * LATTICE_KEY_MULTIPLIERS[0])
                    ^ (u32(cell.y) * LATTICE_KEY_MULTIPLIERS[1]),
            );
            for (var kernel = 0u; kernel < 3u; kernel++) {
                hash = hash32(hash);
                let center_m = (vec2<f32>(cell) + vec2<f32>(
                    f32(hash & 0xffffu),
                    f32(hash >> 16u),
                ) / 65536.0) * cell_m;
                hash = hash32(hash);
                let offset_m = position_m - center_m;
                let weight = exp(
                    -PI * dot(offset_m, offset_m)
                        / (SAND_RIPPLE_KERNEL_WIDTH_M * SAND_RIPPLE_KERNEL_WIDTH_M),
                );
                let phase = TAU * (dot(direction, offset_m) / wavelength_m + f32(hash) / 4294967296.0);
                sum += weight * vec2<f32>(cos(phase), sin(phase));
            }
        }
    }
    return atan2(sum.y, sum.x);
}

// The direction waves cross a bed `depth_m` deep whose broad bed slopes by
// `broad_gradient`, under seas of deep-water peak wavelength
// `wave_length_m`: a seeded storm direction turned toward the depth
// contours by Snell's law, the sine of its angle to their normal in
// proportion to the waves' speed, tanh kh, from the depth the slope gains
// over `SAND_RIPPLE_CONTOUR_RADIUS_M`, with kh by Eckart's approximation.
// Where the storm runs down the slope, the waves turn onshore by the angle
// Snell's law turns waves running along the contours, in proportion to the
// share of their heading along them, so the crests turn continuously as the
// contours turn through the storm direction, and level beds, which turn no
// waves, keep the storm direction on either side. Compromises: one seeded
// storm direction stands for every sea's at that depth; and the turn down
// the slope interpolates, where real waves wrap around the land into its lee.
fn sand_ripple_wave_direction(depth_m: f32, broad_gradient: vec2<f32>, wave_length_m: f32) -> vec2<f32> {
    let angle = TAU * f32(noise_key(SAND_RIPPLE_NOISE_FIELD, 0u)) / 4294967296.0;
    let storm = vec2<f32>(cos(angle), sin(angle));
    let slope = length(broad_gradient);
    let normal = select(vec2<f32>(1.0, 0.0), broad_gradient / slope, slope > 0.0);
    let contour = vec2<f32>(-normal.y, normal.x);
    let deep_wavenumber = TAU / wave_length_m;
    let here = deep_wavenumber * depth_m;
    let entry = deep_wavenumber * (depth_m + slope * SAND_RIPPLE_CONTOUR_RADIUS_M);
    let speed_ratio = min(tanh(here / sqrt(tanh(here))) / tanh(entry / sqrt(tanh(entry))), 1.0);
    let along = dot(storm, contour);
    let across = dot(storm, normal);
    // Angles from the contours' normal.
    let refracted = select(
        atan2(along, across) + (asin(speed_ratio) - 0.5 * PI) * along,
        asin(clamp(speed_ratio * along, -1.0, 1.0)),
        across >= 0.0,
    );
    return cos(refracted) * normal + sin(refracted) * contour;
}

// The slope wave ripples give a bed: the part a lattice of `spacing_m`
// resolves, and the root-mean-square slope of the part too fine for it.
struct SandRipples {
    gradient: vec2<f32>,
    unresolved_slope: f32,
};

// The wave ripples on `sand_cover` of a bed at `elevation_m` whose broad bed
// slopes by `broad_gradient`, as `sand_ripples` sizes them, on a lattice of
// `spacing_m`: crests across the waves of `sand_ripple_wave_direction`, with
// ripples of length λ and height η sloping by up to πη/λ. A lattice
// reconstructs a grating of f cycles per texel bilinearly at sinc²(f) and
// aliases it to 1 - f at sinc²(1 - f), so the ripples fade in over the
// octave above the Nyquist limit, from λ = 2Δ, where the alias matches the
// grating, to 4Δ, where it falls to a ninth of it; the rest of their slope
// stays unresolved. Compromises: the profile is sinusoidal, where real
// ripples have sharper crests; the ripples scale with the share of time a
// sinusoidal tide of the reference range covers the bed, where real flats
// keep ripples through exposure and swash planes them near the waterline.
fn sand_ripple_relief(
    position_m: vec2<f32>,
    elevation_m: f32,
    broad_gradient: vec2<f32>,
    sand_cover: f32,
    spacing_m: f32,
) -> SandRipples {
    let covered = acos(clamp(elevation_m / (0.5 * tide_reference_range_m()), -1.0, 1.0)) / PI;
    let depth_m = max(-elevation_m, 0.25);
    let ripples = sand_ripples(depth_m);
    let slope = sand_cover * covered * PI * ripples.y / ripples.x;
    let resolved = smoothstep(2.0 * spacing_m, 4.0 * spacing_m, ripples.x);
    var relief = SandRipples(vec2<f32>(0.0), slope * sqrt(0.5 * (1.0 - resolved * resolved)));
    if (slope > 0.0 && resolved > 0.0) || EVALUATE_ALL_BRANCHES {
        let direction = sand_ripple_wave_direction(depth_m, broad_gradient, ripples.z);
        let phase = sand_ripple_phase(position_m, direction, ripples.x);
        relief.gradient = resolved * slope * cos(phase) * direction;
    }
    return relief;
}
