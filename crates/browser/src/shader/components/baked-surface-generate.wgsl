// Keep synchronized with `FillRect` and `MAX_FILL_RECTS` in baked_surface.rs.
struct BakedSurfaceFillRect {
    // Column within one longitude lap, then unbounded row, on the level's lattice.
    first_texel: vec2<i32>,
    texels: vec2<u32>,
    first_slot: vec2<u32>,
    spacing_m: vec2<f32>,
    first_invocation: u32,
    level: u32,
    lap_columns: u32,
    padding: u32,
};

struct BakedSurfaceFill {
    rect_count: u32,
    // Whether the bake holds the kelp, which only scenes that draw it read.
    kelp: u32,
    padding: vec2<u32>,
    rects: array<BakedSurfaceFillRect, 16>,
};

@group(2) @binding(0)
var<uniform> baked_surface_fill: BakedSurfaceFill;
@group(2) @binding(1)
var baked_height_output: texture_storage_2d_array<rgba16float, write>;
@group(2) @binding(2)
var baked_color_output: texture_storage_2d_array<rgba8unorm, write>;

// How far the water's seasonal factor strays before every level bakes again.
// Keep synchronized with baked_surface.rs.
const BAKED_SEASON_DRIFT: f32 = 0.2;

struct BakedSurfaceTexel {
    valid: bool,
    level: u32,
    position_m: vec2<f32>,
    spacing_m: f32,
    slot: vec2<u32>,
};

// One invocation per scheduled texel; rects take consecutive invocations.
fn baked_surface_texel(invocation: u32) -> BakedSurfaceTexel {
    var rect = baked_surface_fill.rects[0];
    for (var index = 1u; index < baked_surface_fill.rect_count; index++) {
        if invocation >= baked_surface_fill.rects[index].first_invocation {
            rect = baked_surface_fill.rects[index];
        }
    }
    var texel: BakedSurfaceTexel;
    let local = invocation - rect.first_invocation;
    texel.valid = baked_surface_fill.rect_count > 0u && local < rect.texels.x * rect.texels.y;
    let offset = vec2<u32>(local % rect.texels.x, local / rect.texels.x);
    let column = (u32(rect.first_texel.x) + offset.x) % rect.lap_columns;
    let row = rect.first_texel.y + i32(offset.y);
    texel.position_m = canonical_world_position(vec2<f32>(f32(column), f32(row)) * rect.spacing_m);
    texel.spacing_m = max(rect.spacing_m.x, rect.spacing_m.y);
    texel.level = rect.level;
    texel.slot = (rect.first_slot + offset) % textureDimensions(baked_height_output).xy;
    return texel;
}

struct BakedSurfaceValues {
    // Elevation and its gradient, then the height of the stone, shrub or tree.
    height: vec4<f32>,
    color: vec3<f32>,
    unresolved_slope: f32,
    // The terrain slope that lights the surface, the sand's ripples
    // included, less the elevation's.
    lighting_gradient: vec2<f32>,
    detail_gradient: vec2<f32>,
    wettable_share: f32,
    sediment_share: f32,
    sand_cover: f32,
    // Before its cover breaks up, which kelp's far wider beds average over.
    sand_share: f32,
    snow_rank: f32,
    autumn_color: vec3<f32>,
    snow_detail_scale: f32,
    dormancy_color: vec3<f32>,
    land_ice_amount: f32,
    // Premultiplied by the land ice amount, so it interpolates as a share.
    land_ice: LandIceDetail,
    sea_ice: SeaIceDetail,
    holds_sea_ice: bool,
    kelp: KelpPose,
    // Whether the climate lets kelp grow within shadow reach, then whether
    // the texel holds the kelp in place of the land detail.
    kelp_zone: bool,
    holds_kelp: bool,
};

