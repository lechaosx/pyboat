// The static surface kept between frames in a toroidal clipmap on
// world-anchored lattices. Each level holds, per texel, a half-precision layer
// of elevation with land ice, its gradient, and what stands there as in
// `BakedHeight`, then eight-bit layers of the
// dry, snowless, unseasoned land colour, which also colours the bed beneath
// water, and unresolved detail slope;
// the land detail gradient, wettable share, and `snow_rank`; the autumn
// colour change, or on texels with land ice its colour grade and relief, and
// the snow detail scale; the dormancy colour
// change and land ice amount; the sea ice's openness in two channels and its
// relief gradient, wherever the coldest season freezes the water, with its
// snow, ponds and floe peaks in place of the autumn colour change and its
// broken ice in place of the snow detail scale; and the terrain
// slope that lights the surface, less the elevation's, with the sand cover
// and the share of the wettable ground that is sand or intertidal ground;
// and on texels whose stencil lies below the astronomical tide's low water,
// the kelp's rest pose, its brightness encoded from -1 to 1, in place of
// the land detail.
// The scene applies
// tide, sea-ice cover and melt, snow, seasons, water, and
// lighting per pixel.
//
// `scene.baked_surface_grid_m` is the read level's first valid texel centre
// relative to the camera, then its spacing; `scene.baked_surface_texels` is
// that texel's toroidal slot, then the valid extent; `scene.baked_surface_level.x`
// is the level. Positions outside the valid extent compose the surface directly.
// `scene.baked_surface_other_grid_m` and `scene.baked_surface_other_texels`
// hold the other level's rows, whose level is `scene.baked_surface_level.y`.
@group(0) @binding(5)
var baked_height: texture_2d_array<f32>;
@group(0) @binding(6)
var baked_color: texture_2d_array<f32>;

// The gusts over water, from the per-frame environment grid.
fn surface_gust_velocity_m_s(position_m: vec2<f32>, resolved_m_s: vec2<f32>) -> vec2<f32> {
    return surface_gust_velocity_m_s_from_environment_fields(position_m);
}

fn deck_rain_index(position_m: vec2<f32>, atmosphere: SurfaceAtmosphereSample) -> f32 {
    return deck_rain_index_from_environment_fields(position_m);
}

// The share of the wind that land upwind leaves, from the same grid.
fn land_wind_share(position_m: vec2<f32>, wind_m_s: vec2<f32>) -> f32 {
    return land_wind_share_from_environment_fields(position_m);
}

// What raises the sea, from the same grid.
fn sea_drivers(position_m: vec2<f32>) -> SeaDrivers {
    return sea_drivers_from_environment_fields(position_m);
}

struct BakedSurfaceCell {
    valid: bool,
    lower: vec2<u32>,
    upper: vec2<u32>,
    fraction: vec2<f32>,
    spacing_m: vec2<f32>,
};

fn baked_surface_cell(position_m: vec2<f32>) -> BakedSurfaceCell {
    return baked_level_cell(position_m, scene.baked_surface_grid_m, scene.baked_surface_texels);
}

fn baked_level_cell(position_m: vec2<f32>, grid: vec4<f32>, texels: vec4<u32>) -> BakedSurfaceCell {
    let extent = vec2<f32>(texels.zw);
    let size = textureDimensions(baked_height).xy;
    let texel_position = (camera_relative_position_m(position_m) - grid.xy) / grid.zw;
    let texel = floor(texel_position);
    let cell = vec2<u32>(clamp(texel, vec2<f32>(0.0), max(extent - 2.0, vec2<f32>(0.0))));
    let lower = (texels.xy + cell) % size;
    return BakedSurfaceCell(
        all(texel >= vec2<f32>(0.0)) && all(texel + 1.0 < extent),
        lower,
        (lower + 1u) % size,
        clamp(texel_position - texel, vec2<f32>(0.0), vec2<f32>(1.0)),
        grid.zw,
    );
}

struct BakedCorners {
    lower_left: vec4<f32>,
    lower_right: vec4<f32>,
    upper_left: vec4<f32>,
    upper_right: vec4<f32>,
};

