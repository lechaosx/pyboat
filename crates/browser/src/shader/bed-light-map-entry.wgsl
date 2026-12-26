// The bed-light map: the Sun's light on the bed per unit of level water's,
// then that light as the boats and the kelp leave it. Each frame a grid of
// the bed's points over the map draws each point where its sunbeam lands
// after refracting through the drawn waves, and each cell adds its own area
// over its landed area there, so the light the waves focus adds up into
// caustics, as Evan Wallace's WebGL Water (2011) gathers it; each texel also
// keeps the share of that light the boats leave where its beams entered and
// the kelp where they crossed its canopy. Bands of grid rows whose beds can
// show neither caustics nor a shadow take level water's light. The finest
// level is cleared every frame; while no band shows either, nothing is drawn
// on it, the mips keep what an earlier frame left, and the scene reads none
// of the map (`bed_light_drawn`).

// Grid vertices along each side of the patch one bake read classifies. Keep
// synchronized with `PATCH` in bed_light.rs.
const BED_LIGHT_PATCH: u32 = 4u;
// Little enough that no cell of level water folds.
const BED_LIGHT_SCATTER: f32 = 0.3;

// The view centre's conditions, which the whole map takes.
struct BedLightFrame {
    // The direction to the Sun, then the water's height.
    sun_and_water: vec4<f32>,
    // The slope of each drawn tile octave, the wind sea's significant height
    // in deep water, the slope per axis no pixel draws, then the sea's peak
    // wavenumber.
    waves: vec4<f32>,
};

// The map's draws, as indirect draw arguments, then a count and whether the
// map gathers caustics, which the scene reads with the strips' instances
// (`bed_light_drawn`, `bed_light_shows_caustics`).
struct BedLightDraws {
    // Once any band is drawn, the bands where neither caustics nor a shadow
    // show, one quad of level water's light each.
    level_vertices: u32,
    level_instances: atomic<u32>,
    level_first_vertex: u32,
    level_first_instance: u32,
    // The rows of the bands where either may, one strip each.
    strip_vertices: u32,
    strip_instances: atomic<u32>,
    strip_first_vertex: u32,
    strip_first_instance: u32,
    // The mip levels, drawn once any band is drawn.
    mip_vertices: u32,
    mip_instances: atomic<u32>,
    mip_first_vertex: u32,
    mip_first_instance: u32,
    bands_without_caustics: atomic<u32>,
    caustics: u32,
};

// The map's grid, as `BedLightMap::new` sets it.
struct BedLightGrid {
    // The map's texels along x and y.
    texels: vec2<u32>,
    // Its texels per grid cell along each axis.
    step: u32,
    // Grid rows per band.
    band_rows: u32,
    // Whether the map gathers caustics.
    caustics: u32,
};

@group(0) @binding(23) var<uniform> bed_light_grid: BedLightGrid;
@group(0) @binding(24) var<storage, read_write> bed_light_frame_out: BedLightFrame;
@group(0) @binding(25) var<storage, read_write> bed_light_draws: BedLightDraws;
@group(0) @binding(26) var<storage, read_write> bed_light_band_marks: array<atomic<u32>>;
// The bands that may hold caustics from the start, the others from the end.
@group(0) @binding(27) var<storage, read_write> bed_light_bands_out: array<u32>;
@group(0) @binding(28) var<storage, read> bed_light_frame: BedLightFrame;
@group(0) @binding(29) var<storage, read> bed_light_bands: array<u32>;

fn bed_light_grid_step() -> u32 {
    return bed_light_grid.step;
}

fn bed_light_band_rows() -> u32 {
    return bed_light_grid.band_rows;
}

fn bed_light_gathers_caustics() -> bool {
    return bed_light_grid.caustics != 0u;
}

fn bed_light_grid_cells() -> vec2<u32> {
    return bed_light_grid.texels / bed_light_grid_step();
}

fn bed_light_grid_bands() -> u32 {
    return bed_light_grid_cells().y / bed_light_band_rows();
}

