use std::f32::consts::{PI, TAU};

use game::{
    DINGHY_BOOM_ABOVE_SHEER_M, DINGHY_STAY_RADIUS_M, SeaComponents, Waterplane, dinghy_parameters,
    dinghy_stay_anchors_m, hull_wave_fit_of_sea, procedural_ground_elevation_m,
    procedural_water_height_m,
};
use rapier2d_f64::glamx::{Rot2 as Rotation, Vec2 as Vector};
use simulation::{TICKS_PER_SECOND, WorldGeometry};

use crate::{BoatScene, ClothMotion, ClothPose, Windsock, windsock_extension};

// Estimated common attachment region around the painted mast head.
pub const MAST_FITTING_RADIUS_M: f32 = 0.08;

pub const HULL_IMAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/wooden-dinghy-painted.png"));
pub const RIG_IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/boat-rig-painted.png"));
const BOOM_IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/boat-boom-painted.png"));
const STEERING_IMAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/boat-steering-painted.png"));
const RUDDER_IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/boat-rudder-painted.png"));
pub const BOAT_IMAGES: [&[u8]; 5] = [
    HULL_IMAGE,
    RIG_IMAGE,
    BOOM_IMAGE,
    STEERING_IMAGE,
    RUDDER_IMAGE,
];

// Heights from the International Mirror Class Rules 2010/01 (the class
// drawing `dinghy_parameters` cites), unscaled. Compromises: a Mirror's
// heights on the longer, narrower painted hull; one midship sheer height on
// a level hull, ignoring keel rocker.
/// The gunwale above the lowest keel point amidships: the keel's offset from
/// the base line plus D, less 38 mm (rules 1.4.1 and 1.4.3).
pub(crate) const BOAT_SHEER_ABOVE_KEEL_M: f32 = 0.50;
/// The crewed hull's draft with the board up, an estimate from integrating
/// the rule 1.4.3 sections to the 250 kg loaded displacement; the class
/// association's 0.09 m is unladen.
pub(crate) const BOAT_HULL_DRAFT_M: f32 = 0.19;
pub(crate) const COCKPIT_FLOOR_BELOW_SHEER_M: f32 = 0.15;
pub(crate) const THWART_TOP_M: f32 = -0.025;
const FORE_THWART_PX: [(f32, f32); 4] = [
    (1022.0, 276.0),
    (1096.0, 288.0),
    (1096.0, 655.0),
    (1022.0, 666.0),
];
const BOOM_ABOVE_SHEER_M: f32 = DINGHY_BOOM_ABOVE_SHEER_M;
// Estimated bow-staff height above the gunwale.
const WINDSOCK_ABOVE_SHEER_M: f32 = 0.4;

const MAST: [f32; 4] = [634.0, 94.0, 931.0, 394.0];
const BLOCK: [f32; 4] = [110.0, 511.0, 400.0, 665.0];
const ROPE: [f32; 4] = [530.0, 691.0, 982.0, 795.0];
const ROPE_RADIUS_M: f32 = DINGHY_STAY_RADIUS_M;
const CLOTH: [f32; 4] = [48.0, 985.0, 473.0, 1404.0];
const SOCK: [f32; 4] = [509.0, 1085.0, 1017.0, 1338.0];

// Packing corners in order of their last appearance preserves which value
// wins equal-coordinate ties in shadow and scissor extrema.
pub(crate) const QUAD_INDICES: [usize; 6] = [1, 0, 2, 1, 2, 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoatSpriteVertex {
    pub image: usize,
    pub position_m: Vector,
    /// Height above the sheer, in metres.
    pub height_m: f32,
    /// Sail cloth, whose nearest fold hides the folds behind it.
    pub sail: bool,
    pub uv: [f32; 2],
    pub shade: f32,
    pub opacity: f32,
}

fn textured(position_m: Vector, rect: [f32; 4], u: f32, v: f32) -> BoatSpriteVertex {
    BoatSpriteVertex {
        image: 1,
        position_m,
        height_m: 0.0,
        sail: false,
        uv: [
            (rect[0] + (rect[2] - rect[0]) * u) / 1024.0,
            (rect[1] + (rect[3] - rect[1]) * v) / 1536.0,
        ],
        shade: 1.0,
        opacity: 1.0,
    }
}

/// How a boat is drawn: the height above mean sea level of its sheer over
/// the hull's reference point, and the slope its deck takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnBoatPose {
    pub sheer_m: f32,
    pub deck_slope: Vector,
}