fn baked_corners(texture: texture_2d_array<f32>, cell: BakedSurfaceCell, layer: u32) -> BakedCorners {
    return BakedCorners(
        textureLoad(texture, cell.lower, layer, 0),
        textureLoad(texture, vec2<u32>(cell.upper.x, cell.lower.y), layer, 0),
        textureLoad(texture, vec2<u32>(cell.lower.x, cell.upper.y), layer, 0),
        textureLoad(texture, cell.upper, layer, 0),
    );
}

fn baked_bilinear(corners: BakedCorners, fraction: vec2<f32>) -> vec4<f32> {
    return mix(
        mix(corners.lower_left, corners.lower_right, fraction.x),
        mix(corners.upper_left, corners.upper_right, fraction.x),
        fraction.y,
    );
}

// Elevation by bicubic Hermite reconstruction from the baked slopes, with the
// cross derivative estimated from their differences across the cell, then
// what stands there: the kelp's `kelp_zone_density` on beds, and on land the
// height in metres of the stone, shrub or tree, negated.
struct BakedHeight {
    elevation: TerrainNoiseSample,
    standing: f32,
};

fn baked_height_at(cell: BakedSurfaceCell) -> BakedHeight {
    let height = baked_corners(baked_height, cell, scene.baked_surface_level.x);
    let cross = 0.25 * (
        (height.upper_left.y - height.lower_left.y + height.upper_right.y - height.lower_right.y)
            / cell.spacing_m.y
            + (height.lower_right.z - height.lower_left.z + height.upper_right.z
                - height.upper_left.z) / cell.spacing_m.x
    );
    var elevation = terrain_cache_hermite(
        vec4<f32>(height.lower_left.xyz, cross),
        vec4<f32>(height.lower_right.xyz, cross),
        vec4<f32>(height.upper_left.xyz, cross),
        vec4<f32>(height.upper_right.xyz, cross),
        cell.fraction,
        cell.spacing_m,
    );
    let interpolated = baked_bilinear(height, cell.fraction);
    // Light follows the baked slopes alone. Half-precision elevation steps
    // reach 0.25 m above 256 m, more than a fine texel's rise on gentle land,
    // so the Hermite derivative would draw false contours; across an ice shore
    // a cell also spans a cliff that no pixel shows.
    elevation.gradient = interpolated.yz;
    return BakedHeight(elevation, interpolated.w);
}

struct BakedLand {
    color: vec3<f32>,
    unresolved_slope: f32,
    detail_gradient: vec2<f32>,
    wettable_share: f32,
    snow_rank: f32,
    autumn_color: vec3<f32>,
    snow_detail_scale: f32,
    dormancy_color: vec3<f32>,
    land_ice_amount: f32,
    land_ice: LandIceDetail,
};

fn decode_detail_gradient(encoded: vec2<f32>, range: f32) -> vec2<f32> {
    let signed_gradient = 2.0 * encoded - 1.0;
    return range * sign(signed_gradient) * signed_gradient * signed_gradient;
}

fn baked_land_at(cell: BakedSurfaceCell, color: vec4<f32>) -> BakedLand {
    let layer = BAKED_SURFACE_COLOR_LAYERS * scene.baked_surface_level.x;
    let detail = baked_bilinear(baked_corners(baked_color, cell, layer + 1u), cell.fraction);
    let seasonal_corners = baked_corners(baked_color, cell, layer + 2u);
    let seasonal = baked_bilinear(seasonal_corners, cell.fraction);
    let dormancy_corners = baked_corners(baked_color, cell, layer + 3u);
    let dormancy = baked_bilinear(dormancy_corners, cell.fraction);
    // Texels with land ice hold its detail, premultiplied by its amount, in
    // place of the autumn colour change, so each corner's share goes to one.
    let fraction = cell.fraction;
    let ice_weights = vec4<f32>(
        (1.0 - fraction.x) * (1.0 - fraction.y),
        fraction.x * (1.0 - fraction.y),
        (1.0 - fraction.x) * fraction.y,
        fraction.x * fraction.y,
    ) * vec4<f32>(
        vec4<bool>(
            dormancy_corners.lower_left.a > 0.0,
            dormancy_corners.lower_right.a > 0.0,
            dormancy_corners.upper_left.a > 0.0,
            dormancy_corners.upper_right.a > 0.0,
        ),
    );
    let ice_payload = ice_weights.x * seasonal_corners.lower_left.rgb
        + ice_weights.y * seasonal_corners.lower_right.rgb
        + ice_weights.z * seasonal_corners.upper_left.rgb
        + ice_weights.w * seasonal_corners.upper_right.rgb;
    let seasonal_weight = 1.0 - dot(ice_weights, vec4<f32>(1.0));
    // An encoded 0.5 is no relief.
    let ice_detail = ice_payload + vec3<f32>(0.0, 0.5, 0.5) * seasonal_weight;
    let ice_share = 1.0 / max(dormancy.a, 1e-3);
    return BakedLand(
        color.rgb,
        BAKED_DETAIL_GRADIENT_RANGE * color.a * color.a,
        decode_detail_gradient(detail.xy, BAKED_DETAIL_GRADIENT_RANGE),
        detail.z,
        detail.w,
        seasonal.rgb - ice_payload - 0.5 * seasonal_weight,
        2.0 * seasonal.a,
        dormancy.rgb - 0.5,
        dormancy.a,
        LandIceDetail(
            clamp(ice_share * ice_detail.r, 0.0, 1.0),
            ice_share * decode_detail_gradient(ice_detail.gb, BAKED_DETAIL_GRADIENT_RANGE),
        ),
    );
}