fn bed_light_texel_m() -> vec2<f32> {
    return bed_light_map_extent_m() / vec2<f32>(bed_light_grid.texels);
}

// The cells' size in the world, which steps four times an octave as the view's
// height changes, so that between steps the vertices keep their places. It
// lies within an eighth of the map's own cells, whose margin about the view
// takes up the difference.
fn bed_light_cell_m() -> f32 {
    let texel = bed_light_texel_m();
    let cell_m = f32(bed_light_grid_step()) * max(texel.x, texel.y);
    let octave_m = ldexp(1.0, i32(floor(log2(cell_m))));
    return 0.25 * round(4.0 * cell_m / octave_m) * octave_m;
}

// The world's pair of cells that holds the camera, on which the grid centres,
// so odd rows stay odd as the camera moves.
fn bed_light_camera_pair() -> vec2<f32> {
    return floor(scene.camera_and_view_m.xy / (2.0 * bed_light_cell_m()));
}

// The camera-relative point `place` cells from the grid's first vertex. The
// large numbers cancel here without rounding: a cell's size has three
// significant bits, so its product with a whole number of pairs fits single
// precision anywhere in the world.
fn bed_light_grid_point_m(place: vec2<f32>) -> vec2<f32> {
    let cell_m = bed_light_cell_m();
    let origin_m = 2.0 * cell_m * bed_light_camera_pair() - scene.camera_and_view_m.xy;
    return origin_m + (place - 0.5 * vec2<f32>(bed_light_grid_cells())) * cell_m;
}

// The camera-relative point of the grid's `vertex`. Each cell takes one light,
// and on shallow beds, where the beams hardly move the cells and the shortest
// tiles change from one to the next, a regular grid's lines show in the
// caustics. So odd rows stand half a cell along x, which makes the cells
// near-equilateral, and a scatter of up to `BED_LIGHT_SCATTER` cells either
// way bends the rows, but for those on which bands meet. The outermost
// vertices stand on the map's edges, so the grid fills it.
fn bed_light_reference_m(vertex: vec2<u32>) -> vec2<f32> {
    let cells = bed_light_grid_cells();
    let key = 2u * vec2<u32>(vec2<i32>(bed_light_camera_pair())) + vertex - cells / 2u;
    let scatter = BED_LIGHT_SCATTER * unpack2x16snorm(hash32(key.x ^ hash32(key.y)));
    let moved = vec2<f32>(
        0.5 * f32(vertex.y & 1u) + scatter.x,
        select(scatter.y, 0.0, vertex.y % bed_light_band_rows() == 0u),
    );
    let edge_m = 0.5 * bed_light_map_extent_m();
    let inner_m = clamp(bed_light_grid_point_m(vec2<f32>(vertex) + moved), -edge_m, edge_m);
    return select(select(inner_m, edge_m, vertex == cells), -edge_m, vertex == vec2<u32>(0u));
}

@compute @workgroup_size(1)
fn bed_light_frame_constants() {
    let camera_m = scene.camera_and_view_m.xy;
    surface_position_m = camera_m;
    let environment = environment_field_sample(camera_m);
    initialize_surface_tide_from_sample(environment.tide);
    initialize_celestial_lighting();
    // As the water above, whose short waves land upwind lays.
    let wind_m_s = resolved_surface_wind_m_s_from_pressure(camera_m, environment.atmosphere.pressure);
    let speed_m_s = land_wind_share(camera_m, wind_m_s) * wave_tile_wind_speed_m_s();
    let drivers = sea_drivers(camera_m);
    let sea = driven_wind_sea(drivers);
    var modes_variance = 0.0;
    if wave_grid_bands() > 0 {
        let modes = wave_grid_sums(vec2<f32>(0.0)).slope_covariance;
        modes_variance = modes.x + modes.y;
    }
    let short_waves = short_wave_slope_variances(
        speed_m_s,
        wave_peak_wavelength_m(sea),
        short_wave_slope_budget(speed_m_s, length(drivers.wind_m_s), modes_variance),
    );
    bed_light_frame_out = BedLightFrame(
        vec4<f32>(sun_light_direction, tide_height_m()),
        vec4<f32>(sqrt(short_waves.x), 4.0 * sqrt(sea.variance_m2), sqrt(0.5 * short_waves.y), sea.peak_wavenumber_per_m),
    );
    bed_light_draws.level_vertices = 6u;
    atomicStore(&bed_light_draws.level_instances, 0u);
    bed_light_draws.strip_vertices = 2u * (bed_light_grid_cells().x + 1u);
    atomicStore(&bed_light_draws.strip_instances, 0u);
    bed_light_draws.mip_vertices = 3u;
    atomicStore(&bed_light_draws.mip_instances, 0u);
    atomicStore(&bed_light_draws.bands_without_caustics, 0u);
    bed_light_draws.caustics = bed_light_grid.caustics;
}

