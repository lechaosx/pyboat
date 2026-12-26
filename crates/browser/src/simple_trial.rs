//! The trial "Simple graphics": a blueprint of what a player acts on, for the
//! least cost. White is for boats, yellow for the land and wrecks that stop them,
//! and blue for water.
//!
//! Dots float on the water and move only as it does, with the waves and the drift,
//! so they pass a boat as fast as the water does. Diagonal lines fill what is
//! solid, crossed and pale on ice, and run on under water, fainter with depth, down
//! to what the own boat draws.
//! The boats weigh most to the eye and the water least.
//!
//! It shows what the other graphics levels show and hides what they hide:
//! unlit ground, ice, wrecks and the trader are as visible as `Sight` finds them.
//!
//! Rain isn't drawn but fades everything as much as it does there.
//!
//! Compromises: glare, foam, haze and cloud shadows, which can hide things from
//! others for a moment, aren't drawn; the waves, the wind and the boats' paths
//! show in the dark, so that there is a picture at all; and a Salvage Run's
//! boats show neither their hold, a piece while it is lifted nor how their crews
//! row and push.

use std::f64::consts::{PI, TAU};

use bytemuck::{Pod, Zeroable};
use game::{
    CelestialLighting, NIGHT_SKY_LIGHT, SEA_ICE_HEIGHT_M, ZENITH_DAYLIGHT_LUX, celestial_lighting,
    dinghy_parameters, ocean_wave_table, procedural_ground_elevation_m,
    procedural_world_environment_interpolated, rain_rate_mm_h, salvage::Goods,
};
use half::f16;
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::{TICKS_PER_SECOND, WorldGeometry, flat_plate_force};

use crate::{
    BoatScene, FOUNDERING_SECONDS, Flotsam,
    boat_asset::{BOAT_HULL_DRAFT_M, BOAT_SHEER_ABOVE_KEEL_M},
    exposure_target,
    fog::fog_visibilities,
    lantern::lantern_intensity_cd,
    view_width_m,
    wake::{WakeBoat, WakeTracks, water_drift_m_s, water_motion},
};

/// Vertices along each side of the ground texture.
const GROUND_TEXELS: u32 = 72;
const FINEST_CELL_M: f64 = 0.5;
/// No ground this deep shows, and a floe's edge stays sharp over it.
const DEEPEST_M: f32 = -12.0;
/// The dots and the hatching repeat after this, which divides the world's width.
const GRID_PERIOD_M: f64 = 64.0;
/// From one dot or diagonal line to the next, or a power of two more where they
/// would come closer than `STEP_PIXELS`. At 6 m/s and 30 frames a second a dot
/// moves a fifth of it in a frame; near half of it, the water would seem to run
/// backward.
const FINEST_STEP_M: f64 = 1.0;
const STEP_PIXELS: f64 = 24.0;
const MAXIMUM_WAVES: usize = 63;
const LANTERN_HEIGHT_M: f32 = 0.8;
/// What the eye adapts to when a lantern lights the own deck, over the view.
const LANTERN_ADAPTATION_LUX: f32 = 0.038;

const FAINTEST_SIGHT: f32 = 0.01;

/// How long the path behind a boat stays, and from one dash of it to the next.
const PATH_SECONDS: f64 = 8.0;
const DASH_SECONDS: f64 = 0.8;

/// A color by day and by night, as sRGB display values.
type Ink = [u32; 2];
const WATER: Ink = [0x1b4f8a, 0x0a1a30];
/// Water aboard a boat.
const BILGE: Ink = [0x5290c6, 0x5a8bb4];
/// The wind, and the dots on the water.
const PALE: Ink = [0x9cc8f2, 0x7fa6c8];
/// Boats and their paths.
const WHITE: Ink = [0xffffff, 0xd3e0ea];
const OUTLINE: Ink = [0x0a1f3a, 0x040b16];
/// Land and wrecks.
const STOP: Ink = [0xf0c24b, 0xc9a24a];
const ICE: Ink = [0xe6f4ff, 0xb4c8d8];
const HIT: Ink = [0xff4a3d, 0xff4a3d];
const CARGO: Ink = [0x8fe07c, 0x74b866];

fn smoothstep(from: f32, to: f32, value: f32) -> f32 {
    let share = ((value - from) / (to - from)).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// The ink under the Sun at `sun_height`, the sine of its elevation.
fn inked(ink: Ink, sun_height: f32, alpha: f32) -> [f32; 4] {
    let day = smoothstep(-0.15, 0.2, sun_height);
    let [r, g, b] = [16, 8, 0].map(|shift| {
        let [by_day, by_night] = ink.map(|color| ((color >> shift) & 0xff) as f32 / 255.0);
        by_night + day * (by_day - by_night)
    });
    [r, g, b, alpha]
}

/// What the light lets an eye make out, as in the picture of the other levels.
/// Compromise: it knows no clouds but those of showers, and adapts at once.
struct Sight {
    /// Sky, Sun and Moon on level ground, relative to the brightest daylight.
    light: f32,
    /// How much brightness the eye makes of light.
    gain: f32,
    /// Each lantern's place, height over the water and light at 1 m.
    lanterns: Vec<[f32; 4]>,
}

impl Sight {
    fn new(
        world_geometry: WorldGeometry,
        frame: &SimpleTrialFrame,
        sky: CelestialLighting,
    ) -> Self {
        let light = (sky.ambient_intensity
            + sky.sun_intensity * sky.sun_direction[2].max(0.0)
            + sky.moon_intensity * sky.moon_direction[2].max(0.0))
        .clamp(NIGHT_SKY_LIGHT, 1.0);
        let intensity_cd = lantern_intensity_cd(world_geometry, sky.sun_direction[2]);
        let lanterns: Vec<_> = frame
            .scenes
            .iter()
            .filter(|scene| !scene.wreck && !scene.trader && intensity_cd > 0.0)
            .map(|scene| {
                let [x, y] = (scene.sail_m[0] - frame.camera_m).to_array();
                let light = intensity_cd / ZENITH_DAYLIGHT_LUX;
                [x, y, LANTERN_HEIGHT_M, light]
            })
            .collect();
        let glare = if lanterns.is_empty() {
            0.0
        } else {
            intensity_cd * LANTERN_ADAPTATION_LUX / ZENITH_DAYLIGHT_LUX
        };
        Self {
            light,
            gain: exposure_target(light + glare),
            lanterns,
        }
    }

    /// How well the eye makes out something unlit at `position_m` from the
    /// view's centre, from 0 to 1 in daylight.
    ///
    /// Compromise: it stands in for materials and the whole eye, and comes close
    /// to what the scene makes of a wooden deck beside a lit boat, about 43, 25, 8
    /// and 1 of 255 under a full, half and crescent Moon and the stars alone. What
    /// the stars alone would leave falls below `FAINTEST_SIGHT`: flat colors with
    /// edges would still give away a shore that the scene loses in black.
    fn of(&self, position_m: Vector) -> f32 {
        let lanterns: f32 = self
            .lanterns
            .iter()
            .map(|&[x, y, height_m, light]| {
                let distance_m = (position_m - Vector::new(x, y)).length().hypot(height_m);
                light * height_m / distance_m.powi(3)
            })
            .sum();
        self.under(self.light + lanterns)
    }

    /// The same under `light` alone.
    fn under(&self, light: f32) -> f32 {
        let share = (light * self.gain).min(1.0);
        (share - FAINTEST_SIGHT).max(0.0) / (1.0 - FAINTEST_SIGHT)
    }
}

/// Nodes along each side of the view between which the fog is interpolated.
/// Keep synchronized with simple-trial.wgsl.
const FOG_NODES: usize = 9;

/// `sky` without what a shower's cloud takes of the Sun's and the Moon's light,
/// as `shower_transmittance` in clouds.wgsl works it out. Compromise: the rain
/// at the view's centre stands for all of it.
fn sky_under_rain(mut sky: CelestialLighting, rain_index: f32) -> CelestialLighting {
    let passed = 1.0 - smoothstep(0.0, 0.6, rain_index);
    sky.sun_intensity *= passed;
    sky.moon_intensity *= passed;
    sky
}

/// The share of the light from below that rain lets through, as `air_depths` in
/// composition.wgsl works it out. Compromises: the rain at the view's centre
/// stands for all of it, and haze, which hides far less, is left out.
fn rain_transmittance(rain_index: f32) -> f32 {
    (-0.5 * 0.365e-3 * 250.0 * rain_rate_mm_h(rain_index).powf(0.63)).exp()
}

/// `Simple` in simple-trial.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_m: [f32; 2],
    first_vertex_m: [f32; 2],
    first_dot_m: [f32; 2],
    center_m: [f32; 2],
    cell_m: f32,
    pixel_m: f32,
    line_m: f32,
    step_m: f32,
    dots_across: u32,
    wave_count: u32,
    water_height_m: f32,
    sea_height_m: f32,
    draft_m: f32,
    rain_transmittance: f32,
    seen_by_sky: f32,
    _padding: f32,
    colors: [[f32; 4]; 4],
    waves: [[f32; 4]; MAXIMUM_WAVES],
}

