//! The simple picture: a blueprint of what a player acts on, for the least cost.
//! White is for boats, yellow for the land and wrecks that stop them, and blue for
//! water.
//!
//! Dots float on the water and move only as it does, with the waves and the drift,
//! so they pass a boat as fast as the water does. Diagonal lines fill what is
//! solid, crossed and pale on ice, and run on under water, fainter with depth, down
//! to what the own boat draws.
//! The boats weigh most to the eye and the water least.
//!
//! It shows what the realistic picture shows and hides what they hide:
//! unlit ground, ice, wrecks and the trader are as visible as `Sight` finds them.
//!
//! Rain isn't drawn but fades everything as much as it does there.
//!
//! Compromises: glare, foam, haze and cloud shadows, which can hide things from
//! others for a moment, aren't drawn; the waves, the wind and the boats' paths
//! show in the dark, so that there is a picture at all; and a Salvage Run's
//! boats show neither their hold, a piece while it is lifted nor how their crews
//! row and push.

use std::{
    collections::{HashMap, VecDeque},
    f64::consts::{PI, TAU},
};

use bytemuck::{Pod, Zeroable};
use game::{
    CelestialLighting, NIGHT_SKY_LIGHT, SEA_ICE_HEIGHT_M, ZENITH_DAYLIGHT_LUX, celestial_lighting,
    dinghy_parameters, ocean_wave_table, procedural_ground_elevation_m,
    procedural_world_environment_interpolated, rain_rate_mm_h, salvage::Goods,
};
use half::f16;
use rapier2d_f64::glamx::{DVec2, Vec2 as Vector};
use simulation::{TICKS_PER_SECOND, WorldGeometry};