// The kelp's rest pose at `position_m`, from the read level, else from the
// other level; none outside both, nor in a cell with a corner whose
// `kelp_zone_density` holds no density: texels whose stencil reaches above
// 3 m below sea level hold the land detail in the kelp's place. Compromise:
// the mat loses the cells at its edges, where it is thinnest.
fn baked_kelp_layer(position_m: vec2<f32>) -> vec4<f32> {
    var cell = baked_surface_cell(position_m);
    var level = scene.baked_surface_level.x;
    if !cell.valid {
        cell = baked_level_cell(position_m, scene.baked_surface_other_grid_m, scene.baked_surface_other_texels);
        level = scene.baked_surface_level.y;
    }
    if !cell.valid {
        return vec4<f32>(0.0);
    }
    let layer = BAKED_SURFACE_COLOR_LAYERS * level + 1u;
    let zone = baked_corners(baked_height, cell, level);
    let kelp = min(min(zone.lower_left.w, zone.lower_right.w), min(zone.upper_left.w, zone.upper_right.w)) > 1.0;
    let pose = baked_bilinear(baked_corners(baked_color, cell, layer), cell.fraction);
    return select(vec4<f32>(0.0, 0.0, 0.5, 0.0), pose, kelp);
}

// The kelp's density at `position_m` from the height layer's
// `kelp_zone_density`, from the read level, else from the other level; none
// outside both.
fn baked_kelp_density(position_m: vec2<f32>) -> f32 {
    var cell = baked_surface_cell(position_m);
    var level = scene.baked_surface_level.x;
    if !cell.valid {
        cell = baked_level_cell(position_m, scene.baked_surface_other_grid_m, scene.baked_surface_other_texels);
        level = scene.baked_surface_level.y;
    }
    if !cell.valid {
        return 0.0;
    }
    return max(baked_bilinear(baked_corners(baked_height, cell, level), cell.fraction).w - 1.0, 0.0);
}

struct BakedSeaIce {
    detail: SeaIceDetail,
    openness_gradient: vec2<f32>,
    brash_gradient: vec2<f32>,
};