/// The ground's height at the corners of world-fixed cells over the view, and
/// whether sea ice covers it, kept while they stay in it.
struct Ground {
    world: Option<(WorldGeometry, u64)>,
    cell_m: f64,
    first: [i64; 2],
    size: [usize; 2],
    vertices: Vec<(f16, bool)>,
}

impl Ground {
    const EMPTY: Self = Self {
        world: None,
        cell_m: 0.0,
        first: [0; 2],
        size: [0; 2],
        vertices: Vec::new(),
    };

    /// Covers a view of `view_m` around `camera_m`, and tells whether anything
    /// had to be worked out for that.
    fn follow(
        &mut self,
        world: (WorldGeometry, u64),
        world_time_seconds: f64,
        camera_m: [f64; 2],
        view_m: [f64; 2],
    ) -> bool {
        // Smoothing reaches a texel past the view on each side, whose edges may
        // cut a cell.
        let cells = f64::from(GROUND_TEXELS) - 4.0;
        let cell_m = FINEST_CELL_M
            * (view_m[0].max(view_m[1]) / (cells * FINEST_CELL_M))
                .log2()
                .ceil()
                .max(0.0)
                .exp2();
        let first = std::array::from_fn(|axis| {
            ((camera_m[axis] - 0.5 * view_m[axis]) / cell_m).floor() as i64 - 1
        });
        let size = view_m.map(|length_m| (length_m / cell_m).ceil() as usize + 4);
        if (self.world, self.cell_m, self.first, self.size) == (Some(world), cell_m, first, size) {
            return false;
        }
        let kept = (self.world == Some(world) && self.cell_m == cell_m).then_some(&*self);
        let mut vertices = Vec::with_capacity(size[0] * size[1]);
        for y in 0..size[1] as i64 {
            for x in 0..size[0] as i64 {
                let vertex = [first[0] + x, first[1] + y];
                vertices.push(kept.and_then(|kept| kept.at(vertex)).unwrap_or_else(|| {
                    let position_m = world
                        .0
                        .wrap_position_m(vertex.map(|index| index as f64 * cell_m));
                    let elevation_m = procedural_ground_elevation_m(
                        world.0,
                        world.1,
                        world_time_seconds,
                        Vector::from(position_m.map(|length_m| length_m as f32)),
                    );
                    (
                        f16::from_f32(elevation_m.max(DEEPEST_M)),
                        // Rounded to 16 bits, some ground would be as high.
                        elevation_m == SEA_ICE_HEIGHT_M,
                    )
                }));
            }
        }
        *self = Self {
            world: Some(world),
            cell_m,
            first,
            size,
            vertices,
        };
        true
    }