// Whether caustics or a boat's or the kelp's shadow may show anywhere within
// `radius_m` of the bed at camera-relative `reference_m`: the nearest baked
// texel's depth, widened by its slope over that radius both ways, for the
// boats' shadow the beams' entry through level water between the surface and
// that depth, and for the kelp's whether the bake marks its zone there.
fn bed_light_may_show(reference_m: vec2<f32>, radius_m: f32) -> bool {
    let frame = bed_light_frame_out;
    let bed = baked_surface_cell(canonical_world_position(scene.camera_and_view_m.xy + reference_m));
    let sun = frame.sun_and_water.xyz;
    if !bed.valid || sun.z <= 0.0 {
        return false;
    }
    let nearest = select(bed.lower, bed.upper, bed.fraction >= vec2<f32>(0.5));
    let height = textureLoad(baked_height, nearest, scene.baked_surface_level.x, 0);
    let depth_m = frame.sun_and_water.w - height.x;
    let reach_m = length(height.yz) * radius_m;
    let water = depth_m + reach_m > 0.0;
    let caustics = bed_light_gathers_caustics() && water && depth_m - reach_m < caustics_unseen_depth_m();
    let bed_shows = water && depth_m - reach_m < BED_FADES_M.y;
    let kelp = bed_shows && height.w > 0.0 && height.x + reach_m > -KELP_DEEPEST_M.y;
    let coverage = boat_shadow_frame.coverage;
    var shadow = false;
    if coverage.z > 0.0 && bed_shows {
        let level = refracted_beam(sun);
        let half_entry_m = 0.5 * (depth_m + reach_m) * level.xy / level.z;
        let uv = boat_sun_coverage_uv(vec3<f32>(reference_m + half_entry_m, frame.sun_and_water.w), sun);
        let spread_m = radius_m + length(half_entry_m);
        let margin = spread_m * coverage.z;
        let inside = all(uv > vec2<f32>(-margin)) && all(uv < vec2<f32>(1.0 + margin));
        // The coverage map's level as wide as the patch's entries falls below
        // its 8-bit white where a shadow reaches them, but for slivers under
        // one 255th of a texel at that level.
        shadow = inside && boat_sun_coverage(uv, spread_m) < 0.999;
    }
    return caustics || kelp || shadow;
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
    let half = 0.5 * f32(BED_LIGHT_PATCH - 1u);
    let centre_m = bed_light_grid_point_m(vec2<f32>(first) + half);
    // The patch's vertices, as far as `bed_light_reference_m` moves them.
    let reach = half + BED_LIGHT_SCATTER + vec2<f32>(0.5, 0.0);
    if !(bed_light_may_show(centre_m, length(reach) * bed_light_cell_m()) || EVALUATE_ALL_BRANCHES) {
        return;
    }
    let band = first.y / bed_light_band_rows();
    if band < bed_light_grid_bands() {
        atomicOr(&bed_light_band_marks[band], 1u);
    }
    // A band's first row of vertices also corners the band before it.
    if first.y % bed_light_band_rows() == 0u && band > 0u {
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
        let rows = atomicAdd(&bed_light_draws.strip_instances, bed_light_band_rows());
        bed_light_bands_out[rows / bed_light_band_rows()] = id.x;
        atomicStore(&bed_light_draws.mip_instances, 1u);
    } else {
        bed_light_bands_out[bands - 1u - atomicAdd(&bed_light_draws.bands_without_caustics, 1u)] = id.x;
    }
}