fn baked_sea_ice_at(cell: BakedSurfaceCell) -> BakedSeaIce {
    let layer = BAKED_SURFACE_COLOR_LAYERS * scene.baked_surface_level.x;
    let corners = baked_corners(baked_color, cell, layer + 4u);
    let decode = 2.0 * 255.0 / 65535.0 * vec2<f32>(256.0, 1.0);
    let lower = vec2<f32>(dot(corners.lower_left.xy, decode), dot(corners.lower_right.xy, decode));
    let upper = vec2<f32>(dot(corners.upper_left.xy, decode), dot(corners.upper_right.xy, decode));
    let left_right = mix(lower, upper, cell.fraction.y);
    let below_above = vec2<f32>(
        mix(lower.x, lower.y, cell.fraction.x),
        mix(upper.x, upper.y, cell.fraction.x),
    );
    let relief = baked_bilinear(corners, cell.fraction).zw;
    let covers = baked_corners(baked_color, cell, layer + 2u);
    let cover = baked_bilinear(covers, cell.fraction);
    let brash_rise = 2.0 * vec2<f32>(
        mix(
            covers.lower_right.w - covers.lower_left.w,
            covers.upper_right.w - covers.upper_left.w,
            cell.fraction.y,
        ),
        mix(
            covers.upper_left.w - covers.lower_left.w,
            covers.upper_right.w - covers.lower_right.w,
            cell.fraction.x,
        ),
    );
    return BakedSeaIce(
        SeaIceDetail(
            below_above.x + (below_above.y - below_above.x) * cell.fraction.y,
            decode_detail_gradient(relief, BAKED_SEA_ICE_GRADIENT_RANGE),
            cover.x,
            0.5 * cover.y,
            2.0 * cover.z,
            2.0 * cover.w,
        ),
        vec2<f32>(left_right.y - left_right.x, below_above.y - below_above.x) / cell.spacing_m,
        brash_rise / cell.spacing_m,
    );
}

// Patches of whole ice stand in for floes until the bake fills in, since
// cutting floes would slow every pixel of the scene through the registers it
// takes, even where no ice is near.
// Compromise: a boat can meet floes a few frames before they show.
fn composed_floe_at(position_m: vec2<f32>, spacing_m: f32) -> Floe {
    var floe: Floe;
    floe.openness = 0.75 + 0.5 * terrain_simplex_noise_value(
        noise_key(FLOE_WARP_NOISE_FIELD, 0u), position_m, 700.0);
    floe.size_m = LARGEST_FLOE_M;
    floe.inside_m = LARGEST_FLOE_M;
    floe.lead_m = -1e3;
    floe.ridge = -1e3;
    return floe;
}

// The highest body the bake stands on the ground, and the farthest its
// shadow is followed.
const HIGHEST_BODY_M: f32 = 6.8;
const LONGEST_BODY_SHADOW_M: f32 = 9.0;
const BODY_SHADOW_STEPS: u32 = 7u;

// The share of the beam toward `light` that the stones, shrubs and trees around
// `position_m` leave on what stands `height_m` above the ground there.
// Compromises: the ground between them is taken as level; shadows of a low
// Sun end after `LONGEST_BODY_SHADOW_M`; bodies too small for the bake's
// texels cast none, so distant views stand a little too bright; and only the
// Sun's shadows are drawn, and only on land, so stones and trees cast none by
// moonlight or on water.
fn ground_body_light(position_m: vec2<f32>, height_m: f32, light: vec3<f32>) -> f32 {
    let horizontal = length(light.xy);
    let slanted = light.z > 0.0 && horizontal >= 1e-3;
    if !slanted && !EVALUATE_ALL_BRANCHES {
        return 1.0;
    }
    let grid = scene.baked_surface_grid_m;
    let size = textureDimensions(baked_height).xy;
    let relative_m = camera_relative_position_m(position_m);
    let climb = light.z / horizontal;
    let reach_m = min((HIGHEST_BODY_M - height_m) / climb, LONGEST_BODY_SHADOW_M);
    var hidden = 0.0;
    for (var index = 1u; index <= BODY_SHADOW_STEPS; index++) {
        let share = f32(index) / f32(BODY_SHADOW_STEPS);
        let distance_m = reach_m * share * share;
        let texel = round((relative_m + distance_m * light.xy / horizontal - grid.xy) / grid.zw);
        if all(texel >= vec2<f32>(0.0)) && all(texel < vec2<f32>(scene.baked_surface_texels.zw)) {
            // Both terms stay below the size, so one subtraction wraps them.
            let unwrapped = scene.baked_surface_texels.xy + vec2<u32>(texel);
            let slot = select(unwrapped, unwrapped - size, unwrapped >= size);
            let above_m = -textureLoad(baked_height, slot, scene.baked_surface_level.x, 0).w
                - height_m - climb * distance_m;
            // What the beam clears between two steps blurs the edge, which
            // would otherwise show the steps.
            let step_m = reach_m * (2.0 * share + 1.0 / f32(BODY_SHADOW_STEPS)) / f32(BODY_SHADOW_STEPS);
            hidden = max(hidden, smoothstep(0.0, 0.15 + climb * step_m, above_m));
        }
    }
    return select(1.0, 1.0 - 0.9 * hidden, slanted);
}