    fn at(&self, vertex: [i64; 2]) -> Option<(f16, bool)> {
        let x = usize::try_from(vertex[0] - self.first[0])
            .ok()
            .filter(|x| *x < self.size[0])?;
        let y = usize::try_from(vertex[1] - self.first[1])
            .ok()
            .filter(|y| *y < self.size[1])?;
        Some(self.vertices[y * self.size[0] + x])
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShapeVertex {
    position_m: [f32; 2],
    from_start_m: [f32; 2],
    length_and_radius_m: [f32; 2],
    color: [f32; 4],
}

/// Triangles of flat shapes, in metres from the view's centre.
struct Shapes {
    vertices: Vec<ShapeVertex>,
    pixel_m: f32,
}

impl Shapes {
    /// A line with round ends.
    fn line(&mut self, from: Vector, to: Vector, width_m: f32, color: [f32; 4]) {
        self.fading_line(from, to, width_m, [color; 2]);
    }

    fn fading_line(&mut self, from: Vector, to: Vector, width_m: f32, colors: [[f32; 4]; 2]) {
        let length_m = from.distance(to);
        let along = (to - from).try_normalize().unwrap_or(Vector::X);
        let radius_m = 0.5 * width_m.max(self.pixel_m);
        let reach_m = radius_m + self.pixel_m;
        let corner = |x: f32, y: f32| ShapeVertex {
            position_m: (from + along * x + along.perp() * y).to_array(),
            from_start_m: [x, y],
            length_and_radius_m: [length_m, radius_m],
            color: colors[usize::from(x > 0.0)],
        };
        let corners = [
            corner(-reach_m, -reach_m),
            corner(length_m + reach_m, -reach_m),
            corner(-reach_m, reach_m),
            corner(length_m + reach_m, reach_m),
        ];
        self.vertices
            .extend([0, 1, 2, 2, 1, 3].map(|index| corners[index]));
    }

    /// A shape its first corner sees whole.
    fn fill(&mut self, corners: &[Vector], color: [f32; 4]) {
        for pair in corners[1..].windows(2) {
            self.vertices.extend(
                [corners[0], pair[0], pair[1]].map(|position_m| ShapeVertex {
                    position_m: position_m.to_array(),
                    from_start_m: [0.0; 2],
                    length_and_radius_m: [0.0, f32::MAX],
                    color,
                }),
            );
        }
    }
}

/// The parts of a line that lie further than `radius_m` from the origin.
fn outside_circle(from: Vector, to: Vector, radius_m: f32) -> impl Iterator<Item = [Vector; 2]> {
    let way = to - from;
    let middle = -from.dot(way) / way.length_squared();
    let nearest_squared_m2 = (from + middle * way).length_squared();
    let inside_squared_m2 = radius_m * radius_m - nearest_squared_m2;
    let [enters, leaves] = if inside_squared_m2 > 0.0 {
        let half = (inside_squared_m2 / way.length_squared()).sqrt();
        [middle - half, middle + half]
    } else {
        [1.0, 1.0]
    };
    [[0.0, enters.min(1.0)], [leaves.max(0.0), 1.0]]
        .into_iter()
        .filter(|[start, end]| start < end)
        .map(move |shares| shares.map(|share| from + share * way))
}

fn from_camera(world_geometry: WorldGeometry, camera_m: Vector, position_m: Vector) -> Vector {
    let away_m = (position_m - camera_m).as_dvec2();
    Vector::from(
        world_geometry
            .minimum_image_displacement_m(away_m.into())
            .map(|length_m| length_m as f32),
    )
}

/// A smooth curve through the corners of a hull, whose bow and stern corners stay
/// sharp. Each side takes half of the points, from the bow to starboard first.
fn rounded(hull: &[Vector; 15]) -> Vec<Vector> {
    const STEPS: usize = 4;
    let side = |corners: [Vector; 8]| {
        let slope = move |index: usize| {
            let [before, after] = [index.saturating_sub(1), (index + 1).min(7)];
            let length_m: f32 = (before..after)
                .map(|index| corners[index].distance(corners[index + 1]))
                .sum();
            (corners[after] - corners[before]) / length_m
        };
        (0..7 * STEPS + 1).map(move |step| {
            let index = (step / STEPS).min(6);
            let share = step as f32 / STEPS as f32 - index as f32;
            let [from, to] = [corners[index], corners[index + 1]];
            let length_m = from.distance(to);
            // A cubic Hermite curve.
            let rest = 1.0 - share;
            from * rest * rest * (1.0 + 2.0 * share)
                + to * share * share * (3.0 - 2.0 * share)
                + length_m * share * rest * (rest * slope(index) - share * slope(index + 1))
        })
    };
    let starboard = std::array::from_fn(|index| hull[index]);
    let port = std::array::from_fn(|index| hull[(index + 8) % 15]);
    let mut curve: Vec<_> = side(starboard).chain(side(port)).collect();
    // The bow begins it already.
    curve.pop();
    curve
}

/// The marks over the water, around the view's centre.
struct Sketch {
    shapes: Shapes,
    sun_height: f32,
    line_m: f32,
}

impl Sketch {
    fn ink(&self, ink: Ink, alpha: f32) -> [f32; 4] {
        inked(ink, self.sun_height, alpha)
    }

    /// Where a boat has been on the water: the times and places it passed, up to
    /// now. The dashes begin at even times of the match, so they stay where they
    /// were laid, and longer ones mean more speed. Each is straight. None shows
    /// within `hidden_m` of the boat, where it could pass for the rudder.
    fn path_sailed(&mut self, path: &[(f64, Vector)], hidden_m: f32) {
        let Some(&(now_s, boat)) = path.last() else {
            return;
        };
        let passed = |time_s: f64| {
            let next = path.partition_point(|(earlier_s, _)| *earlier_s < time_s);
            let (from_s, from) = *path.get(next.checked_sub(1)?)?;
            let (to_s, to) = *path.get(next)?;
            Some(from.lerp(to, ((time_s - from_s) / (to_s - from_s)) as f32) - boat)
        };
        let mut begun_s = (now_s / DASH_SECONDS).floor() * DASH_SECONDS;
        while now_s - begun_s < PATH_SECONDS {
            let ended_s = (begun_s + 0.55 * DASH_SECONDS).min(now_s);
            if let (Some(from), Some(to)) = (passed(begun_s), passed(ended_s)) {
                let alpha = 0.85 * (1.0 - (now_s - begun_s) / PATH_SECONDS) as f32;
                let color = self.ink(WHITE, alpha);
                for [from, to] in outside_circle(from, to, hidden_m) {
                    self.shapes
                        .line(boat + from, boat + to, 3.4 * self.line_m, color);
                }
            }
            begun_s -= DASH_SECONDS;
        }
    }

    /// Hatched like land, for it is as solid.
    fn wreck(&mut self, scene: &BoatScene, camera_m: Vector, sight: &Sight) {
        let hull = scene.hull_m.map(|point| point - camera_m);
        let middle = hull[4].midpoint(hull[11]);
        let afloat = 1.0 - scene.foundering_seconds / FOUNDERING_SECONDS as f32;
        let shown = afloat.max(0.0) * sight.of(middle);
        let edge = rounded(&hull);
        self.shapes.fill(&edge, self.ink(OUTLINE, shown));
        let color = self.ink(STOP, shown);
        let ahead = (hull[0] - middle).normalize_or_zero();
        let across = (ahead + ahead.perp()).normalize_or_zero();
        for index in -4..=4 {
            let offset_m = 0.4 * index as f32;
            let mut ends =
                edge.iter()
                    .zip(edge.iter().cycle().skip(1))
                    .filter_map(|(&from, &to)| {
                        let [before, after] =
                            [from, to].map(|point| across.dot(point - middle) - offset_m);
                        (before * after < 0.0).then(|| from.lerp(to, before / (before - after)))
                    });
            if let (Some(from), Some(to)) = (ends.next(), ends.next()) {
                self.shapes.line(from, to, 1.6 * self.line_m, color);
            }
        }
        self.outline(&edge, 3.0, color);
    }

    /// Carries its own light at night, so darkness never hides it.
    fn boat(&mut self, scene: &BoatScene, camera_m: Vector) {
        let hull = rounded(&scene.hull_m.map(|point| point - camera_m));
        let outline = if scene.recently_damaged { HIT } else { OUTLINE };
        self.shapes.fill(&hull, self.ink(WHITE, 1.0));
        self.outline(&hull, 3.0, self.ink(outline, 1.0));
        self.water_aboard(scene, &hull);

        let [hinge, tip] = scene.rudder_m.map(|point| point - camera_m);
        for (width, ink) in [(5.5, OUTLINE), (3.0, WHITE)] {
            self.shapes
                .line(hinge, tip, width * self.line_m, self.ink(ink, 1.0));
        }
        self.sail(scene, camera_m);
    }

    /// Water spreads from the middle of the floor, as far as `bilge_water` in
    /// boat_sprites.rs draws it. Compromise: a lean shows as water that reaches in
    /// from a low side, the further the nearer the rail there comes to the sea,
    /// though it comes in only once the rail is under.
    fn water_aboard(&mut self, scene: &BoatScene, hull: &[Vector]) {
        const LOW_RAIL_M: f32 = 0.25;
        let color = self.ink(BILGE, 1.0);
        let side = hull.len() / 2;
        let middle = hull[side / 2].midpoint(hull[hull.len() - side / 2]);
        if scene.flooded > 0.0 {
            let spread = 0.78 * (scene.flooded / 0.25).min(1.0).sqrt();
            let pool: Vec<_> = (hull.iter())
                .map(|corner| middle.lerp(*corner, spread))
                .collect();
            self.shapes.fill(&pool, color);
            self.outline(&pool, 1.0, color);
        }
        let ahead = (hull[0] - middle).normalize_or_zero();
        let freeboard_m = BOAT_SHEER_ABOVE_KEEL_M - BOAT_HULL_DRAFT_M - scene.sinkage_m;
        for (first, to_port) in [(0, -1.0), (side + 1, 1.0)] {
            let rail_m = freeboard_m - to_port * scene.heel * 0.5 * scene.hull.beam_m as f32;
            let reach = 0.8 * (1.0 - rail_m / LOW_RAIL_M).clamp(0.0, 1.0);
            if reach > 0.0 {
                let inner = |corner: Vector| {
                    corner.lerp(middle + ahead * ahead.dot(corner - middle), reach)
                };
                for index in first..first + side {
                    let [from, to] = [hull[index], hull[(index + 1) % hull.len()]];
                    let [inner_from, inner_to] = [inner(from), inner(to)];
                    self.shapes.fill(&[from, to, inner_to, inner_from], color);
                    self.shapes.line(inner_from, inner_to, self.line_m, color);
                }
            }
        }
    }

    /// Whoever buys cargo has some on deck, and no sail. The trader carries no
    /// light.
    fn trader(&mut self, scene: &BoatScene, camera_m: Vector, sight: &Sight) {
        let hull = scene.hull_m.map(|point| point - camera_m);
        let middle = hull[4].midpoint(hull[11]);
        let shown = sight.of(middle);
        let edge = rounded(&hull);
        self.shapes.fill(&edge, self.ink(WHITE, shown));
        self.outline(&edge, 3.0, self.ink(OUTLINE, shown));
        let ahead = (hull[0] - middle).normalize_or_zero();
        for along_m in [-2.2, -1.1, 0.0, 1.1] {
            for across_m in [-0.5, 0.5] {
                let at = middle + ahead * along_m + ahead.perp() * across_m;
                self.piece(Goods::Crate, at, ahead, shown);
            }
        }
    }

    fn outline(&mut self, hull: &[Vector], width: f32, color: [f32; 4]) {
        for (index, &corner) in hull.iter().enumerate() {
            let next = hull[(index + 1) % hull.len()];
            self.shapes.line(corner, next, width * self.line_m, color);
        }
    }

    /// Solid while it fills, the thicker the harder it pulls, and broken into thin
    /// dashes, the shorter the more the wind blows along it, where it shivers.
    fn sail(&mut self, scene: &BoatScene, camera_m: Vector) {
        const DASHES: usize = 6;
        let [mast, boom_end] = scene.sail_m.map(|point| point - camera_m);
        let boom = boom_end - mast;
        let wind = scene.apparent_wind_velocity_m_s;
        let attack = boom
            .normalize_or_zero()
            .perp()
            .dot(wind.normalize_or_zero());
        let full = (attack.abs() / 0.26).min(1.0) * (wind.length() / 2.0).min(1.0);
        let parameters = dinghy_parameters();
        let force_n = flat_plate_force(
            wind.as_dvec2(),
            f64::from(boom.to_angle()),
            parameters.air_density_kg_m3,
            parameters.sail_area_m2,
            parameters.sail_base_drag_coefficient,
        )
        .length() as f32;
        let width = 1.8 + 6.0 * force_n / (force_n + 250.0);
        // The casing sets it off from the own hull and keeps its length in sight.
        self.shapes.line(
            mast,
            boom_end,
            (width + 3.0) * self.line_m,
            self.ink(OUTLINE, 1.0),
        );
        for dash in 0..DASHES {
            let [from, to] = [dash as f32, dash as f32 + 0.35 + 0.65 * full]
                .map(|along| mast + boom * along / DASHES as f32);
            self.shapes
                .line(from, to, width * self.line_m, self.ink(WHITE, 1.0));
        }
    }

    /// The wind on the water: strokes that drift with it, solid at the end it
    /// blows to, longer and more of them the stronger it is there.
    fn wind(&mut self, gusts: &mut Gusts, view: &GustView) {
        for gust in gusts.over(view).iter().filter(|gust| gust.shown) {
            let start = gust.from_m + gust.wind_m_s * (0.9 * (gust.age - 0.5)) as f32;
            let alpha = 0.9 * (PI * gust.age).sin() as f32;
            let colors = [0.0, alpha].map(|alpha| self.ink(PALE, alpha));
            // Even the lightest wind is worth a stroke that shows where it blows.
            let stretch = 0.15 + 0.6 / gust.wind_m_s.length().max(1.0);
            let end = start + stretch * gust.wind_m_s;
            self.shapes
                .fading_line(start, end, 2.6 * self.line_m, colors);
        }
    }

    fn flotsam(
        &mut self,
        flotsam: &Flotsam,
        world_geometry: WorldGeometry,
        camera_m: Vector,
        sight: &Sight,
    ) {
        let at = from_camera(world_geometry, camera_m, flotsam.position_m);
        let left = 1.0 - flotsam.sunk_m / game::salvage::SUNK_M as f32;
        self.piece(
            flotsam.goods,
            at,
            Vector::from_angle(flotsam.heading_rad),
            left.max(0.0) * sight.of(at),
        );
    }

    fn piece(&mut self, goods: Goods, at: Vector, along: Vector, shown: f32) {
        let [length_m, width_m, _] = goods.size_m().map(|size_m| 0.5 * size_m as f32);
        let across = along.perp() * width_m;
        let along = along * length_m;
        let corners = [
            at + along + across,
            at - along + across,
            at - along - across,
            at + along - across,
        ];
        self.shapes.fill(&corners, self.ink(CARGO, shown));
        self.outline(&corners, 1.5, self.ink(OUTLINE, shown));
    }
}

/// Where and when to look for the wind.
struct GustView {
    world: (WorldGeometry, u64),
    tick: u64,
    camera_m: [f64; 2],
    size_m: [f64; 2],
    seconds: f64,
}

/// One stroke of wind.
#[derive(Clone, Copy)]
struct Gust {
    cell: [i64; 3],
    wind_m_s: Vector,
    /// Its middle, from the view's centre.
    from_m: Vector,
    /// From 0 to 1.
    age: f64,
    shown: bool,
}

/// Up to one stroke lives in each world-fixed cell of the view, and another
/// follows it elsewhere in the cell. The wind there is looked up once in its life.
#[derive(Default)]
struct Gusts(Vec<Gust>);

impl Gusts {
    fn over(&mut self, view: &GustView) -> &[Gust] {
        // Wider cells double it, and they too join across the seam.
        const CELL_M: f64 = 4.0;
        const LIFE_SECONDS: f64 = 2.6;
        // A wide view, as when the camera flies to a boat, gets fewer of them.
        let widest_m = view.size_m[0].max(view.size_m[1]);
        let cell_m = CELL_M * (widest_m / 40.0).log2().ceil().max(0.0).exp2();
        let range = |axis: usize| {
            let reach_m = 0.5 * view.size_m[axis] + 0.5 * cell_m;
            ((view.camera_m[axis] - reach_m) / cell_m).floor() as i64
                ..=((view.camera_m[axis] + reach_m) / cell_m).floor() as i64
        };
        let kept = std::mem::take(&mut self.0);
        let columns = (view.world.0.width_m() / cell_m) as i64;
        for y in range(1) {
            for column in range(0) {
                let x = column.rem_euclid(columns);
                let random = |salt: i64| {
                    let mut bits = (x.wrapping_mul(0x9e37_79b9)
                        ^ y.wrapping_mul(0x85eb_ca6b)
                        ^ salt.wrapping_mul(0xc2b2_ae35)) as u64;
                    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                    ((bits ^ (bits >> 31)) >> 40) as f64 / (1u64 << 24) as f64
                };
                let age = view.seconds / LIFE_SECONDS + random(1);
                let life = age.floor() as i64;
                let at_m = [
                    (column as f64 + random(3 * life + 2)) * cell_m,
                    (y as f64 + random(3 * life + 3)) * cell_m,
                ];
                let cell = [x, y, life];
                let wind_m_s = kept.iter().find(|gust| gust.cell == cell).map_or_else(
                    || {
                        let at_m = view.world.0.wrap_position_m(at_m);
                        procedural_world_environment_interpolated(
                            view.world.0,
                            view.world.1,
                            view.tick,
                            0.0,
                            Vector::from(at_m.map(|length_m| length_m as f32)),
                        )
                        .weather
                        .wind_velocity_m_s
                    },
                    |gust| gust.wind_m_s,
                );
                self.0.push(Gust {
                    cell,
                    wind_m_s,
                    from_m: Vector::new(
                        (at_m[0] - view.camera_m[0]) as f32,
                        (at_m[1] - view.camera_m[1]) as f32,
                    ),
                    age: age.fract(),
                    shown: random(3 * life + 4) * 16.0 < f64::from(wind_m_s.length()) + 4.0,
                });
            }
        }
        &self.0
    }
}

fn track_key(index: usize, scene: &BoatScene) -> String {
    scene.id.clone().unwrap_or_else(|| format!("#{index}"))
}

/// What a frame shows.
pub struct SimpleTrialFrame<'a> {
    pub world_geometry: WorldGeometry,
    pub match_seed: u64,
    pub clock: (u64, f32),
    pub camera_m: Vector,
    pub view_height_m: f32,
    pub scenes: &'a [BoatScene],
    pub flotsam: &'a [Flotsam],
    /// Since the last drawn frame.
    pub elapsed_seconds: f64,
}

pub struct SimpleTrialPicture {
    surface: wgpu::RenderPipeline,
    dot: wgpu::RenderPipeline,
    shape: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    ground_texture: wgpu::Texture,
    sight_texture: wgpu::Texture,
    fog_texture: wgpu::Texture,
    vertices: wgpu::Buffer,
    ground: Ground,
    /// How far the water has carried the dots. Only its motion shows, so it
    /// starts anywhere. Compromise: the whole view drifts with the water at its
    /// centre.
    drift_m: [f64; 2],
    gusts: Gusts,
    tracks: WakeTracks,
}

impl SimpleTrialPicture {
    /// Draws into a target of `format`, which takes display values as they are.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Simple"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!(concat!(env!("OUT_DIR"), "/simple-trial.wgsl")).into(),
            ),
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Simple"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(3),
                texture_entry(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Simple"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |name: &str, topology, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(&format!("vertex_{name}")),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(&format!("fragment_{name}")),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let surface = pipeline("surface", wgpu::PrimitiveTopology::TriangleStrip, &[]);
        let dot = pipeline("dot", wgpu::PrimitiveTopology::TriangleStrip, &[]);
        let shape = pipeline(
            "shape",
            wgpu::PrimitiveTopology::TriangleList,
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<ShapeVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x4],
            })],
        );
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Simple uniforms"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vertex_texture = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: GROUND_TEXELS,
                    height: GROUND_TEXELS,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let ground_texture = vertex_texture("Simple ground", wgpu::TextureFormat::R16Float);
        let sight_texture = vertex_texture("Simple sight", wgpu::TextureFormat::Rg8Unorm);
        let fog_texture = vertex_texture("Simple fog", wgpu::TextureFormat::R8Unorm);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Simple"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &ground_texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&device.create_sampler(
                        &wgpu::SamplerDescriptor {
                            mag_filter: wgpu::FilterMode::Linear,
                            min_filter: wgpu::FilterMode::Linear,
                            ..Default::default()
                        },
                    )),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &sight_texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        &fog_texture.create_view(&Default::default()),
                    ),
                },
            ],
        });
        Self {
            surface,
            dot,
            shape,
            bind_group,
            uniforms,
            ground_texture,
            sight_texture,
            fog_texture,
            vertices: vertex_buffer(device, 8192),
            ground: Ground::EMPTY,
            drift_m: [0.0; 2],
            gusts: Gusts::default(),
            tracks: WakeTracks::default(),
        }
    }

    /// The tracks follow the middle of each hull, about which it turns, so that
    /// a turn doesn't look like a slip.
    fn follow_boats(&mut self, frame: &SimpleTrialFrame, seconds: f64) {
        let (keys, boats): (Vec<_>, Vec<_>) = frame
            .scenes
            .iter()
            .enumerate()
            .filter(|(_, scene)| !scene.wreck && !scene.trader)
            .map(|(index, scene)| {
                let boat =
                    WakeBoat::of_scene(scene, frame.world_geometry, frame.match_seed, seconds);
                (
                    track_key(index, scene),
                    WakeBoat {
                        bow_m: boat.centre_m,
                        ..boat
                    },
                )
            })
            .unzip();
        self.tracks
            .update(frame.world_geometry, seconds, &keys, &boats, |boat| {
                water_motion(frame.world_geometry, frame.match_seed, seconds, boat)
            });
    }

    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        (width, height): (u32, u32),
        frame: &SimpleTrialFrame,
    ) {
        let &SimpleTrialFrame {
            world_geometry,
            match_seed,
            clock: (tick, fraction),
            ..
        } = frame;
        let seconds = (tick as f64 + f64::from(fraction)) / TICKS_PER_SECOND as f64;
        let camera_m = world_geometry.wrap_position_m(frame.camera_m.as_dvec2().into());
        let environment = procedural_world_environment_interpolated(
            world_geometry,
            match_seed,
            tick,
            fraction,
            Vector::from(camera_m.map(|length_m| length_m as f32)),
        );
        let view_m = [
            view_width_m(width as f32 / height as f32, frame.view_height_m),
            frame.view_height_m,
        ];
        let pixel_m = frame.view_height_m / height as f32;
        if self.ground.follow(
            (world_geometry, match_seed),
            seconds,
            camera_m,
            view_m.map(f64::from),
        ) {
            let elevation_m: Vec<_> = (self.ground.vertices.iter())
                .map(|(elevation_m, _)| *elevation_m)
                .collect();
            write_texels(
                queue,
                &self.ground_texture,
                self.ground.size,
                bytemuck::cast_slice(&elevation_m),
            );
        }
        let first_vertex_m: [f64; 2] = std::array::from_fn(|axis| {
            self.ground.first[axis] as f64 * self.ground.cell_m - camera_m[axis]
        });

        let sky = celestial_lighting(environment.celestial);
        let sight = Sight::new(
            world_geometry,
            frame,
            sky_under_rain(sky, environment.weather.rain_intensity),
        );
        let seen: Vec<u8> = (0..self.ground.size[0] * self.ground.size[1])
            .flat_map(|index| {
                let cell = [index % self.ground.size[0], index / self.ground.size[0]];
                let at_m = std::array::from_fn(|axis| {
                    (first_vertex_m[axis] + cell[axis] as f64 * self.ground.cell_m) as f32
                });
                let (_, ice) = self.ground.vertices[index];
                [
                    (255.0 * sight.of(Vector::from_array(at_m))).round() as u8,
                    255 * u8::from(ice),
                ]
            })
            .collect();
        write_texels(queue, &self.sight_texture, self.ground.size, &seen);
        let visible: Vec<u8> = fog_visibilities(
            world_geometry,
            match_seed,
            camera_m,
            view_m,
            seconds,
            FOG_NODES,
        )
        .into_iter()
        .map(|share| (255.0 * share).round() as u8)
        .collect();
        write_texels(queue, &self.fog_texture, [FOG_NODES; 2], &visible);
        let sun_height = sky.sun_direction[2];
        let line_m = (1.3 * pixel_m).max(0.028);
        let mut sketch = Sketch {
            shapes: Shapes {
                vertices: Vec::new(),
                pixel_m,
            },
            sun_height,
            line_m,
        };
        sketch.wind(
            &mut self.gusts,
            &GustView {
                world: (world_geometry, match_seed),
                tick,
                camera_m,
                size_m: view_m.map(f64::from),
                seconds,
            },
        );
        self.follow_boats(frame, seconds);
        for (index, scene) in frame.scenes.iter().enumerate() {
            let path: Vec<_> = self
                .tracks
                .simple_trial_path(
                    &track_key(index, scene),
                    world_geometry,
                    frame.camera_m.as_dvec2(),
                    PATH_SECONDS + DASH_SECONDS,
                )
                .into_iter()
                .map(|(time_s, at_m)| (time_s, at_m.as_vec2()))
                .collect();
            let rudder_tip = scene.rudder_m[1] - frame.camera_m;
            if let Some(&(_, boat)) = path.last() {
                sketch.path_sailed(&path, rudder_tip.distance(boat) + 0.15);
            }
        }
        let (aloft, afloat): (Vec<_>, Vec<_>) = frame
            .flotsam
            .iter()
            .partition(|flotsam| flotsam.aloft_m > 0.0);
        for flotsam in afloat {
            sketch.flotsam(flotsam, world_geometry, frame.camera_m, &sight);
        }
        for scene in frame.scenes {
            if let Some(hooked_m) = scene.hooked_m {
                let hull = scene.hull_m.map(|point| point - frame.camera_m);
                let hooked = from_camera(world_geometry, frame.camera_m, hooked_m);
                let color = sketch.ink(WHITE, 1.0);
                sketch
                    .shapes
                    .line(hull[4].midpoint(hull[11]), hooked, 1.5 * line_m, color);
            }
        }
        for scene in frame.scenes.iter().rev() {
            if scene.wreck {
                sketch.wreck(scene, frame.camera_m, &sight);
            } else if scene.trader {
                sketch.trader(scene, frame.camera_m, &sight);
            } else {
                sketch.boat(scene, frame.camera_m);
            }
        }
        for flotsam in aloft {
            sketch.flotsam(flotsam, world_geometry, frame.camera_m, &sight);
        }
        let shapes = sketch.shapes;

        for (drift_m, speed_m_s) in self
            .drift_m
            .iter_mut()
            .zip(water_drift_m_s(&environment).to_array())
        {
            *drift_m = (*drift_m + speed_m_s * frame.elapsed_seconds).rem_euclid(GRID_PERIOD_M);
        }
        let table = ocean_wave_table(world_geometry, match_seed, tick, fraction);
        let step_m = FINEST_STEP_M
            * (STEP_PIXELS * f64::from(pixel_m) / FINEST_STEP_M)
                .log2()
                .ceil()
                .max(0.0)
                .exp2();
        let mut waves = [[0.0; 4]; MAXIMUM_WAVES];
        let mut wave_count = 0;
        let mut squares_m2 = 0.0;
        for (wave, (mode, amplitude_m)) in waves
            .iter_mut()
            .zip(environment.sea.simple_trial_waves(&table))
        {
            let number_per_m = [mode.wave_number_x_per_m, mode.wave_number_y_per_m];
            let phase_rad =
                number_per_m[0] * camera_m[0] + number_per_m[1] * camera_m[1] + mode.phase_rad;
            let length_per_m = number_per_m[0].hypot(number_per_m[1]);
            squares_m2 += amplitude_m * amplitude_m;
            // Waves too short for the dots to follow fade out.
            let steps = TAU / (length_per_m * step_m);
            *wave = [
                number_per_m[0] as f32,
                number_per_m[1] as f32,
                phase_rad.rem_euclid(TAU) as f32,
                amplitude_m as f32 * smoothstep(2.0, 4.0, steps as f32),
            ];
            wave_count += 1;
        }
        let sea_height_m = 4.0 * (0.5 * squares_m2).sqrt();
        // Waves carry dots into the view from this far outside it.
        let reach_m = view_m.map(|length_m| 0.5 * f64::from(length_m) + sea_height_m);
        let dots = reach_m.map(|reach_m| (2.0 * reach_m / step_m) as u32 + 1);
        let sinkage_m = (frame.scenes.iter())
            .find(|scene| scene.is_local)
            .map_or(0.0, |scene| scene.sinkage_m);
        queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&Uniforms {
                view_m,
                first_vertex_m: first_vertex_m.map(|length_m| length_m as f32),
                first_dot_m: std::array::from_fn(|axis| {
                    let west_m = camera_m[axis] - self.drift_m[axis] - reach_m[axis];
                    ((-west_m).rem_euclid(step_m) - reach_m[axis]) as f32
                }),
                center_m: camera_m.map(|length_m| length_m.rem_euclid(GRID_PERIOD_M) as f32),
                cell_m: self.ground.cell_m as f32,
                pixel_m,
                line_m,
                step_m: step_m as f32,
                dots_across: dots[0],
                wave_count,
                water_height_m: environment.water_height_m,
                sea_height_m: sea_height_m as f32,
                // With the board down, which a Salvage Run lifts over shoals.
                draft_m: dinghy_parameters().draft_m as f32 + sinkage_m,
                rain_transmittance: rain_transmittance(environment.weather.rain_intensity),
                seen_by_sky: sight.under(sight.light),
                _padding: 0.0,
                colors: [WATER, STOP, ICE, PALE].map(|ink| inked(ink, sun_height, 1.0)),
                waves,
            }),
        );
        let vertex_bytes: &[u8] = bytemuck::cast_slice(&shapes.vertices);
        if vertex_bytes.len() as u64 > self.vertices.size() {
            self.vertices = vertex_buffer(device, shapes.vertices.len().next_power_of_two());
        }
        queue.write_buffer(&self.vertices, 0, vertex_bytes);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Simple"),
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Simple"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_pipeline(&self.surface);
        pass.draw(
            0..2 * self.ground.size[0] as u32,
            0..self.ground.size[1] as u32 - 1,
        );
        pass.set_pipeline(&self.dot);
        pass.draw(0..4, 0..dots[0] * dots[1]);
        pass.set_pipeline(&self.shape);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..shapes.vertices.len() as u32, 0..1);
        drop(pass);
        queue.submit(Some(encoder.finish()));
    }
}