// The bands not drawn take level water's light only once any band is drawn,
// since the scene reads none of the map otherwise.
@compute @workgroup_size(1)
fn bed_light_finish_draws() {
    let any = atomicLoad(&bed_light_draws.strip_instances) != 0u;
    atomicStore(
        &bed_light_draws.level_instances,
        select(0u, atomicLoad(&bed_light_draws.bands_without_caustics), any),
    );
}

// The beam that `bed_light_beam` follows to the bed.
struct BedLightBeam {
    landing_m: vec2<f32>,
    // Where the beam that lands there crossed level water's surface, on the
    // boats' coverage map, outside it where no boat shades the bed.
    coverage_uv: vec2<f32>,
    // The share of the beam the kelp's canopy passes where the beam crossed
    // it.
    canopy_lit: f32,
};

// Where the Sun's beam that reaches the bed at camera-relative `reference_m`
// through level water lands through the drawn facet it entered, where its
// caustics may show. Compromises: the view centre's tide, Sun and wind stand
// for the whole map; the drawn slope takes the wave grid and the short-wave
// tiles without the wind sea's bands each pixel sums between them, which tilt
// and shift the caustics but focus them only far below the beds that show
// them; and the grid's own cells do not filter the tiles, so on the
// shallowest beds, where the spread leaves waves shorter than two cells, the
// grid samples them below their wavelength. Filtering them by the cell wipes
// the fine filaments such beds show. Without caustics only the wave grid
// tilts the beam, a compromise: a boat's shadow then moves with the long
// waves but not with the chop, whose focusing would make caustics.
fn bed_light_beam(reference_m: vec2<f32>) -> BedLightBeam {
    let frame = bed_light_frame;
    let sun = frame.sun_and_water.xyz;
    let bed = baked_surface_cell(canonical_world_position(scene.camera_and_view_m.xy + reference_m));
    var depth_m = 0.0;
    var kelp = 0.0;
    var elevation_m = 0.0;
    if bed.valid {
        let height = baked_height_at(bed);
        elevation_m = height.elevation.value;
        depth_m = frame.sun_and_water.w - elevation_m;
        kelp = height.standing;
    }
    // Deeper beams would also stretch cells across the whole map.
    let shows = depth_m > 0.0 && sun.z > 0.0 && depth_m < caustics_unseen_depth_m();
    var landing_m = reference_m;
    let level = refracted_beam(sun);
    let entry_m = reference_m + depth_m * level.xy / level.z;
    var entered_m = entry_m;
    var landed_beam = level;
    if shows || EVALUATE_ALL_BRANCHES {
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
        let layers = select(0u, window.y, bed_light_gathers_caustics());
        for (var slot = 0u; slot < layers; slot++) {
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
        let moved_m = select(reference_m, entry_m - depth_m * beam.xy / beam.z, shows);
        // Without caustics the grid keeps its points, so its bands meet the
        // level ones, and the beam that lands on each entered as far back as
        // the point's own beam moves, to first order, as the long waves tilt
        // neighbouring beams alike.
        let caustics = bed_light_gathers_caustics();
        landing_m = select(reference_m, moved_m, caustics);
        entered_m = select(entry_m - (moved_m - reference_m), entry_m, caustics);
        landed_beam = select(level, beam, shows);
    }
    let boats = boat_shadow_frame.coverage.z > 0.0 && depth_m > 0.0 && sun.z > 0.0;
    let uv = boat_sun_coverage_uv(vec3<f32>(entered_m, frame.sun_and_water.w), sun);
    // The beam that lands at `landing_m` entered `depth_m` along
    // `landed_beam`, so it crossed the canopy where that beam rises through
    // its depth. Compromises: the canopy floats as deep, and sways as far, as
    // the bed's own kelp would; it sways by the excursion above the bed.
    var canopy_lit = 1.0;
    // Beds below the kelp's depths take none of its shadow, as in
    // `lit_scene_surface`.
    let canopy = kelp > 0.0 && -elevation_m < KELP_DEEPEST_M.y && depth_m > 0.0 && sun.z > 0.0;
    // Kelp is drawn only with caustics (`BakedSurface::bake_kelp`).
    if canopy || (bed_light_gathers_caustics() && EVALUATE_ALL_BRANCHES) {
        let density = max(kelp - 1.0, 0.0);
        let sway_m = kelp_hold(density) * kelp_excursion_m(reference_m, frame.waves.y, frame.waves.w, depth_m);
        let drop_m = max(depth_m - kelp_depth_m(density), 0.0);
        let crossing_m = landing_m + kelp_shadow_offset_m(landed_beam, drop_m) - sway_m;
        let world_m = canonical_world_position(scene.camera_and_view_m.xy + crossing_m);
        canopy_lit = select(1.0, 1.0 - baked_kelp_density(world_m), canopy);
    }
    return BedLightBeam(landing_m, select(vec2<f32>(-1.0), uv, boats), canopy_lit);
}

struct BedLightVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) reference_m: vec2<f32>,
    @location(1) coverage_uv: vec2<f32>,
    @location(2) canopy_lit: f32,
};