fn scene_surface_at(
    position_m: vec2<f32>,
    circle_position: vec4<f32>,
    water_height_m: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> SceneSurface {
    let climate = atmosphere.climate;
    // The landform grid's broad elevation bounds the bed: offshore the bed
    // deepens from it, and coastal and land detail vanish. Open water over a
    // bed beyond what anything reads needs no bake. The 2 m margin covers the
    // grid's interpolation.
    let broad_depth_m = -sampled_broad_landform_elevation_m(position_m) - 2.0;
    let bed_depth_m = min(shaped_bed_depth_m(broad_depth_m), OCEAN_FLOOR_DEPTH_M);
    let offshore = broad_depth_m > 0.0;
    var cluster = TerrainNoiseSample(0.0, vec2<f32>(0.0));
    var openness = FLOE_OPEN_WATER;
    if offshore || EVALUATE_ALL_BRANCHES {
        cluster = terrain_broad_noise(TERRAIN_CLUSTER_NOISE, position_m, circle_position);
        openness = sea_ice_openness(climate, cluster.value, -bed_depth_m);
    }
    if offshore && bed_depth_m > baked_bed_reach_m() && openness >= FLOE_OPEN_WATER {
        var bed: TerrainSample;
        bed.elevation_m = -bed_depth_m;
        bed.material_elevation_m = -bed_depth_m;
        bed.bedrock_elevation_m = -bed_depth_m;
        bed.cluster = cluster;
        return composed_scene_surface(
            position_m,
            bed,
            water_height_m,
            atmosphere,
        );
    }
    let cell = baked_surface_cell(position_m);
    if !cell.valid {
        // Compromise: composed directly, here and in the capture tool's
        // `scene_direct`, sand beds lose their ripples, which only the bake
        // holds.
        let terrain = procedural_terrain_sample_with_climate_from_circle(
            position_m,
            circle_position,
            climate,
        );
        return composed_scene_surface(
            position_m,
            terrain,
            water_height_m,
            atmosphere,
        );
    }
    let baked_height = baked_height_at(cell);
    let baked_elevation = baked_height.elevation;
    var elevation = baked_elevation;
    // Sea ice, as in `solid_ice_sample`.
    let below_ice = elevation.value < SEA_ICE_HEIGHT_M;
    if below_ice || EVALUATE_ALL_BRANCHES {
        if !offshore && !EVALUATE_ALL_BRANCHES {
            cluster = terrain_broad_noise(TERRAIN_CLUSTER_NOISE, position_m, circle_position);
        }
        openness = sea_ice_openness(climate, cluster.value, baked_elevation.value);
    }
    let among_ice = below_ice && openness < FLOE_OPEN_WATER;
    var ice: BakedSeaIce;
    if among_ice || EVALUATE_ALL_BRANCHES {
        ice = baked_sea_ice_at(cell);
    }
    let sea_ice = among_ice && ice.detail.openness > openness;
    if sea_ice {
        elevation = TerrainNoiseSample(SEA_ICE_HEIGHT_M, vec2<f32>(0.0));
    }
    let is_land = sea_ice || elevation.value >= water_height_m;
    let bare_land = is_land && !sea_ice;
    // Land and the bed beneath water share the colour and lighting layers,
    // which water reads only where its bed shows.
    let bed_shows = !is_land
        && water_shows_bed(water_height_m - baked_elevation.value, SEAWATER_OPTICS);
    let refracts = bed_view_refracts();
    let refracted = bed_shows && refracts;
    var lit_gradient = elevation.gradient;
    var lighting = vec4<f32>(0.0);
    var detail_jacobian = mat2x2<f32>(vec2<f32>(0.0), vec2<f32>(0.0));
    if bare_land || bed_shows || EVALUATE_ALL_BRANCHES {
        let layer = BAKED_SURFACE_COLOR_LAYERS * scene.baked_surface_level.x + 5u;
        let corners = baked_corners(baked_color, cell, layer);
        lighting = baked_bilinear(corners, cell.fraction);
        lit_gradient = select(
            lit_gradient,
            lit_gradient + decode_detail_gradient(lighting.xy, BAKED_LIGHTING_GRADIENT_RANGE),
            bare_land || bed_shows,
        );
        if refracted || (refracts && EVALUATE_ALL_BRANCHES) {
            // The detail gradient's derivatives along x and y, across the
            // cell from its decoded corners.
            let range = BAKED_LIGHTING_GRADIENT_RANGE;
            let lower_left = decode_detail_gradient(corners.lower_left.xy, range);
            let lower_right = decode_detail_gradient(corners.lower_right.xy, range);
            let upper_left = decode_detail_gradient(corners.upper_left.xy, range);
            let upper_right = decode_detail_gradient(corners.upper_right.xy, range);
            let f = cell.fraction;
            detail_jacobian = mat2x2<f32>(
                mix(lower_right - lower_left, upper_right - upper_left, f.y) / cell.spacing_m.x,
                mix(upper_left - lower_left, upper_right - lower_right, f.x) / cell.spacing_m.y,
            );
        }
    }
    var surface: TerrainSurface;
    if sea_ice || EVALUATE_ALL_BRANCHES {
        surface = sea_ice_surface(
            ice.detail,
            openness,
            ice.openness_gradient,
            sea_ice_melt(climate),
        );
    }
    var color = vec4<f32>(0.0);
    if bare_land || bed_shows || EVALUATE_ALL_BRANCHES {
        let layer = BAKED_SURFACE_COLOR_LAYERS * scene.baked_surface_level.x;
        color = baked_bilinear(baked_corners(baked_color, cell, layer), cell.fraction);
    }
    if !is_land || EVALUATE_ALL_BRANCHES {
        surface = select_terrain_surface(
            surface,
            visual_water_surface(position_m, color.rgb, baked_elevation.value, atmosphere),
            !is_land,
        );
    }
    var bed_unresolved_slope = BAKED_DETAIL_GRADIENT_RANGE * color.a * color.a;
    if refracted || (refracts && EVALUATE_ALL_BRANCHES) {
        // The eye ray, refracted through a drawn facet of slope s, meets the
        // bed (1 - 1/n) d s uphill of the point beneath the pixel, to first
        // order in the slope. The bed is read beneath the pixel; its
        // sand's ripples move there in phase, and the scene reads the
        // bed-light map where the ray meets the bed. The slopes no pixel
        // draws, which hold the drawn waves' variation across the pixel too,
        // spread its rays on the bed by (1 - 1/n) d times their spread. A
        // normal blur of variance σ² keeps e^(-k² σ² / 2) of the ripples'
        // relief, and the slope variance it loses, of the ripples' mean
        // square, joins the bed's unresolved slope, as the pixel takes the
        // mean relief light of the bed it spreads over.
        // Compromises: the camera stands straight above, which leaves out
        // level water's parallax, a uniform shrink of the bed's image by under
        // 1% from the game's camera; the bed's colour, depth and cover stay
        // beneath the pixel, so rock cover does not wobble; and one ripple
        // length sets the blur's share for every detail the relief holds.
        let reach_m = (1.0 - 1.0 / WATER_REFRACTIVE_INDEX) * (water_height_m - baked_elevation.value);
        let offset_m = reach_m * surface.detail_gradient;
        let detail = decode_detail_gradient(lighting.xy, BAKED_LIGHTING_GRADIENT_RANGE);
        let ripples = ripple_phase_shifted_gradient(detail, detail_jacobian, offset_m);
        let seen = mix(detail, ripples.gradient, lighting.z);
        let variance_m2 = 0.5 * reach_m * reach_m * surface.unresolved_slope * surface.unresolved_slope;
        let k = TAU / SAND_RIPPLE_LENGTH_M;
        let kept = exp(-0.5 * k * k * variance_m2);
        lit_gradient = select(lit_gradient, lit_gradient - detail + kept * seen, refracted);
        bed_unresolved_slope = select(
            bed_unresolved_slope,
            sqrt(bed_unresolved_slope * bed_unresolved_slope + (1.0 - kept * kept) * ripples.mean_square),
            refracted,
        );
        bed_view_offset_m = select(vec2<f32>(0.0), offset_m, refracted);
        bed_view_blur_variance_m2 = select(0.0, variance_m2, refracted);
    }
    var wettable = 0.0;
    if bare_land || EVALUATE_ALL_BRANCHES {
        let land = baked_land_at(cell, color);
        let snow_share = smoothstep(
            0.10,
            0.55,
            local_snow_cover_from_atmosphere(elevation.value, atmosphere),
        );
        let snow_amount = ranked_snow(snow_share, land.snow_rank);
        surface = select_terrain_surface(
            surface,
            baked_land_surface(land, elevation.value, snow_amount, atmosphere),
            bare_land,
        );
        wettable = select(0.0, land.wettable_share * (1.0 - snow_amount), bare_land);
    }
    var sand_cover = lighting.z;
    if (among_ice && !is_land) || EVALUATE_ALL_BRANCHES {
        // Compromise: only baked positions draw the ledge and the broken ice.
        // Composed directly, cracks show open water: the scene compiles that
        // composition too, for its stand-in ice, which has neither.
        // Between texels across a crack the slope is not that of a rim.
        let slope = clamp(length(ice.openness_gradient), 1e-5, 0.3);
        let ledge = select(
            vec2<f32>(0.0),
            sea_ice_ledge(
                (openness - ice.detail.openness) / slope,
                ice.detail,
                openness,
            ),
            among_ice && !is_land,
        );
        let covers = ledge.x > 0.0 && water_height_m - ledge.y > elevation.value;
        if covers {
            surface.color = mix(
                select(vec3<f32>(0.0), surface.color, bed_shows),
                solid_material_color_visibility().w * vec3<f32>(0.80, 0.92, 0.95),
                ledge.x,
            );
            elevation.value = water_height_m - ledge.y;
            sand_cover = 0.0;
        }
        let brash = sea_ice_brash(ice.detail, openness);
        if among_ice && !is_land && brash.a > 0.0 {
            surface.color = mix(
                select(vec3<f32>(0.0), surface.color, bed_shows || covers),
                solid_material_color_visibility().w * brash.rgb,
                brash.a,
            );
            // Its last share sinks, as the ledge's does.
            elevation.value = max(elevation.value, water_height_m - 0.05 / brash.a);
            // Pieces stand out of the slush by their worn edges.
            lit_gradient = ice.detail.gradient
                + 0.7 * ice.brash_gradient / (length(ice.brash_gradient) + 2.0);
            sand_cover = 0.0;
        }
    }
    return SceneSurface(
        elevation.value,
        lit_gradient,
        is_land,
        surface,
        wettable,
        lighting.w,
        sand_cover,
        length(baked_elevation.gradient),
        bed_unresolved_slope,
        baked_height.standing,
    );
}

// The baked land composition with the live seasons and `snow_amount` of snow.
fn baked_land_surface(
    baked: BakedLand,
    elevation_m: f32,
    snow_amount: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> TerrainSurface {
    var color = baked.color;
    let autumn = autumn_vegetation_amount_from_anomaly(
        elevation_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    let dormancy = vegetation_dormancy_from_anomaly(
        elevation_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    color += autumn * baked.autumn_color + dormancy * baked.dormancy_color;
    var land = TerrainSurface(
        max(color, vec3<f32>(0.0)),
        baked.detail_gradient,
        baked.unresolved_slope,
        vec2<f32>(0.0),
    );
    // Snow covers only the land share of partial land ice, as in the direct
    // composition, so it blends towards snow beside the ice it leaves bare.
    let snowy = snow_amount > 0.0 && baked.land_ice_amount < 1.0;
    if snowy || EVALUATE_ALL_BRANCHES {
        var cover = TerrainSurface(
            solid_material_color_visibility().y * snow_color(baked.snow_rank),
            baked.snow_detail_scale * baked.detail_gradient,
            // Snow keeps the land's unresolved slope, mostly the terrain's.
            baked.unresolved_slope,
            vec2<f32>(0.0),
        );
        let partial_ice = baked.land_ice_amount > 0.0;
        if partial_ice || EVALUATE_ALL_BRANCHES {
            let ice = land_ice_surface(baked.land_ice);
            cover = select_terrain_surface(
                cover,
                blend_terrain_surface(cover, ice, baked.land_ice_amount),
                partial_ice,
            );
        }
        land = select_terrain_surface(land, blend_terrain_surface(land, cover, snow_amount), snowy);
    }
    return land;
}
