// The bed-light map: the Sun's light on the bed per unit of level water's.
// Each frame a grid of the bed's points over the map draws each point where
// its sunbeam lands after refracting through the drawn waves, and each cell
// adds its own area over its landed area there, so the light the waves focus
// adds up into caustics, as Evan Wallace's WebGL Water (2011) gathers it.
// Bands of grid rows whose beds cannot show caustics take level water's light.
// The finest level is cleared every frame; while no band holds caustics,
// nothing is drawn on it, the mips keep what an earlier frame left, and the
// scene reads none of the map (`bed_light_shows_caustics`).

// The map's texels per grid cell along each axis. Keep synchronized with
// `GRID_STEP` in bed_light.rs.
const BED_LIGHT_GRID_STEP: u32 = 4u;
// Grid rows per band. Keep synchronized with `BAND_ROWS` in bed_light.rs.
const BED_LIGHT_BAND_ROWS: u32 = 16u;
// Grid vertices along each side of the patch one bake read classifies. Keep
// synchronized with `PATCH` in bed_light.rs.
const BED_LIGHT_PATCH: u32 = 4u;

// The view centre's conditions, which the whole map takes.
struct BedLightFrame {
    // The direction to the Sun, then the water's height.
    sun_and_water: vec4<f32>,
    // The slope of each drawn tile octave, the wind sea's significant height
    // in deep water, the slope per axis no pixel draws, then padding.
    waves: vec4<f32>,
};

// The map's draws, as indirect draw arguments, then a count. The scene reads
// the strips' instances (`bed_light_shows_caustics`).
struct BedLightDraws {
    // Once any band holds caustics, the bands where none show, one quad of
    // level water's light each.
    level_vertices: u32,
    level_instances: atomic<u32>,
    level_first_vertex: u32,
    level_first_instance: u32,
    // The rows of the bands where they may, one strip each.
    strip_vertices: u32,
    strip_instances: atomic<u32>,
    strip_first_vertex: u32,
    strip_first_instance: u32,
    // The mip levels, drawn once any band holds caustics.
    mip_vertices: u32,
    mip_instances: atomic<u32>,
    mip_first_vertex: u32,
    mip_first_instance: u32,
    bands_without_caustics: atomic<u32>,
};

// The map's texels along x and y, then padding.
@group(0) @binding(23) var<uniform> bed_light_texels: vec4<u32>;
@group(0) @binding(24) var<storage, read_write> bed_light_frame_out: BedLightFrame;
@group(0) @binding(25) var<storage, read_write> bed_light_draws: BedLightDraws;
@group(0) @binding(26) var<storage, read_write> bed_light_band_marks: array<atomic<u32>>;
// The bands that may hold caustics from the start, the others from the end.
@group(0) @binding(27) var<storage, read_write> bed_light_bands_out: array<u32>;
@group(0) @binding(28) var<storage, read> bed_light_frame: BedLightFrame;
@group(0) @binding(29) var<storage, read> bed_light_bands: array<u32>;

fn bed_light_grid_cells() -> vec2<u32> {
    return bed_light_texels.xy / BED_LIGHT_GRID_STEP;
}

fn bed_light_grid_bands() -> u32 {
    return bed_light_grid_cells().y / BED_LIGHT_BAND_ROWS;
}

fn bed_light_texel_m() -> vec2<f32> {
    return bed_light_map_extent_m() / vec2<f32>(bed_light_texels.xy);
}

// The camera-relative point of the grid's `vertex`.
fn bed_light_reference_m(vertex: vec2<u32>) -> vec2<f32> {
    return -0.5 * bed_light_map_extent_m()
        + vec2<f32>(vertex) * f32(BED_LIGHT_GRID_STEP) * bed_light_texel_m();
}

@compute @workgroup_size(1)
fn bed_light_frame_constants() {
    let camera_m = scene.camera_and_view_m.xy;
    surface_position_m = camera_m;
    initialize_surface_tide_from_sample(environment_field_sample(camera_m).tide);
    initialize_celestial_lighting();
    let speed_m_s = wave_tile_wind_speed_m_s();
    let sea = wind_sea(speed_m_s);
    var modes_variance = 0.0;
    if wave_grid_bands() > 0 {
        let modes = wave_grid_sums(vec2<f32>(0.0)).slope_covariance;
        modes_variance = modes.x + modes.y;
    }
    let total = cox_munk_slope_variance(speed_m_s);
    let short_waves = short_wave_slope_variances(
        speed_m_s,
        wave_peak_wavelength_m(sea),
        total.x + total.y - modes_variance,
    );
    bed_light_frame_out = BedLightFrame(
        vec4<f32>(sun_light_direction, tide_height_m()),
        vec4<f32>(sqrt(short_waves.x), 4.0 * sqrt(sea.variance_m2), sqrt(0.5 * short_waves.y), 0.0),
    );
    bed_light_draws.level_vertices = 6u;
    atomicStore(&bed_light_draws.level_instances, 0u);
    bed_light_draws.strip_vertices = 2u * (bed_light_grid_cells().x + 1u);
    atomicStore(&bed_light_draws.strip_instances, 0u);
    bed_light_draws.mip_vertices = 3u;
    atomicStore(&bed_light_draws.mip_instances, 0u);
    atomicStore(&bed_light_draws.bands_without_caustics, 0u);
}