// The static surface at one position: terrain with land ice, the dry,
// snowless, unseasoned land composition with the factors the scene applies
// for wetness, snow, and seasons, the seabed's sand cover and ripples, the
// land-ice detail, the sea-ice detail, and the kelp's rest pose.
fn baked_surface_values_at(position_m: vec2<f32>, spacing_m: f32) -> BakedSurfaceValues {
    let circle_position = periodic_noise_circle_position_from_canonical(position_m);
    let bedrock = procedural_bedrock_sample_from_circle(position_m, circle_position);
    let climate = surface_climate_sample_at(position_m);
    // The scene reads the composition on land and on the bed beneath water
    // shallow enough to show it. No tide falls 3 m below sea level, so it
    // reads none deeper than that past `baked_bed_reach_m`, including through
    // a neighbouring texel's bilinear stencil.
    let reach_m = 2.0 * length(bedrock.gradient) * spacing_m;
    let composed = bedrock.elevation_m + reach_m > -3.0 - baked_bed_reach_m();
    // Glaciers follow the yearly climate; sea ice follows the season, per
    // pixel. Glaciers cover ground above sea level; the bed beneath water keeps
    // its ground.
    let above_sea = bedrock.elevation_m >= 0.0;
    var iced = bedrock;
    if above_sea || EVALUATE_ALL_BRANCHES {
        iced = land_ice_sample(bedrock, climate, position_m);
    }
    var terrain = bedrock;
    if above_sea {
        terrain = iced;
    }
    var values: BakedSurfaceValues;
    values.height = vec4<f32>(terrain.elevation_m, terrain.gradient, 0.0);
    values.unresolved_slope = 0.0;
    values.lighting_gradient = lit_terrain_gradient(terrain) - terrain.gradient;
    // Sea ice follows the season per pixel and shows where water is below
    // `FLOE_OPEN_WATER_C`, so texels hold its detail where the season, until it
    // has drifted enough to bake again, brings water below that anywhere within
    // the bilinear stencil's reach. Along latitude,
    // coldest water with its maritime anomaly changes by at most the coldest
    // season's slope plus the anomaly scale's slope times the cluster noise's
    // largest magnitude, 1: 1.6 °C per degree near 82.5°, where the scale's
    // polar taper is steepest and the coldest season is flat.
    let stencil_reach_m = 2.0 * spacing_m;
    let maritime_scale = maritime_temperature_scale_c(climate);
    let coldest_water_c = water_temperature_c_at_season(
        climate,
        -sign(climate.seasonal_latitude_factor),
    )
        + maritime_scale * bedrock.cluster.value;
    let reach_c = stencil_reach_m * (
        maritime_scale * length(bedrock.cluster.gradient)
            + 1.7 * 180.0 * scene.inverse_world_size_m.y
    );
    let hemisphere = sign(climate.seasonal_latitude_factor);
    let icy_season = clamp(
        scene.seasonal_phase_factors.w - 2.0 * BAKED_SEASON_DRIFT * hemisphere, -1.0, 1.0);
    let icy_water_c = water_temperature_c_at_season(climate, icy_season) - reach_c;
    let freezes = icy_water_c + maritime_scale * bedrock.cluster.value < FLOE_OPEN_WATER_C;
    // Shallow water and water between islands freeze without the anomaly, which
    // is otherwise warm there.
    let near_islands = bedrock.cluster.value + stencil_reach_m * length(bedrock.cluster.gradient)
        > ICE_HOLDING_ISLANDS_CLUSTER.x;
    let shore_freezes = (bedrock.elevation_m + reach_m > -30.0 || near_islands)
        && icy_water_c + maritime_scale * min(bedrock.cluster.value, 0.0) < FLOE_OPEN_WATER_C;
    // Higher ground stands above the ice, out of the stencil's reach.
    let reaches_ice = bedrock.elevation_m - reach_m < SEA_ICE_HEIGHT_M;
    let holds_sea_ice = reaches_ice && (freezes || shore_freezes);
    let ice_amount = select(0.0, clamp(iced.ice_amount, 0.0, 1.0), above_sea);
    let holds_land_ice = (ice_amount > 0.0 || EVALUATE_ALL_BRANCHES) && landscape_visibility.z > 0.0;
    var ice_micro = TerrainNoiseSample(0.0, vec2<f32>(0.0));
    if holds_sea_ice || holds_land_ice || EVALUATE_ALL_BRANCHES {
        ice_micro = ice_micro_relief_sample(position_m);
    }
    values.holds_sea_ice = holds_sea_ice;
    if holds_sea_ice || EVALUATE_ALL_BRANCHES {
        values.sea_ice = sea_ice_detail_at(
            position_m,
            spacing_m,
            ice_micro,
        );
    }
    if !composed && !EVALUATE_ALL_BRANCHES {
        return values;
    }
    initialize_surface_tide_value();
    let land_surface = material_fractal_value(LAND_SURFACE_NOISE_FIELD, position_m, 96.0, 4u);
    let land_shows = ice_amount < 1.0;
    var ice_detail = LandIceDetail(0.0, vec2<f32>(0.0));
    if holds_land_ice {
        ice_detail = land_ice_detail_at(position_m, land_surface, ice_micro);
    }
    let ice = land_ice_surface(ice_detail);
    values.land_ice = LandIceDetail(ice_amount * ice_detail.grade, ice_amount * ice_detail.gradient);
    var surface = ice;
    if land_shows || EVALUATE_ALL_BRANCHES {
        surface_baking = true;
        covers_broken = true;
        var atmosphere: SurfaceAtmosphereSample;
        atmosphere.climate = climate;
        let land = terrain_surface(
            position_m,
            terrain.elevation_m,
            terrain.gradient,
            terrain.material_elevation_m,
            terrain.material_gradient,
            terrain.coastal_rock_amount,
            terrain.coastal_outcrop_amount,
            terrain.coastal_sediment_amount,
            -1.0e6,
            land_surface,
            atmosphere,
        );
        surface_baking = false;
        let factors = surface_bake_factors;
        let kept = 1.0 - ice_amount;
        surface = select_terrain_surface(
            surface,
            blend_terrain_surface(land, ice, ice_amount),
            land_shows,
        );
        values.wettable_share = kept * factors.wettable_share;
        values.sediment_share = factors.sediment_share;
        values.sand_cover = factors.sand_cover;
        values.sand_share = factors.sand_share;
        // Compromise: sea ice hides the stones low on a shore, however high, so
        // they cast no shadows wherever it can show, even between floes.
        values.height.w = select(
            kept * factors.body_height_m,
            0.0,
            holds_sea_ice && terrain.elevation_m < SEA_ICE_HEIGHT_M,
        );
        values.snow_rank = factors.snow_rank;
        values.autumn_color = kept * factors.autumn_color;
        values.dormancy_color = kept * factors.dormancy_color;
        values.snow_detail_scale = length(factors.snow_detail_gradient)
            / max(length(surface.detail_gradient), 1e-4);
    }
    values.color = surface.color;
    values.unresolved_slope = lit_unresolved_slope(terrain, surface.unresolved_slope);
    // Under water the material elevation and gradient are the broad bed's.
    let ripples = sand_ripple_relief(
        position_m,
        terrain.material_elevation_m,
        terrain.material_gradient,
        (1.0 - ice_amount) * values.sand_cover,
        spacing_m,
    );
    values.lighting_gradient += ripples.gradient;
    values.unresolved_slope = length(vec2<f32>(values.unresolved_slope, ripples.unresolved_slope));
    let warmest_water_c = water_temperature_c_at_season(climate, sign(climate.seasonal_latitude_factor))
        + maritime_scale * bedrock.cluster.value;
    // Texels whose stencil lies wholly below 3 m under sea level, where no
    // tide falls, hold the kelp in the land detail's layer, which only land
    // reads. The kelp thins toward that hold depth over its own shallow
    // fringe's span, as it would toward its shallowest, so no depth contour
    // cuts it, wherever the stencil's reach puts the hold depth at a bake
    // level. Compromise: the fringe lies deeper than the kelp's own, from
    // 3 m down on level beds and deeper on steep ones.
    let kelp = baked_surface_fill.kelp != 0u;
    let hold_depth_m = 3.0 + reach_m;
    values.holds_kelp = kelp && -terrain.elevation_m > hold_depth_m;
    let fringe_m = KELP_SHALLOWEST_M.y - KELP_SHALLOWEST_M.x;
    let suited = select(
        0.0,
        kelp_suitability(
            -terrain.elevation_m,
            1.0 - values.sand_share,
            warmest_water_c,
            coldest_water_c - reach_c < -1.0,
        )
            * smoothstep(hold_depth_m, hold_depth_m + fringe_m, -terrain.elevation_m),
        values.holds_kelp,
    );
    // The water warms and cools by at most `reach_c` over the stencil's reach.
    let zone_c = reach_c * (1.0 + KELP_SHADOW_REACH_M / stencil_reach_m);
    values.kelp_zone = kelp && kelp_climate(warmest_water_c - zone_c, coldest_water_c + zone_c < -1.0) > 0.0;
    if suited > 0.0 || (kelp && EVALUATE_ALL_BRANCHES) {
        // Kelp streams with the waves that cross the bed. Compromise: the
        // climate's waves stand in for the present waves and the current.
        let depth_m = max(-terrain.elevation_m, 0.25);
        let direction = sand_ripple_wave_direction(depth_m, terrain.material_gradient, sand_ripples(depth_m).z);
        values.kelp = kelp_rest_pose(position_m, direction, suited, spacing_m);
    }
    values.detail_gradient = surface.detail_gradient;
    values.land_ice_amount = ice_amount;
    return values;
}