use crate::{
    BoatScene, FOUNDERING_SECONDS, Flotsam,
    boat_asset::{BOAT_HULL_DRAFT_M, BOAT_SHEER_ABOVE_KEEL_M},
    exposure_target,
    fog::fog_visibilities,
    lantern::lantern_intensity_cd,
    view_width_m,
    wake::water_drift_m_s,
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

/// Doublings of the step between dots a second, so that they come and go smoothly
/// while the camera flies.
const STEP_DOUBLINGS_PER_S: f32 = 4.0;

/// How long a boat's path stays, and how long its dashes and the gaps between them
/// are.
const PATH_SECONDS: f64 = 8.0;
const DASH_M: f64 = 1.2;
const GAP_M: f64 = 0.9;
/// No boat sails so far between two frames, but one that the page lost sight of.
const LOST_M: f64 = 10.0;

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

/// What the light lets an eye make out, as in the realistic picture.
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
    finer: f32,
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

/// The waves that carry the dots, as the shader has them.
struct Waves {
    waves: [[f32; 4]; MAXIMUM_WAVES],
    count: usize,
    height_m: f32,
}

impl Waves {
    /// How far a wave carries the water from `calm_m`, a place from the view's
    /// centre where the sea is `depth_m` deep and the eye makes out `seen`.
    /// `carried_m` in simple-trial.wgsl is the original.
    fn displacement_m(&self, calm_m: Vector, depth_m: f32, seen: f32) -> Vector {
        let limit_m = 0.78 * depth_m.max(0.0);
        let share = if limit_m > 0.0 && self.height_m > 0.0 {
            limit_m * (self.height_m / limit_m).min(20.0).tanh() / self.height_m
        } else {
            0.0
        };
        let all: Vector = (self.waves[..self.count].iter())
            .map(|&[x, y, phase_rad, amplitude_m]| {
                let number_per_m = Vector::new(x, y);
                let phase_rad = number_per_m.dot(calm_m) + phase_rad;
                -amplitude_m * phase_rad.sin() * number_per_m.normalize()
            })
            .sum();
        (1.0 + seen * (share - 1.0)) * all
    }

    /// The place on a calm sea of the water that is at `at_m` now.
    fn calm_m(&self, at_m: Vector, depth_m: f32, seen: f32) -> Vector {
        (0..3).fold(at_m, |calm_m, _| {
            at_m - self.displacement_m(calm_m, depth_m, seen)
        })
    }
}

/// Where a boat went through the water, as dashes laid by the distance that its
/// middle, about which it turns, has moved. A dash that is laid never changes, and
/// the water carries it as it does the dots, so leeway, a push and sternway show
/// as what they are, and a boat that turns on the spot lays nothing.
///
/// Compromise: it starts empty when a boat appears, as after joining, because the
/// boat's present speed doesn't tell which way it came.
#[derive(Default)]
struct Path {
    /// The places on a calm sea where dashes begin and end, in turn, and when the
    /// boat was there. After a beginning the dash still grows to the boat.
    marks: VecDeque<(DVec2, f64)>,
}

impl Path {
    /// The boat is at `calm_m` on a calm sea now, after the water drifted.
    fn follow(&mut self, world_geometry: WorldGeometry, calm_m: DVec2, now_s: f64, drift_m: DVec2) {
        for (at_m, _) in &mut self.marks {
            *at_m += drift_m;
        }
        while let Some(&(at_m, _)) = self.marks.back() {
            let way_m = (calm_m - at_m).into();
            let way_m = DVec2::from(world_geometry.minimum_image_displacement_m(way_m));
            if way_m.length() > LOST_M {
                self.marks.clear();
                break;
            }
            let next_m = if self.is_drawing() { DASH_M } else { GAP_M };
            if way_m.length() < next_m {
                break;
            }
            self.marks
                .push_back((at_m + way_m.normalize() * next_m, now_s));
        }
        if self.marks.is_empty() {
            self.marks.push_back((calm_m, now_s));
        }
        while self.marks.len() > 2 && now_s - self.marks[1].1 > PATH_SECONDS {
            self.marks.drain(..2);
        }
    }

    fn is_drawing(&self) -> bool {
        self.marks.len() % 2 == 1
    }

    /// Each dash's ends, the older first, and how much of each still shows.
    fn dashes(&self, calm_m: DVec2, now_s: f64) -> Vec<[(DVec2, f32); 2]> {
        // The growing end is as old as the dash is short, so that the dash fades
        // beside a boat that rests before it is whole.
        let growing =
            (self.marks.back().filter(|_| self.is_drawing())).map(|&(from_m, begun_s)| {
                let whole = (from_m.distance(calm_m) / DASH_M).min(1.0);
                (calm_m, begun_s + whole * (now_s - begun_s))
            });
        let marks: Vec<_> = (self.marks.iter().copied().chain(growing))
            .map(|(at_m, seconds)| {
                let left = 1.0 - (now_s - seconds) / PATH_SECONDS;
                (at_m, left.max(0.0) as f32)
            })
            .collect();
        marks.as_chunks().0.to_vec()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShapeVertex {
    position_m: [f32; 2],
    from_start_m: [f32; 2],
    length_and_radius_m: [f32; 2],
    color: [f32; 4],
    floats: f32,
}

/// Triangles of flat shapes, in metres from the view's centre.
struct Shapes {
    vertices: Vec<ShapeVertex>,
    pixel_m: f32,
    /// Half of the view's width and height.
    view_m: Vector,
}

impl Shapes {
    /// Whether a shape around `corners` that reaches `reach_m` further lies outside
    /// the view.
    fn misses_view(&self, corners: &[Vector], reach_m: f32) -> bool {
        let lowest = corners.iter().copied().fold(Vector::MAX, Vector::min);
        let highest = corners.iter().copied().fold(Vector::MIN, Vector::max);
        lowest.cmpgt(self.view_m + reach_m).any() || highest.cmplt(-self.view_m - reach_m).any()
    }

    /// A line with round ends.
    fn line(&mut self, from: Vector, to: Vector, width_m: f32, color: [f32; 4]) {
        self.fading_line(from, to, width_m, [color; 2]);
    }

    fn fading_line(&mut self, from: Vector, to: Vector, width_m: f32, colors: [[f32; 4]; 2]) {
        let length_m = from.distance(to);
        let along = (to - from).try_normalize().unwrap_or(Vector::X);
        let radius_m = 0.5 * width_m.max(self.pixel_m);
        let reach_m = radius_m + self.pixel_m;
        if self.misses_view(&[from, to], reach_m) {
            return;
        }
        let corner = |x: f32, y: f32| ShapeVertex {
            position_m: (from + along * x + along.perp() * y).to_array(),
            from_start_m: [x, y],
            length_and_radius_m: [length_m, radius_m],
            color: colors[usize::from(x > 0.0)],
            floats: 0.0,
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
        if self.misses_view(corners, 0.0) {
            return;
        }
        for pair in corners[1..].windows(2) {
            self.vertices.extend(
                [corners[0], pair[0], pair[1]].map(|position_m| ShapeVertex {
                    position_m: position_m.to_array(),
                    from_start_m: [0.0; 2],
                    length_and_radius_m: [0.0, f32::MAX],
                    color,
                    floats: 0.0,
                }),
            );
        }
    }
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

    fn path(&mut self, dashes: &[[(Vector, f32); 2]], sea_height_m: f32) {
        let first = self.shapes.vertices.len();
        // The shader moves them with the waves, perhaps into the view.
        self.shapes.view_m += sea_height_m;
        for &[(from, older), (to, newer)] in dashes {
            let colors = [older, newer].map(|left| self.ink(WHITE, 0.85 * left));
            self.shapes.fading_line(from, to, 3.0 * self.line_m, colors);
        }
        self.shapes.view_m -= sea_height_m;
        for vertex in &mut self.shapes.vertices[first..] {
            vertex.floats = 1.0;
        }
    }

    /// Hatched like land, for it is as solid.
    fn wreck(&mut self, scene: &BoatScene, camera_m: Vector, sight: &Sight) {
        let hull = scene.hull_m.map(|point| point - camera_m);
        let middle = hull[4].midpoint(hull[11]);
        let afloat = 1.0 - scene.foundering_seconds / FOUNDERING_SECONDS as f32;
        let shown = afloat.max(0.0) * sight.of(middle);
        let edge = rounded(&hull);
        // Water would show through a wreck in the dark. As on land in the shader,
        // it does only where the wreck can't be made out.
        let hides = smoothstep(0.0, 0.02, shown);
        self.shapes.fill(&edge, self.ink(WATER, hides));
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

        for ends in [scene.rudder_m, scene.sail_m] {
            let [from, to] = ends.map(|point| point - camera_m);
            for (width, ink) in [(5.5, OUTLINE), (3.0, WHITE)] {
                self.shapes
                    .line(from, to, width * self.line_m, self.ink(ink, 1.0));
            }
        }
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
    paths: HashMap<String, Path>,
    /// Seconds drawn so far.
    drawn_s: f64,
    /// How often the step between dots has doubled. Between whole numbers the dots
    /// that the next doubling leaves out fade.
    doublings: Option<f32>,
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
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x4, 4 => Float32],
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
            paths: HashMap::new(),
            drawn_s: 0.0,
            doublings: None,
        }
    }

    /// Where the step between dots stands on its way to the one for `pixel_m`.
    fn doublings(&mut self, pixel_m: f32, elapsed_s: f32) -> f32 {
        let wanted = (STEP_PIXELS as f32 * pixel_m / FINEST_STEP_M as f32)
            .log2()
            .ceil()
            .max(0.0);
        // Dots further behind would be too many.
        let doublings = (self.doublings.unwrap_or(wanted)).clamp(wanted - 1.0, wanted + 1.0);
        let most = STEP_DOUBLINGS_PER_S * elapsed_s;
        *self
            .doublings
            .insert(doublings + (wanted - doublings).clamp(-most, most))
    }

    /// The boats' paths, in metres from the view's centre on a calm sea.
    fn follow_boats(
        &mut self,
        frame: &SimpleTrialFrame,
        waves: &Waves,
        water_height_m: f32,
        drift_m: DVec2,
        sight: &Sight,
    ) -> Vec<[(Vector, f32); 2]> {
        let mut paths = std::mem::take(&mut self.paths);
        let mut dashes = Vec::new();
        for (index, scene) in frame.scenes.iter().enumerate() {
            if scene.wreck || scene.trader {
                continue;
            }
            let key = scene.id.clone().unwrap_or_else(|| format!("#{index}"));
            let at_m = scene.hull_m[0].midpoint(scene.hull_m[7].midpoint(scene.hull_m[8]));
            let from_camera_m = at_m - frame.camera_m;
            let vertex = std::array::from_fn(|axis| {
                (f64::from(at_m[axis]) / self.ground.cell_m).round() as i64
            });
            let depth_m = (self.ground.at(vertex)).map_or(-DEEPEST_M, |(ground_m, _)| {
                water_height_m - f32::from(ground_m)
            });
            let calm_m = waves.calm_m(from_camera_m, depth_m, sight.of(from_camera_m));
            let calm_m = (frame.camera_m + calm_m).as_dvec2();
            let mut path = paths.remove(&key).unwrap_or_default();
            path.follow(frame.world_geometry, calm_m, self.drawn_s, drift_m);
            dashes.extend(path.dashes(calm_m, self.drawn_s).iter().map(|ends| {
                ends.map(|(at_m, left)| {
                    let from_camera_m = (at_m - frame.camera_m.as_dvec2()).into();
                    let from_camera_m =
                        (frame.world_geometry).minimum_image_displacement_m(from_camera_m);
                    (DVec2::from(from_camera_m).as_vec2(), left)
                })
            }));
            self.paths.insert(key, path);
        }
        dashes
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

        self.drawn_s += frame.elapsed_seconds;
        let drift_m = water_drift_m_s(&environment) * frame.elapsed_seconds;
        self.drift_m = std::array::from_fn(|axis| {
            (self.drift_m[axis] + drift_m[axis]).rem_euclid(GRID_PERIOD_M)
        });
        let doublings = self.doublings(pixel_m, frame.elapsed_seconds as f32);
        let step_m = FINEST_STEP_M * f64::from(doublings.ceil().exp2());
        let finer = 1.0 - (doublings.ceil() - doublings);
        let table = ocean_wave_table(world_geometry, match_seed, tick, fraction);
        let mut waves = Waves {
            waves: [[0.0; 4]; MAXIMUM_WAVES],
            count: 0,
            height_m: 0.0,
        };
        let mut squares_m2 = 0.0;
        for (wave, (mode, amplitude_m)) in waves
            .waves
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
            waves.count += 1;
        }
        waves.height_m = 4.0 * (0.5 * squares_m2 as f32).sqrt();
        let mut sketch = Sketch {
            shapes: Shapes {
                vertices: Vec::new(),
                pixel_m,
                view_m: 0.5 * Vector::from(view_m),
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
        let dashes = self.follow_boats(frame, &waves, environment.water_height_m, drift_m, &sight);
        sketch.path(&dashes, waves.height_m);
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

        // Waves carry dots into the view from this far outside it.
        let reach_m = view_m.map(|length_m| 0.5 * f64::from(length_m) + f64::from(waves.height_m));
        // The first of them stays when the step doubles.
        let dots = reach_m.map(|reach_m| (2.0 * reach_m / step_m) as u32 + 3);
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
                    ((-west_m).rem_euclid(2.0 * step_m) - 2.0 * step_m - reach_m[axis]) as f32
                }),
                center_m: camera_m.map(|length_m| length_m.rem_euclid(GRID_PERIOD_M) as f32),
                cell_m: self.ground.cell_m as f32,
                pixel_m,
                line_m,
                step_m: step_m as f32,
                dots_across: dots[0],
                wave_count: waves.count as u32,
                water_height_m: environment.water_height_m,
                sea_height_m: waves.height_m,
                // With the board down, which a Salvage Run lifts over shoals.
                draft_m: dinghy_parameters().draft_m as f32 + sinkage_m,
                rain_transmittance: rain_transmittance(environment.weather.rain_intensity),
                seen_by_sky: sight.under(sight.light),
                finer,
                colors: [WATER, STOP, ICE, PALE].map(|ink| inked(ink, sun_height, 1.0)),
                waves: waves.waves,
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

    /// The path of a boat that was at `places` in frames `FRAME_S` apart, over a
    /// water that stands still.
    fn path_through(places: impl IntoIterator<Item = DVec2>) -> Path {
        let mut path = Path::default();
        for (frame, at_m) in places.into_iter().enumerate() {
            let now_s = FRAME_S * frame as f64;
            path.follow(WorldGeometry::default(), at_m, now_s, DVec2::ZERO);
        }
        path
    }

    const FRAME_S: f64 = 1.0 / 60.0;

    #[test]
    fn a_dash_stays_on_the_water_where_the_boat_laid_it() {
        // It sails 2 m/s along x for 3 s, then backs at 1 m/s and is pushed aside.
        let place = |frame: usize| {
            let backing_s = (frame as f64 * FRAME_S - 3.0).max(0.0);
            let sailed_s = frame as f64 * FRAME_S - backing_s;
            DVec2::new(2.0 * sailed_s - backing_s, 0.5 * backing_s)
        };
        let earlier = path_through((0..240).map(place));
        let mut later = path_through((0..240).map(place));
        let drift_m = DVec2::new(0.01, -0.02);
        for frame in 240..300 {
            let now_s = FRAME_S * frame as f64;
            let at_m = place(frame) + (frame - 239) as f64 * drift_m;
            later.follow(WorldGeometry::default(), at_m, now_s, drift_m);
        }
        assert!(earlier.marks.len() >= 4);
        assert!(later.marks.len() > earlier.marks.len());
        for ((laid_m, _), (kept_m, _)) in earlier.marks.iter().zip(&later.marks) {
            assert!(kept_m.distance(laid_m + 60.0 * drift_m) < 1.0e-9);
        }
    }

    #[test]
    fn a_boat_that_only_rocks_and_turns_leaves_no_path() {
        let rocking = (0..600).map(|frame| 0.2 * DVec2::from_angle(0.1 * f64::from(frame)));
        let path = path_through(rocking);
        let half_beam_m = 0.5 * dinghy_parameters().hull.beam_m;
        for [(from_m, _), (to_m, _)] in path.dashes(DVec2::ZERO, 10.0) {
            assert!(from_m.length().max(to_m.length()) < half_beam_m);
        }
    }

    #[test]
    fn the_path_fades_beside_a_boat_that_slipped_a_little_and_rests() {
        let slipped_m = |frame: usize| DVec2::new((0.5 * FRAME_S * frame as f64).min(1.0), 0.0);
        let path = path_through((0..60 * 60).map(slipped_m));
        for [(_, older), (_, newer)] in path.dashes(DVec2::X, 60.0) {
            assert_eq!([older, newer], [0.0; 2]);
        }
    }

    #[test]
    fn a_path_grows_and_fades_steadily() {
        const SPEED_M_S: f64 = 3.0;
        let place = |frame: usize| DVec2::new(SPEED_M_S * FRAME_S * frame as f64, 0.0);
        // Each metre as much as it is opaque.
        let shown_m = |frame: usize| {
            let path = path_through((0..=frame).map(place));
            (path.dashes(place(frame), FRAME_S * frame as f64).iter())
                .map(|[(from_m, older), (to_m, newer)]| {
                    from_m.distance(*to_m) * f64::from(older + newer) / 2.0
                })
                .sum::<f64>()
        };
        for frame in 600..660 {
            let change_m = (shown_m(frame + 1) - shown_m(frame)).abs();
            assert!(
                change_m < 1.5 * SPEED_M_S * FRAME_S,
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
                view_m: Vector::splat(10.0),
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