// Whether caustics may show anywhere within `radius_m` of the bed at
// camera-relative `reference_m`: the nearest baked texel's depth, widened by
// its slope over that radius both ways.
fn bed_light_may_show(reference_m: vec2<f32>, radius_m: f32) -> bool {
    let frame = bed_light_frame_out;
    let bed = baked_surface_cell(canonical_world_position(scene.camera_and_view_m.xy + reference_m));
    if !bed.valid || frame.sun_and_water.z <= 0.0 {
        return false;
    }
    let nearest = select(bed.lower, bed.upper, bed.fraction >= vec2<f32>(0.5));
    let height = textureLoad(baked_height, nearest, scene.baked_surface_level.x, 0);
    let depth_m = frame.sun_and_water.w - height.x;
    let reach_m = length(height.yz) * radius_m;
    return depth_m + reach_m > 0.0 && depth_m - reach_m < caustics_unseen_depth_m();
}

// One invocation per patch of vertices, which marks every band whose cells
// its vertices corner.
@compute @workgroup_size(8, 8)
fn bed_light_classify(@builtin(global_invocation_id) id: vec3<u32>) {
    let cells = bed_light_grid_cells();
    let first = BED_LIGHT_PATCH * id.xy;
    if any(first > cells) {
        return;
    }
    let step_m = f32(BED_LIGHT_GRID_STEP) * bed_light_texel_m();
    let half = 0.5 * f32(BED_LIGHT_PATCH - 1u);
    let centre_m = -0.5 * bed_light_map_extent_m() + (vec2<f32>(first) + half) * step_m;
    if !(bed_light_may_show(centre_m, half * length(step_m)) || EVALUATE_ALL_BRANCHES) {
        return;
    }
    let band = first.y / BED_LIGHT_BAND_ROWS;
    if band < bed_light_grid_bands() {
        atomicOr(&bed_light_band_marks[band], 1u);
    }
    // A band's first row of vertices also corners the band before it.
    if first.y % BED_LIGHT_BAND_ROWS == 0u && band > 0u {
        atomicOr(&bed_light_band_marks[band - 1u], 1u);
    }
}

// One invocation per band, which lists it for its draw and clears its mark
// for the next frame.
@compute @workgroup_size(64)
fn bed_light_list_bands(@builtin(global_invocation_id) id: vec3<u32>) {
    let bands = bed_light_grid_bands();
    if id.x >= bands {
        return;
    }
    if atomicExchange(&bed_light_band_marks[id.x], 0u) != 0u {
        let rows = atomicAdd(&bed_light_draws.strip_instances, BED_LIGHT_BAND_ROWS);
        bed_light_bands_out[rows / BED_LIGHT_BAND_ROWS] = id.x;
        atomicStore(&bed_light_draws.mip_instances, 1u);
    } else {
        bed_light_bands_out[bands - 1u - atomicAdd(&bed_light_draws.bands_without_caustics, 1u)] = id.x;
    }
}

// The bands without caustics take level water's light only once any band
// holds caustics, since the scene reads none of the map otherwise.
@compute @workgroup_size(1)
fn bed_light_finish_draws() {
    let any = atomicLoad(&bed_light_draws.strip_instances) != 0u;
    atomicStore(
        &bed_light_draws.level_instances,
        select(0u, atomicLoad(&bed_light_draws.bands_without_caustics), any),
    );
}