/// The drawn pose at `world_time_seconds` of a boat centred at `center_m`
/// heading `heading_rad`, on the sea whose components `sea` holds, or on
/// still water without it, in a scene of pixel footprint `footprint_m`.
/// Afloat, its hull draws its draft below the drawn waves fitted over it;
/// grounded, its keel rests on the ground. Its deck tilts with the whole sea
/// fitted over its hull, filtered as the scene filters the drawn waves.
/// Compromises: the drawn surface leaves out the swell, so the boat rises
/// and falls with the wind sea alone and can ground in a swell trough while
/// drawn afloat; and it tilts with the swell, which the drawn surface does
/// not show. Over deep water of the default world across seven years, that
/// tilt is 1.6° or less nine times in ten, 3.0° at the 99th percentile and
/// at most 6°, moving the hull's corners against the drawn water by 5, 10
/// and at most 21 cm, within its 31 cm freeboard; and the client takes
/// `sea`, the modes' amplitudes, the depth and its breaker limit, at the
/// prediction tick and the hull's reference point, and only the phases at
/// the render clock, where the drawn surface takes all of them per pixel at
/// the render clock.
#[allow(clippy::too_many_arguments)]
pub fn drawn_boat_pose(
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_time_seconds: f64,
    center_m: Vector,
    heading_rad: f64,
    sea: Option<&SeaComponents>,
    footprint_m: f32,
) -> DrawnBoatPose {
    drawn_hull_pose(
        world_geometry,
        match_seed,
        world_time_seconds,
        center_m,
        Waterplane::of_hull(dinghy_parameters().hull, heading_rad),
        sea,
        footprint_m,
        BOAT_HULL_DRAFT_M,
        BOAT_SHEER_ABOVE_KEEL_M,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn drawn_hull_pose(
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_time_seconds: f64,
    center_m: Vector,
    waterplane: Waterplane,
    sea: Option<&SeaComponents>,
    footprint_m: f32,
    draft_m: f32,
    sheer_above_keel_m: f32,
) -> DrawnBoatPose {
    let water_m =
        procedural_water_height_m(world_geometry, match_seed, world_time_seconds, center_m);
    let ground_m =
        procedural_ground_elevation_m(world_geometry, match_seed, world_time_seconds, center_m);
    let (heave_m, deck_slope) = sea.map_or((0.0, Vector::ZERO), |sea| {
        let ticks = world_time_seconds * TICKS_PER_SECOND as f64;
        let tick = ticks.floor();
        let fit = hull_wave_fit_of_sea(
            world_geometry,
            match_seed,
            tick as u64,
            (ticks - tick) as f32,
            center_m,
            sea,
            waterplane,
            f64::from(footprint_m),
        );
        (fit.wind_sea.height_m as f32, fit.sea.slope.as_vec2())
    });
    DrawnBoatPose {
        sheer_m: (water_m + heave_m - draft_m).max(ground_m) + sheer_above_keel_m,
        deck_slope,
    }
}

/// The point `offset_m` from a deck's pivot along the deck, and `height_m`
/// above it, once the deck tilts to `slope`: rotated by the least rotation
/// that turns the vertical to the deck's normal, as its offset from the
/// pivot and height above it.
pub fn tilted_by_deck(offset_m: Vector, height_m: f32, slope: Vector) -> (Vector, f32) {
    let normal_scale = 1.0 / (1.0 + slope.length_squared()).sqrt();
    let normal = -slope * normal_scale;
    // With w = up × normal, R v = v + w × v + w × (w × v) / (1 + normal·up).
    let turn = Vector::new(normal.x * height_m, normal.y * height_m);
    let rise = -normal.dot(offset_m);
    let fold = 1.0 / (1.0 + normal_scale);
    (
        offset_m + turn + normal * (rise * fold),
        height_m + rise - normal.dot(turn) * fold,
    )
}

const HULL_PAINT_BOUNDS_PX: [f32; 4] = [65.0, 180.0, 1630.0, 760.0];

fn hull_paint_position(scene: &BoatScene) -> impl Fn(f32, f32) -> Vector {
    let stern = (scene.hull_m[7] + scene.hull_m[8]) * 0.5;
    let forward = (scene.hull_m[0] - stern).normalize();
    let port = Vector::new(-forward.y, forward.x);
    let center = (scene.hull_m[0] + stern) * 0.5;
    let length = (scene.hull_m[0] - stern).length();
    let beam = scene
        .hull_m
        .iter()
        .map(|p| (p - center).dot(port).abs())
        .fold(0.0, f32::max)
        * 2.0;
    let [left, top, right, bottom] = HULL_PAINT_BOUNDS_PX;
    move |x_px, y_px| {
        let x = (x_px - (left + right) * 0.5) / (right - left);
        let y = ((top + bottom) * 0.5 - y_px) / (bottom - top);
        center + forward * (x * length) + port * (y * beam)
    }
}

#[cfg(any(target_arch = "wasm32", feature = "playground", test))]
pub(crate) fn lantern_mount(scene: &BoatScene) -> Vector {
    let [_, _, (a_x, a_y), (b_x, b_y)] = FORE_THWART_PX;
    // Leave timber around the foot at the starboard end of the thwart.
    hull_paint_position(scene)(a_x.midpoint(b_x), a_y.midpoint(b_y) - 50.0)
}

pub fn hull_sprite_mesh(scene: &BoatScene) -> Vec<BoatSpriteVertex> {
    let position = hull_paint_position(scene);
    let size = [1671.0, 941.0];
    let vertex = |x_px: f32, y_px: f32, height_m| BoatSpriteVertex {
        image: 0,
        position_m: position(x_px, y_px),
        height_m,
        sail: false,
        uv: [x_px / size[0], y_px / size[1]],
        shade: 1.0,
        opacity: 1.0,
    };

    // Each station follows the painted inner gunwale and the wall's foot.
    // The sprite's alpha still owns the actual outside outline.
    let floor = -COCKPIT_FLOOR_BELOW_SHEER_M;
    let stations = [
        (0.0, 335.0, 335.0, 0.0),
        (123.0, 335.0, 335.0, 0.0),
        (182.0, 314.0, 375.0, floor),
        (433.0, 250.0, 313.0, floor),
        (767.0, 218.0, 274.0, floor),
        (1068.0, 252.0, 307.0, floor),
        (1266.0, 326.0, 379.0, floor),
        (1497.0, 435.0, 470.5, 0.0),
        (1671.0, 470.5, 470.5, 0.0),
    ];
    let rows = stations.map(|(x, rail, deck, height)| {
        [
            vertex(x, 0.0, 0.0),
            vertex(x, rail, 0.0),
            vertex(x, deck, height),
            vertex(x, size[1] - deck, height),
            vertex(x, size[1] - rail, 0.0),
            vertex(x, size[1], 0.0),
        ]
    });
    let mut vertices = Vec::with_capacity((rows.len() - 1) * 30 + 60);
    let bench_bottom_m = THWART_TOP_M - 0.025;
    for corners in [
        [
            (363.0, 286.0),
            (438.0, 276.0),
            (438.0, 665.0),
            (363.0, 656.0),
        ],
        FORE_THWART_PX,
    ] {
        let [a, b, c, d] = corners.map(|(x, y)| vertex(x, y, THWART_TOP_M));
        vertices.extend([a, b, c, a, c, d]);
        // The seat's narrow side casts onto the floor; sample the painted
        // edge along the extrusion to keep the UV map continuous.
        for (a, b) in [(a, b), (b, c), (c, d), (d, a)] {
            let below = |v: BoatSpriteVertex| BoatSpriteVertex {
                height_m: bench_bottom_m,
                ..v
            };
            vertices.extend([a, b, below(b), a, below(b), below(a)]);
        }
    }
    for (a, b) in rows.iter().zip(&rows[1..]) {
        for i in 0..5 {
            vertices.extend([a[i], b[i], b[i + 1], a[i], b[i + 1], a[i + 1]]);
        }
    }
    vertices
}

const SAIL_LENGTH_STEPS: usize = 24;
const SAIL_HEIGHT_STEPS: usize = 12;
const SAIL_GRID_WIDTH: usize = SAIL_LENGTH_STEPS + 1;
pub(crate) const SAIL_GRID_VERTEX_COUNT: usize = SAIL_GRID_WIDTH * (SAIL_HEIGHT_STEPS + 1);
pub(crate) const SAIL_INDICES: [u16; SAIL_LENGTH_STEPS * SAIL_HEIGHT_STEPS * 6] = {
    let mut indices = [0; SAIL_LENGTH_STEPS * SAIL_HEIGHT_STEPS * 6];
    let mut cell = 0;
    while cell < SAIL_LENGTH_STEPS * SAIL_HEIGHT_STEPS {
        let a = (cell / SAIL_LENGTH_STEPS * SAIL_GRID_WIDTH + cell % SAIL_LENGTH_STEPS) as u16;
        let b = a + 1;
        let d = a + SAIL_GRID_WIDTH as u16;
        let c = d + 1;
        // Columns follow flutter's constant-along rulings so triangles do
        // not cut across a fold and expose false opposite-facing slivers.
        let corners = [a, b, c, a, c, d];
        let mut i = 0;
        while i < corners.len() {
            indices[6 * cell + i] = corners[i];
            i += 1;
        }
        cell += 1;
    }
    indices
};

pub fn sail_mesh(scene: &BoatScene, time: f64) -> Vec<BoatSpriteVertex> {
    sail_mesh_with_cloth(scene, time, ClothMotion::new(scene).pose())
}

pub fn sail_mesh_with_cloth(
    scene: &BoatScene,
    time: f64,
    cloth: ClothPose,
) -> Vec<BoatSpriteVertex> {
    let mut grid = Vec::new();
    append_sail_grid(&mut grid, scene, time, cloth);
    if grid.is_empty() {
        return grid;
    }
    SAIL_INDICES
        .iter()
        .map(|&index| grid[usize::from(index)])
        .collect()
}

fn append_sail_grid(
    vertices: &mut Vec<BoatSpriteVertex>,
    scene: &BoatScene,
    time: f64,
    cloth: ClothPose,
) {
    #[cfg(feature = "playground")]
    let canvas = scene.sail_canvas;
    #[cfg(not(feature = "playground"))]
    let canvas = 1.0;
    if canvas == 0.0 {
        return;
    }
    let boom = scene.sail_m[1] - scene.sail_m[0];
    let length = boom.length();
    let normal = Vector::new(-boom.y, boom.x) / length;
    let load = cloth.sail_load;
    // Pressure takes up membrane slack; a flutter floor would keep loaded cloth waving.
    let flutter = 0.12 * cloth.flutter_response * (1.0 - load * load).powi(2);
    let boom_angle = boom.y.atan2(boom.x);
    let twist_angle = (cloth.sail_angle_rad - boom_angle + PI).rem_euclid(TAU) - PI;
    let stern = (scene.hull_m[7] + scene.hull_m[8]) * 0.5;
    let hull_axis = scene.hull_m[0] - stern;
    let forward = hull_axis.normalize();
    let port = Vector::new(-forward.y, forward.x);
    let center = (scene.hull_m[0] + stern) * 0.5;
    let mast_offset = scene.sail_m[0] - center;
    let shroud = dinghy_stay_anchors_m(f64::from(hull_axis.length()))[1].as_vec2();
    let shroud = shroud - Vector::new(mast_offset.dot(forward), mast_offset.dot(port));
    let shroud_length = shroud.length();
    let shroud_direction = Vector::new(-shroud.x, shroud.y) / shroud_length;
    let shroud_at_boom_m =
        shroud_length * scene.sail_luff_m / (scene.sail_luff_m + BOOM_ABOVE_SHEER_M);
    // A triangular main has a vertical luff at the mast and a foot on the boom.
    // Only camber and twist give its upright surface width in overhead projection.
    let columns: [_; SAIL_GRID_WIDTH] = std::array::from_fn(|x| {
        let along = x as f32 / SAIL_LENGTH_STEPS as f32;
        let ripple = (time * 13.0 - f64::from(along * TAU * 1.7)).sin() as f32;
        (along, ripple)
    });
    let sample = |along: f32, span: f32, ripple: f32| {
        let height = span * (1.0 - along);
        let chord = 1.0 - height;
        let section = if chord > 0.0 { along / chord } else { 0.0 };
        let draft = 0.4;
        let envelope = if section <= draft {
            1.0 - ((section - draft) / draft).powi(2)
        } else {
            1.0 - ((section - draft) / (1.0 - draft)).powi(2)
        };
        let twist = twist_angle * height * canvas;
        // Ruled flutter keeps each luffing flap facing one way through
        // its height; foot and vertical luff remain fixed.
        let flutter_offset = 1.5 * along * height * flutter * ripple;
        let mut point = scene.sail_m[0]
            + Rotation::new(twist) * boom * along
            + normal
                * (length
                    * canvas
                    * (chord * envelope * (PI * height).sin() * 0.18 * load + flutter_offset));
        // Geometric contact approximation: bend around the stay's
        // angular footprint at this height, preserving radial length.
        // The rounded transition spans the stay's own angular radius.
        if height > 0.0 && along > 0.0 {
            let offset = point - scene.sail_m[0];
            let stay_distance =
                (shroud_at_boom_m * (1.0 - height * canvas)).max(MAST_FITTING_RADIUS_M);
            let radius = offset.length();
            let sine = ROPE_RADIUS_M / stay_distance;
            let cosine = (1.0 - sine * sine).sqrt();
            let tangent = Vector::new(
                shroud_direction.x * cosine + shroud_direction.y * sine,
                shroud_direction.y * cosine - shroud_direction.x * sine,
            );
            let normal = Vector::new(-tangent.y, tangent.x);
            let side = offset.dot(port);
            let local = Vector::new(-offset.dot(forward), side.abs());
            let across = local.dot(normal);
            let width = radius * sine;
            if across > -width {
                let direction = if across >= width {
                    tangent
                } else {
                    let push = (across + width).powi(2) / (4.0 * width);
                    (local - normal * push).normalize()
                };
                point = scene.sail_m[0] - forward * (radius * direction.x)
                    + port * (radius * direction.y.copysign(side));
            }
        }
        // UVs use material distance, so sewn panels narrow with the triangle.
        let mut vertex = textured(point, CLOTH, along, 1.0 - height);
        vertex.height_m = BOOM_ABOVE_SHEER_M + scene.sail_luff_m * height * canvas;
        vertex.sail = true;
        vertex.shade = (0.76
            + 0.24 * (PI * height * 0.8).sin()
            + (along * TAU * 3.0 + height * 2.0).cos() * flutter)
            .clamp(0.0, 1.0);
        if scene.wreck {
            vertex.shade *= 0.65;
        }
        vertex
    };
    vertices.reserve(SAIL_GRID_VERTEX_COUNT);
    for y in 0..=SAIL_HEIGHT_STEPS {
        let span = y as f32 / SAIL_HEIGHT_STEPS as f32;
        for &(along, ripple) in &columns {
            vertices.push(sample(along, span, ripple));
        }
    }
}

pub fn rope_curve(
    start: Vector,
    end: Vector,
    extra_length_m: f32,
    wind: Vector,
    time: f64,
) -> [Vector; 13] {
    let delta = end - start;
    let length = delta.length();
    let normal = if length > 0.0 {
        Vector::new(-delta.y, delta.x) / length
    } else {
        Vector::ZERO
    };
    // Small-sag cable geometry: excess length = 8*sag²/(3*span). Only its
    // horizontal wind deflection is visible in a top-down view.
    let sag = (3.0 * length * extra_length_m / 8.0).sqrt();
    let sway = wind.dot(normal) / (wind.length() + 1.0) * (0.7 + 0.3 * (time * 2.3).sin() as f32);
    std::array::from_fn(|i| {
        let t = i as f32 / 12.0;
        start + delta * t + normal * (sag * 4.0 * t * (1.0 - t) * sway)
    })
}

pub fn boat_mesh(scene: &BoatScene, time: f64, pixel_footprint_m: f32) -> Vec<BoatSpriteVertex> {
    boat_mesh_with_cloth(
        scene,
        time,
        pixel_footprint_m,
        ClothMotion::new(scene).pose(),
    )
}

pub fn boat_mesh_with_cloth(
    scene: &BoatScene,
    time: f64,
    pixel_footprint_m: f32,
    cloth: ClothPose,
) -> Vec<BoatSpriteVertex> {
    let (mut vertices, rigging, sail) = indexed_boat_mesh(scene, time, pixel_footprint_m, cloth);
    if !sail.is_empty() {
        let flattened: Vec<_> = SAIL_INDICES
            .iter()
            .map(|&index| vertices[sail.start + usize::from(index)])
            .collect();
        vertices.splice(sail, flattened);
    }
    let flattened: Vec<_> = vertices[rigging.clone()]
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|quad| QUAD_INDICES.map(|index| quad[index]))
        .collect();
    vertices.splice(rigging, flattened);
    vertices
}

pub(crate) fn indexed_boat_mesh(
    scene: &BoatScene,
    time: f64,
    pixel_footprint_m: f32,
    cloth: ClothPose,
) -> (
    Vec<BoatSpriteVertex>,
    std::ops::Range<usize>,
    std::ops::Range<usize>,
) {
    let mut vertices = Vec::new();
    let stern = (scene.hull_m[7] + scene.hull_m[8]) * 0.5;
    let forward = (scene.hull_m[0] - stern).normalize();
    let port = Vector::new(-forward.y, forward.x);
    let mast = scene.sail_m[0];
    let boom = scene.sail_m[1] - mast;
    let center = (scene.hull_m[0] + stern) * 0.5;
    let load = cloth.sail_load;
    let wind = scene.apparent_wind_velocity_m_s;

    let rudder_axis = (scene.rudder_m[0] - scene.rudder_m[1]).normalize();
    // The stylized blade silhouette is larger than its submerged force-bearing chord.
    let blade_scale = 0.45 / (1980.0 - 79.0);
    let tiller_scale = (scene.tiller_end_m - scene.rudder_m[0]).length() / (1662.0 - 128.0);
    let blade_start = vertices.len();
    stamp(
        &mut vertices,
        scene.rudder_m[0],
        rudder_axis,
        [blade_scale; 2],
        [65.0, 5.0, 2005.0, 490.0],
        [1980.0, 255.0],
    );
    stamp(
        &mut vertices,
        scene.rudder_m[0],
        forward,
        [0.14 / 400.0; 2],
        [835.0, 490.0, 1265.0, 735.0],
        [970.0, 612.0],
    );
    for vertex in &mut vertices[blade_start..] {
        vertex.image = 4;
        vertex.uv[0] *= 1024.0 / 2100.0;
        vertex.uv[1] *= 1536.0 / 749.0;
    }
    let steering_start = vertices.len();
    stamp(
        &mut vertices,
        scene.rudder_m[0],
        rudder_axis,
        [tiller_scale; 2],
        [62.0, 472.0, 1670.0, 617.0],
        [128.0, 548.0],
    );
    for vertex in &mut vertices[steering_start..] {
        vertex.image = 3;
        vertex.uv[0] *= 1024.0 / 1731.0;
        vertex.uv[1] *= 1536.0 / 909.0;
    }
    let rigging_start = vertices.len();
    vertices.extend(stamp_quad(
        scene.rudder_m[0],
        rudder_axis,
        [0.028 / 33.0; 2],
        [214.0, 247.0, 247.0, 280.0],
        [230.5, 263.5],
    ));

    let length = (scene.hull_m[0] - stern).length();
    let pixel_m = length / 1565.0;
    // Rail bolts at source (930,211)/(930,729), and the bow's bronze eye.
    // Mirror the fittings around the structural centerline rather than the
    // slightly asymmetric painted highlights.
    for anchor in dinghy_stay_anchors_m(f64::from(length)) {
        let anchor = center + forward * anchor.x as f32 + port * anchor.y as f32;
        rope(
            &mut vertices,
            mast,
            anchor,
            [BOOM_ABOVE_SHEER_M + scene.sail_luff_m, 0.0],
            0.0,
            wind,
            time,
            ROPE_RADIUS_M,
            pixel_footprint_m,
        );
    }

    // The bridle and sheet lie ahead of the tiller's entire sweep.
    let sheet_deck = center - forward * (327.5 * pixel_m);
    let sheet_boom = mast + boom * 0.45;
    let sheet_direction = (sheet_boom - sheet_deck).normalize();
    let lower_sheave = sheet_deck + sheet_direction * 0.056;
    let upper_sheave = sheet_boom - sheet_direction * 0.056;
    for side in [-1.0, 1.0] {
        let bridle = sheet_deck + port * (side * 259.0 * pixel_m);
        rope(
            &mut vertices,
            bridle,
            sheet_deck,
            [0.0; 2],
            0.0,
            wind,
            time,
            ROPE_RADIUS_M,
            pixel_footprint_m,
        );
    }
    for side in [-1.0, 1.0] {
        let offset = port * (side * 0.015);
        rope(
            &mut vertices,
            lower_sheave + offset,
            upper_sheave + offset,
            [0.0, BOOM_ABOVE_SHEER_M],
            0.04 * (1.0 - load * load),
            wind,
            time,
            ROPE_RADIUS_M,
            pixel_footprint_m,
        );
    }
    vertices.extend(stamp_quad(
        sheet_deck,
        -sheet_direction,
        [0.00055; 2],
        BLOCK,
        [357.0, 589.0],
    ));

    let boom_start = vertices.len();
    let rigging = rigging_start..boom_start;
    let scale = boom.length() / (2139.0 - 64.0);
    stamp(
        &mut vertices,
        mast,
        boom.normalize(),
        [scale; 2],
        [28.0, 310.0, 2143.0, 398.0],
        [64.0, 354.0],
    );
    for vertex in &mut vertices[boom_start..] {
        vertex.image = 2;
        vertex.height_m = BOOM_ABOVE_SHEER_M;
        vertex.uv[0] *= 1024.0 / 2172.0;
        vertex.uv[1] *= 1536.0 / 724.0;
    }
    let boom_block_start = vertices.len();
    stamp(
        &mut vertices,
        sheet_boom,
        sheet_direction,
        [0.00055; 2],
        BLOCK,
        [357.0, 589.0],
    );
    for vertex in &mut vertices[boom_block_start..] {
        vertex.height_m = BOOM_ABOVE_SHEER_M;
    }
    let sail_start = vertices.len();
    append_sail_grid(&mut vertices, scene, time, cloth);
    let sail = sail_start..vertices.len();
    let mast_height_m = BOOM_ABOVE_SHEER_M + scene.sail_luff_m;
    // The opaque centre of the boom artwork supplies longitudinal wood grain.
    for side in 0..8 {
        let a = TAU * side as f32 / 8.0;
        let b = TAU * (side + 1) as f32 / 8.0;
        for (angle, height) in [(a, 0.0), (b, 0.0), (b, 1.0), (a, 0.0), (b, 1.0), (a, 1.0)] {
            let radius_m = 0.045 - height * 0.01;
            vertices.push(BoatSpriteVertex {
                image: 2,
                position_m: mast + (forward * angle.cos() + port * angle.sin()) * radius_m,
                height_m: if height > 0.0 {
                    mast_height_m
                } else {
                    -COCKPIT_FLOOR_BELOW_SHEER_M
                },
                sail: false,
                uv: [
                    (250.0 + height * 1700.0) / 2172.0,
                    (350.0 + 12.0 * angle / TAU) / 724.0,
                ],
                shade: 1.0,
                opacity: 1.0,
            });
        }
    }
    let mast_start = vertices.len();
    stamp(&mut vertices, mast, port, [0.0004; 2], MAST, [783.0, 260.0]);
    for vertex in &mut vertices[mast_start..] {
        vertex.height_m = mast_height_m;
    }
    (vertices, rigging, sail)
}

pub fn windsock_mesh(windsock: Windsock, time: f64) -> Vec<BoatSpriteVertex> {
    let speed = windsock.apparent_wind_velocity_m_s.length();
    windsock_mesh_parameters(
        windsock,
        time,
        windsock
            .apparent_wind_velocity_m_s
            .y
            .atan2(windsock.apparent_wind_velocity_m_s.x),
        windsock_extension(speed),
        speed / (speed + 2.0),
    )
}

pub fn windsock_mesh_with_cloth(
    windsock: Windsock,
    time: f64,
    cloth: ClothPose,
) -> Vec<BoatSpriteVertex> {
    windsock_mesh_parameters(
        windsock,
        time,
        cloth.sock_angle_rad,
        cloth.sock_extension,
        cloth.flutter_response,
    )
}

fn windsock_mesh_parameters(
    windsock: Windsock,
    time: f64,
    angle: f32,
    extension: f32,
    response: f32,
) -> Vec<BoatSpriteVertex> {
    let mut vertices = Vec::new();
    let direction = Rotation::new(angle) * Vector::X;
    let normal = Vector::new(-direction.y, direction.x);
    // Approximate downward sag with thirty percent of the remaining axial length;
    // exposed stripes retain their authored scale and width.
    for band in 0..6 {
        let left = -1.0 + 2.0 * band as f32 / 6.0;
        let right = -1.0 + 2.0 * (band + 1) as f32 / 6.0;
        for tail in [false, true] {
            if (!tail && extension <= f32::EPSILON) || (tail && 1.0 - extension <= f32::EPSILON) {
                continue;
            }
            for step in 0..24 {
                let a = step as f32 / 24.0;
                let b = (step + 1) as f32 / 24.0;
                for (t, side) in [
                    (a, left),
                    (b, left),
                    (b, right),
                    (a, left),
                    (b, right),
                    (a, right),
                ] {
                    let crease =
                        extension + 0.24 * extension * (1.0 - extension) * (1.0 - side * side);
                    let u = if tail {
                        crease + (1.0 - crease) * t
                    } else {
                        crease * t
                    };
                    let phase = time * 4.5 - f64::from(u) * 6.0;
                    let flutter = 0.025 * response * u * u;
                    let sway = flutter * phase.sin() as f32;
                    let axial = flutter * phase.cos() as f32;
                    let folded = (u - crease).max(0.0) / (1.0 - crease).max(f32::EPSILON);
                    let along = 1.2 * u.min(crease) + 0.36 * (u - crease).max(0.0);
                    let point = windsock.anchor_m
                        + direction * (along + axial)
                        + normal * (sway + side * 0.125);
                    let mut vertex = textured(point, SOCK, u, (1.0 - side) * 0.5);
                    vertex.height_m = WINDSOCK_ABOVE_SHEER_M;
                    vertex.shade = 1.0 - 0.3 * (PI * folded).sin();
                    vertices.push(vertex);
                }
            }
        }
    }

    vertices
}

fn stamp(
    vertices: &mut Vec<BoatSpriteVertex>,
    origin: Vector,
    axis: Vector,
    scale: [f32; 2],
    rect: [f32; 4],
    pivot: [f32; 2],
) {
    let quad = stamp_quad(origin, axis, scale, rect, pivot);
    vertices.extend(QUAD_INDICES.map(|index| quad[index]));
}

fn stamp_quad(
    origin: Vector,
    axis: Vector,
    scale: [f32; 2],
    rect: [f32; 4],
    pivot: [f32; 2],
) -> [BoatSpriteVertex; 4] {
    let normal = Vector::new(-axis.y, axis.x);
    [(1.0, 0.0), (0.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(u, v)| {
        let x = rect[0] + (rect[2] - rect[0]) * u - pivot[0];
        let y = pivot[1] - rect[1] - (rect[3] - rect[1]) * v;
        textured(
            origin + axis * (x * scale[0]) + normal * (y * scale[1]),
            rect,
            u,
            v,
        )
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn rope(
    vertices: &mut Vec<BoatSpriteVertex>,
    start: Vector,
    end: Vector,
    heights_m: [f32; 2],
    slack: f32,
    wind: Vector,
    time: f64,
    radius: f32,
    pixel: f32,
) {
    let points = rope_curve(start, end, slack, wind, time);
    let total_m: f32 = points
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).length())
        .sum();
    let mut distance = 0.0;
    for pair in points.windows(2) {
        let delta = pair[1] - pair[0];
        let length = delta.length();
        if length < 1.0e-6 {
            continue;
        }
        let normal = Vector::new(-delta.y, delta.x) / length;
        let outer = radius + pixel * 0.5;
        let core = (radius - pixel * 0.5).max(0.0);
        let coverage = (2.0 * radius / (core + outer)).min(1.0);
        let repeat_m = 2.0 * radius * (ROPE[2] - ROPE[0]) / (ROPE[3] - ROPE[1]);
        let first_tile = (distance / repeat_m).floor() as u32;
        let last_tile = ((distance + length) / repeat_m).floor() as u32;
        // Split at tile boundaries so interpolation never runs backwards through the atlas.
        for tile in first_tile..=last_tile {
            let start = (tile as f32 * repeat_m - distance).clamp(0.0, length);
            let end = ((tile + 1) as f32 * repeat_m - distance).clamp(0.0, length);
            if end <= start {
                continue;
            }
            for (a, b, alpha_a, alpha_b) in [
                (-outer, -core, 0.0, coverage),
                (-core, core, coverage, coverage),
                (core, outer, coverage, 0.0),
            ] {
                if a == b {
                    continue;
                }
                for (along, offset, opacity) in [
                    (end, a, alpha_a),
                    (start, a, alpha_a),
                    (end, b, alpha_b),
                    (start, b, alpha_b),
                ] {
                    let u = ((distance + along) / repeat_m - tile as f32).clamp(0.0, 1.0);
                    let v = (offset / radius).clamp(-1.0, 1.0) * 0.5 + 0.5;
                    let mut vertex = textured(
                        pair[0] + delta * (along / length) + normal * offset,
                        ROPE,
                        u,
                        v,
                    );
                    vertex.opacity = opacity;
                    vertex.height_m = heights_m[0]
                        + (heights_m[1] - heights_m[0]) * ((distance + along) / total_m).min(1.0);
                    vertices.push(vertex);
                }
            }
        }
        distance += length;
    }
}