fn write_texels(queue: &wgpu::Queue, texture: &wgpu::Texture, size: [usize; 2], texels: &[u8]) {
    let [width, height] = size.map(|texels| texels as u32);
    queue.write_texture(
        texture.as_image_copy(),
        texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texels.len() as u32 / height),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

fn vertex_buffer(device: &wgpu::Device, vertices: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Simple shapes"),
        size: (vertices * size_of::<ShapeVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_kept_from_earlier_views_is_the_ground_there() {
        let world = (WorldGeometry::default(), 0x5eed);
        let mut moved = Ground::EMPTY;
        let view_m = [13.4, 29.8];
        let mut camera_m = [-7685.0, 891.0];
        for _ in 0..12 {
            camera_m = [camera_m[0] + 0.7, camera_m[1] - 0.4];
            moved.follow(world, 0.0, camera_m, view_m);
        }
        let mut fresh = Ground::EMPTY;
        fresh.follow(world, 0.0, camera_m, view_m);
        for y in 0..60 {
            for x in 0..27 {
                let corner_m = [camera_m[0] - 6.7, camera_m[1] - 14.9];
                let vertex = [
                    (corner_m[0] / 0.5) as i64 + x,
                    (corner_m[1] / 0.5) as i64 + y,
                ];
                let kept = moved.at(vertex);
                assert!(kept.is_some());
                assert_eq!(kept, fresh.at(vertex));
            }
        }
    }

    #[test]
    fn only_sea_ice_counts_as_ice() {
        let ice = |seed, world_time_seconds, camera_m| {
            let mut ground = Ground::EMPTY;
            ground.follow(
                (WorldGeometry::default(), seed),
                world_time_seconds,
                camera_m,
                [30.0, 15.0],
            );
            ground.vertices.iter().filter(|(_, ice)| *ice).count()
        };
        // Some of this coast is within a millimetre of the ice's height.
        assert_eq!(ice(0, 40_000.0, [-12055.0, 3917.0]), 0);
        assert!(ice(0x5eed, 21_600.0, [26882.0, -25966.0]) > 100);
    }

    #[test]
    fn darkness_hides_what_is_unlit_away_from_a_lantern() {
        let sky = |day_phase| {
            celestial_lighting(game::CelestialConditions {
                geographic_latitude_degrees: 0.0,
                celestial_latitude_degrees: 0.0,
                season_phase: 0.0,
                day_phase,
                lunar_longitude_phase: 0.0,
            })
        };
        let world = WorldGeometry::default();
        let boat = crate::boat_scene(
            dinghy_parameters(),
            simulation::BoatMotion {
                position_m: rapier2d_f64::prelude::Vector::ZERO,
                velocity_m_s: rapier2d_f64::prelude::Vector::ZERO,
                angle_rad: 0.0,
                angular_velocity_rad_s: 0.0,
                sail_angle_rad: 0.0,
                sail_angular_velocity_rad_s: 0.0,
                rudder_angle_rad: 0.0,
                rudder_angular_velocity_rad_s: 0.0,
            },
        );
        let frame = SimpleTrialFrame {
            world_geometry: world,
            match_seed: 0,
            clock: (0, 0.0),
            camera_m: Vector::ZERO,
            view_height_m: 15.0,
            scenes: &[boat],
            flotsam: &[],
            elapsed_seconds: 0.0,
        };
        let (beside, away) = (Vector::new(2.0, 0.0), Vector::new(12.0, 0.0));
        let night = Sight::new(world, &frame, sky(0.0));
        assert!(night.of(beside) > 0.3, "{}", night.of(beside));
        assert!(night.of(away) < 0.005, "{}", night.of(away));
        let noon = Sight::new(world, &frame, sky(0.5));
        assert!(noon.of(away) > 0.9, "{}", noon.of(away));

        let mut trader = frame.scenes[0].clone();
        trader.trader = true;
        let [with_trader, alone] = [std::slice::from_ref(&trader), &[]].map(|scenes| {
            Sight::new(world, &SimpleTrialFrame { scenes, ..frame }, sky(0.0)).of(beside)
        });
        assert_eq!(with_trader, alone);
    }

    #[test]
    fn a_shower_hides_what_the_moon_shows() {
        let world = WorldGeometry::default();
        let mut sky = celestial_lighting(game::CelestialConditions {
            geographic_latitude_degrees: 0.0,
            celestial_latitude_degrees: 0.0,
            season_phase: 0.0,
            day_phase: 0.0,
            lunar_longitude_phase: 0.5,
        });
        sky.moon_direction = [0.0, 0.0, 1.0];
        sky.moon_intensity = game::FULL_MOON_SUNLIGHT_RATIO;
        let frame = SimpleTrialFrame {
            world_geometry: world,
            match_seed: 0,
            clock: (0, 0.0),
            camera_m: Vector::ZERO,
            view_height_m: 15.0,
            scenes: &[],
            flotsam: &[],
            elapsed_seconds: 0.0,
        };
        let [dry, wet] = [0.0, 0.8]
            .map(|rain| Sight::new(world, &frame, sky_under_rain(sky, rain)).of(Vector::ZERO));
        assert!(wet < 0.7 * dry, "{wet} under a shower, {dry} beside it");
    }

    #[test]
    fn a_boat_looks_as_large_as_it_is_to_run_into() {
        let hull = simulation::hull_outline_m(dinghy_parameters().hull).map(|at| at.as_vec2());
        for point in rounded(&hull) {
            let away_m = (0..hull.len())
                .map(|index| {
                    let [from, to] = [hull[index], hull[(index + 1) % hull.len()]];
                    let way = to - from;
                    let along = (point - from).dot(way) / way.length_squared();
                    point.distance(from + along.clamp(0.0, 1.0) * way)
                })
                .fold(f32::MAX, f32::min);
            assert!(away_m < 0.03, "{away_m} m at {point}");
        }
    }

    #[test]
    fn dashes_stay_where_the_boat_laid_them() {
        // It sails 2 m/s along x until 6.1 s, then backs at 1 m/s.
        let place = |time_s: f64| {
            let backing_s = (time_s - 6.1).max(0.0);
            Vector::new((2.0 * (time_s - backing_s) - backing_s) as f32, 0.0)
        };
        let dashes = |seconds: f64| {
            let path: Vec<_> = (0..=80)
                .map(|step| seconds - 0.1 * f64::from(80 - step))
                .map(|time_s| (time_s, place(time_s)))
                .collect();
            let mut sketch = Sketch {
                shapes: Shapes {
                    vertices: Vec::new(),
                    pixel_m: 0.01,
                },
                sun_height: 1.0,
                line_m: 0.02,
            };
            sketch.path_sailed(&path, 0.0);
            let lengths_m = sketch.shapes.vertices.chunks(6).map(|dash| {
                let xs = dash.iter().map(|vertex| vertex.position_m[0]);
                [
                    xs.clone().fold(f32::MAX, f32::min),
                    xs.fold(f32::MIN, f32::max),
                ]
            });
            lengths_m.collect::<Vec<_>>()
        };
        let (earlier, later) = (dashes(8.6), dashes(9.1));
        // The newest dash may still grow, and the oldest may be gone.
        for laid in &earlier[1..earlier.len() - 1] {
            let kept = |dash: &&[f32; 2]| {
                (dash[0] - laid[0]).abs() < 0.02 && (dash[1] - laid[1]).abs() < 0.02
            };
            assert!(
                later.iter().any(|dash| kept(&dash)),
                "{laid:?} in {later:?}"
            );
        }
        assert!(earlier.iter().any(|dash| dash[1] > place(8.6).x + 1.0));
    }

    #[test]
    fn a_path_grows_steadily_out_of_the_rudder() {
        const SPEED_M_S: f64 = 3.0;
        const FRAME_S: f64 = 1.0 / 60.0;
        // How much of it a frame shows, each metre as much as it is opaque.
        let shown_m = |seconds: f64| {
            let path: Vec<_> = (0..=80)
                .map(|step| 0.1 * f64::from(80 - step))
                .map(|age_s| {
                    (
                        seconds - age_s,
                        Vector::new((-SPEED_M_S * age_s) as f32, 0.0),
                    )
                })
                .collect();
            let mut sketch = Sketch {
                shapes: Shapes {
                    vertices: Vec::new(),
                    pixel_m: 0.01,
                },
                sun_height: 1.0,
                line_m: 0.02,
            };
            sketch.path_sailed(&path, 3.0);
            let dashes = sketch.shapes.vertices.chunks(6);
            dashes
                .map(|dash| dash[0].length_and_radius_m[0] * dash[0].color[3])
                .sum::<f32>()
        };
        for frame in 0..60 {
            let now_s = 100.0 + f64::from(frame) * FRAME_S;
            let change_m = (shown_m(now_s + FRAME_S) - shown_m(now_s)).abs();
            assert!(
                f64::from(change_m) < 1.5 * SPEED_M_S * FRAME_S,
                "{frame}: {change_m} m"
            );
        }
    }

    #[test]
    fn cargo_and_wind_join_across_the_seam() {
        let world = WorldGeometry::default();
        let edge_m = 0.5 * world.width_m();
        let mut sketch = Sketch {
            shapes: Shapes {
                vertices: Vec::new(),
                pixel_m: 0.01,
            },
            sun_height: 1.0,
            line_m: 0.02,
        };
        sketch.flotsam(
            &Flotsam {
                position_m: Vector::new(2.0 - edge_m as f32, 0.0),
                heading_rad: 0.0,
                goods: game::salvage::Goods::Crate,
                sea: procedural_world_environment_interpolated(world, 0, 0, 0.0, Vector::ZERO).sea,
                roll_rad: 0.0,
                immersion: 0.5,
                sunk_m: 0.0,
                aloft_m: 0.0,
            },
            world,
            Vector::new(edge_m as f32 - 1.0, 0.0),
            &Sight {
                light: 1.0,
                gain: 1.0,
                lanterns: Vec::new(),
            },
        );
        for corner in &sketch.shapes.vertices {
            assert!((corner.position_m[0] - 3.0).abs() < 1.0);
        }

        let strokes = |camera_x_m| {
            let view = GustView {
                world: (world, 0x5eed),
                tick: 0,
                camera_m: [camera_x_m, 1.0],
                size_m: [13.4, 29.8],
                seconds: 20.0,
            };
            let mut gusts = Gusts::default();
            let strokes = gusts.over(&view).iter();
            strokes
                .map(|gust| gust.from_m)
                .filter(|from_m| from_m.x.abs() < 6.0)
                .collect::<Vec<_>>()
        };
        let (west, east) = (strokes(edge_m - 0.01), strokes(0.01 - edge_m));
        assert!(!west.is_empty());
        for from_m in west {
            let stays = |other: &Vector| other.distance(from_m) < 0.03;
            assert!(east.iter().any(stays), "{from_m} in {east:?}");
        }
    }
}