// Sixteen bits, which a wide floe's gentle slope of openness needs.
fn encode_floe_openness(openness: f32) -> vec2<f32> {
    let steps = round(clamp(0.5 * openness, 0.0, 1.0) * 65535.0);
    return vec2<f32>(floor(steps / 256.0), steps % 256.0) / 255.0;
}

// Square-root companding keeps gentle gradients precise in eight bits.
fn encode_detail_gradient(gradient: vec2<f32>, range: f32) -> vec2<f32> {
    let normalized = clamp(gradient / range, vec2<f32>(-1.0), vec2<f32>(1.0));
    return 0.5 + 0.5 * sign(normalized) * sqrt(abs(normalized));
}

@compute @workgroup_size(64)
fn generate_baked_surface(@builtin(global_invocation_id) invocation_id: vec3<u32>) {
    let texel = baked_surface_texel(invocation_id.x);
    if !texel.valid {
        return;
    }
    initialize_baked_surface_generation(texel.position_m, texel.spacing_m);
    let values = baked_surface_values_at(texel.position_m, texel.spacing_m);
    textureStore(
        baked_height_output,
        texel.slot,
        texel.level,
        vec4<f32>(values.height.xyz, select(
            kelp_zone_density(values.kelp_zone, values.kelp.density),
            -values.height.w,
            values.height.w > 0.0 && (values.height.x >= 0.0 || !values.kelp_zone),
        )),
    );
    let layer = BAKED_SURFACE_COLOR_LAYERS * texel.level;
    textureStore(
        baked_color_output,
        texel.slot,
        layer,
        vec4<f32>(values.color, sqrt(clamp(values.unresolved_slope / BAKED_DETAIL_GRADIENT_RANGE, 0.0, 1.0))),
    );
    var detail_or_kelp = vec4<f32>(
            encode_detail_gradient(values.detail_gradient, BAKED_DETAIL_GRADIENT_RANGE),
            values.wettable_share,
            values.snow_rank,
    );
    if values.holds_kelp {
        detail_or_kelp = vec4<f32>(
            values.kelp.density,
            values.kelp.cover,
            0.5 + 0.5 * values.kelp.brightness,
            values.kelp.under,
        );
    }
    textureStore(baked_color_output, texel.slot, layer + 1u, detail_or_kelp);
    // Texels whose land ice amount stores as nonzero hold its detail in place
    // of the autumn colour change, which they give up: land ice forms only
    // far colder in annual mean than autumn colour shows.
    // The sea ice's snow, ponds and floe peaks take the same channels: water
    // freezes only where no autumn colour shows, and where a glacier meets it
    // the glacier's detail stands in for the ice's.
    var seasonal_or_ice = values.autumn_color + 0.5;
    var snow_scale_or_brash = 0.5 * values.snow_detail_scale;
    if values.holds_sea_ice {
        // No pond stands from a share of 0.5 up.
        seasonal_or_ice = vec3<f32>(
            values.sea_ice.snow,
            2.0 * values.sea_ice.pond,
            0.5 * values.sea_ice.peak,
        );
        if values.height.x < 0.0 {
            snow_scale_or_brash = 0.5 * values.sea_ice.brash;
        }
    }
    if values.land_ice_amount >= 0.5 / 255.0 {
        seasonal_or_ice = vec3<f32>(
            values.land_ice.grade,
            encode_detail_gradient(values.land_ice.gradient, BAKED_DETAIL_GRADIENT_RANGE),
        );
    }
    textureStore(
        baked_color_output,
        texel.slot,
        layer + 2u,
        vec4<f32>(seasonal_or_ice, snow_scale_or_brash),
    );
    textureStore(
        baked_color_output,
        texel.slot,
        layer + 3u,
        vec4<f32>(values.dormancy_color + 0.5, values.land_ice_amount),
    );
    textureStore(
        baked_color_output,
        texel.slot,
        layer + 4u,
        vec4<f32>(
            encode_floe_openness(values.sea_ice.openness),
            encode_detail_gradient(values.sea_ice.gradient, BAKED_SEA_ICE_GRADIENT_RANGE),
        ),
    );
    textureStore(
        baked_color_output,
        texel.slot,
        layer + 5u,
        vec4<f32>(
            encode_detail_gradient(values.lighting_gradient, BAKED_LIGHTING_GRADIENT_RANGE),
            values.sand_cover,
            values.sediment_share,
        ),
    );
}