// Where the Sun's beam that reaches the bed at camera-relative `reference_m`
// through level water lands through the drawn facet it entered, where its
// caustics may show. Compromises: the view centre's tide, Sun and wind stand
// for the whole map; the drawn slope takes the wave grid and the short-wave
// tiles without the wind sea's bands each pixel sums between them, which tilt
// and shift the caustics but focus them only far below the beds that show
// them; and the grid's own cells do not filter the tiles, so on the
// shallowest beds, where the spread leaves waves shorter than two cells, the
// grid samples them below their wavelength. Filtering them by the cell wipes
// the fine filaments such beds show.
fn bed_light_landing_m(reference_m: vec2<f32>) -> vec2<f32> {
    let frame = bed_light_frame;
    let sun = frame.sun_and_water.xyz;
    let bed = baked_surface_cell(canonical_world_position(scene.camera_and_view_m.xy + reference_m));
    var depth_m = 0.0;
    if bed.valid {
        depth_m = frame.sun_and_water.w - baked_height_at(bed).value;
    }
    // Deeper beams would also stretch cells across the whole map.
    let shows = depth_m > 0.0 && sun.z > 0.0 && depth_m < caustics_unseen_depth_m();
    var landing_m = reference_m;
    if shows || EVALUATE_ALL_BRANCHES {
        let level = refracted_beam(sun);
        let entry_m = reference_m + depth_m * level.xy / level.z;
        let sea_height_m = frame.waves.y;
        var gradient = vec2<f32>(0.0);
        if wave_grid_bands() > 0 {
            gradient = depth_limited_height_m(sea_height_m, depth_m) / max(sea_height_m, 1.0e-6)
                * wave_grid_sums(entry_m).gradient;
        }
        // The slopes no pixel draws spread each beam over the bed by `spread_m`
        // per axis, as `underwater_sun_boat_shadow` spreads it, which filters
        // each tile layer as a pixel's footprint filters the waves, by
        // exp(-(k σ)² / 2) at the wavenumber between its octaves: a layer's
        // tile holds 16 of its longer octave's waves and 32 of its shorter;
        // keep synchronized with `TILE_WAVELENGTHS` in wave_tiles.rs. The
        // filter also keeps each cell's landing within a few cells.
        // Compromise: one wavenumber stands for the layer's two octaves.
        let spread_m = (1.0 - sun.z / (WATER_REFRACTIVE_INDEX * level.z)) / (level.z * level.z)
            * frame.waves.z * depth_m;
        let window = wave_tile_window();
        var tiles = vec2<f32>(0.0);
        for (var slot = 0u; slot < window.y; slot++) {
            let wavenumber = 16.0 * sqrt(2.0) * TAU / wave_tile_length_m(window.x + slot);
            let kept = exp(-0.5 * wavenumber * wavenumber * spread_m * spread_m);
            if kept > 0.01 {
                tiles += kept * wave_tile_slope(window.x + slot, slot, entry_m);
            }
        }
        gradient += frame.waves.x * tiles;
        // A facet turned away from the Sun takes none of its beam, which
        // reaches the bed through the level surface.
        let normal = normalize(vec3<f32>(-gradient, 1.0));
        let facet = -refract(-sun, normal, 1.0 / WATER_REFRACTIVE_INDEX);
        let beam = select(level, facet, dot(sun, normal) > 0.0 && facet.z > 0.0);
        landing_m = select(reference_m, entry_m - depth_m * beam.xy / beam.z, shows);
    }
    return landing_m;
}

struct BedLightVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) reference_m: vec2<f32>,
};

// A row of a band's cells as one strip, each vertex where its beam lands.
@vertex
fn vertex_bed_light_strip(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance: u32,
) -> BedLightVertex {
    let row = BED_LIGHT_BAND_ROWS * bed_light_bands[instance / BED_LIGHT_BAND_ROWS]
        + instance % BED_LIGHT_BAND_ROWS;
    let reference_m = bed_light_reference_m(vec2<u32>(vertex_index / 2u, row + (vertex_index & 1u)));
    let landing_m = bed_light_landing_m(reference_m);
    return BedLightVertex(vec4<f32>(2.0 * landing_m / bed_light_map_extent_m(), 0.0, 1.0), reference_m);
}

// Each cell adds its area over its landed area: the light per unit of level
// water's that its beams bring where they land. Half-float blending
// overflows past 65504, so a cell landing on a thousandth of its area, a
// fold's line, loses its excess.
@fragment
fn fragment_bed_light_strip(input: BedLightVertex) -> @location(0) vec4<f32> {
    let along_x = dpdx(input.reference_m);
    let along_y = dpdy(input.reference_m);
    let texel = bed_light_texel_m();
    let ratio = abs(along_x.x * along_y.y - along_x.y * along_y.x) / (texel.x * texel.y);
    return vec4<f32>(min(ratio, 1000.0), 0.0, 0.0, 1.0);
}

// A band where no caustics show, as one quad.
@vertex
fn vertex_bed_light_level(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance: u32,
) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<u32>, 6>(
        vec2<u32>(0u, 0u), vec2<u32>(1u, 0u), vec2<u32>(0u, 1u),
        vec2<u32>(1u, 0u), vec2<u32>(1u, 1u), vec2<u32>(0u, 1u),
    );
    let corner = corners[vertex_index];
    let cells = bed_light_grid_cells();
    let band = bed_light_bands[bed_light_grid_bands() - 1u - instance];
    let vertex = vec2<u32>(corner.x * cells.x, BED_LIGHT_BAND_ROWS * (band + corner.y));
    return vec4<f32>(2.0 * bed_light_reference_m(vertex) / bed_light_map_extent_m(), 0.0, 1.0);
}

@fragment
fn fragment_bed_light_level() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