// A row of a band's cells as one strip, each vertex where its beam lands. It
// starts on the even row of vertices, whose first stands further left, or every
// other strip's triangles would be slivers.
@vertex
fn vertex_bed_light_strip(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance: u32,
) -> BedLightVertex {
    let rows = bed_light_band_rows();
    let row = rows * bed_light_bands[instance / rows] + instance % rows;
    let reference_m = bed_light_reference_m(vec2<u32>(vertex_index / 2u, row + ((vertex_index ^ row) & 1u)));
    let beam = bed_light_beam(reference_m);
    return BedLightVertex(
        vec4<f32>(2.0 * beam.landing_m / bed_light_map_extent_m(), 0.0, 1.0),
        reference_m,
        beam.coverage_uv,
        beam.canopy_lit,
    );
}

// Each cell adds its area over its landed area: the light per unit of level
// water's that its beams bring where they land, then that light as the boats
// leave it where its beam entered and the kelp where it crossed the canopy.
// Half-float blending
// overflows past 65504, so a cell landing on a thousandth of its area, a
// fold's line, loses its excess.
@fragment
fn fragment_bed_light_strip(input: BedLightVertex) -> @location(0) vec4<f32> {
    let along_x = dpdx(input.reference_m);
    let along_y = dpdy(input.reference_m);
    let texel = bed_light_texel_m();
    let ratio = abs(along_x.x * along_y.y - along_x.y * along_y.x) / (texel.x * texel.y);
    let uv = input.coverage_uv;
    var lit = 1.0;
    let inside = all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0));
    if inside || EVALUATE_ALL_BRANCHES {
        lit = select(1.0, boat_sun_coverage(uv, 0.0), inside);
    }
    // Without caustics each cell keeps level water's light.
    let light = select(1.0, min(ratio, 1000.0), bed_light_gathers_caustics());
    return vec4<f32>(light, lit * input.canopy_lit * light, 0.0, 1.0);
}

// A band where neither caustics nor a shadow show, as one quad.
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
    let vertex = vec2<u32>(corner.x * cells.x, bed_light_band_rows() * (band + corner.y));
    return vec4<f32>(2.0 * bed_light_reference_m(vertex) / bed_light_map_extent_m(), 0.0, 1.0);
}

@fragment
fn fragment_bed_light_level() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 1.0, 0.0, 1.0);
}
