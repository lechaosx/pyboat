//! Each known boat's recent track on the water and the white water it leaves
//! there, laid out as ribbons for the wake pass.

use std::collections::{HashMap, VecDeque};

use bytemuck::{Pod, Zeroable};
use rapier2d_f64::prelude::Vector as PhysicsVector;
use simulation::{HullParameters, TICKS_PER_SECOND, WorldGeometry, hull_outline_m};

use crate::BoatScene;

/// Whitecap foam's area e-folds in 1.4 to 4.8 s (Callaghan et al. 2012,
/// J. Geophys. Res. 117, C09015); this is the range's geometric centre.
/// Compromise: a dinghy's shallower bubble cloud may degas sooner.
pub(crate) const FOAM_EFOLDING_S: f64 = 2.6;

/// Surface films hold a share of the foam as a thin streaky film long after
/// its plume has degassed. Compromise: no measurement of how long the film
/// lasts was found; ten dense e-foldings leave a dinghy's trail of sparse
/// streaks many boat lengths long, as photographs of sailing boats show.
const FILM_EFOLDING_S: f64 = 10.0 * FOAM_EFOLDING_S;

/// The share of the foam the film holds: with surfactant in the water,
/// foam's area-time integral is about three times its plume-fed one
/// (Callaghan, Deane and Stokes 2017, J. Geophys. Res. Oceans 122).
const FILM_SHARE: f64 = 2.0 * FOAM_EFOLDING_S / (FILM_EFOLDING_S - FOAM_EFOLDING_S);

/// The shares of white water `age_s` old that dense foam and thin film still
/// cover. All of it starts dense; the dense foam e-folds as its plume
/// degasses, and the film it leaves fades ten times slower.
pub fn foam_shares(age_s: f64) -> [f64; 2] {
    let dense = (-age_s / FOAM_EFOLDING_S).exp();
    [
        dense,
        FILM_SHARE * ((-age_s / FILM_EFOLDING_S).exp() - dense),
    ]
}

/// How long a track lasts: film older than this covers less than one step
/// of the 8-bit wake field.
fn track_span_s() -> f64 {
    FILM_EFOLDING_S * (255.0 * FILM_SHARE).ln()
}

const SAMPLE_INTERVAL_S: f64 = 0.25;

/// Once its dense foam has e-folded four times, a track keeps a sample a
/// second, which the film's slow fade needs. Compromise: in a turn its film
/// is drawn along chords of a second of track.
const THINNING_AGE_S: f64 = 4.0 * FOAM_EFOLDING_S;
const FILM_SAMPLE_INTERVAL_S: f64 = 1.0;

/// Breaking turbulence dissipates energy in proportion to the volume of the
/// bubbly flow beneath a growing whitecap, 0.88 W per kg of that water
/// (Callaghan, Deane and Stokes 2016, Geophys. Res. Lett. 43, eq. 12).
const BREAKING_DISSIPATION_W_KG: f64 = 0.88;

const WATER_DENSITY_KG_M3: f64 = 1025.0;

const GRAVITY_M_S2: f64 = 9.81;

/// The share of a hull's wave-making power that breaks into white water.
/// Compromise: provisional, with no measurement behind it; it stands in for
/// a measured relation between a hull's breaking and its wave-making. It is
/// chosen against photographs of small sailing boats from above under high
/// and low Sun and overcast: a dinghy beating at about hull speed leaves
/// almost no foam, and one reaching fast a trail of flecks and lace about a
/// beam wide.
const BREAKING_SHARE: f64 = 0.1;

/// The surface area of actively breaking water a hull keeps at
/// `speed_m_s` through the water: its breaking power over the power each
/// square metre of bubbly flow dissipates, as deep as the plume that foam
/// e-folding in `FOAM_EFOLDING_S` marks, 0.07 τ^0.74 m (Callaghan et al.
/// 2016, eq. 13).
fn breaking_area_m2(hull: HullParameters, speed_m_s: f64) -> f64 {
    let plume_depth_m = 0.07 * FOAM_EFOLDING_S.powf(0.74);
    BREAKING_SHARE * havelock_wave_resistance_n(hull, speed_m_s) * speed_m_s
        / (BREAKING_DISSIPATION_W_KG * WATER_DENSITY_KG_M3 * plume_depth_m)
}

/// The wave resistance of a pressure patch p₀(1 − (2x/L)²)(1 − (2y/B)²)
/// carrying the hull's weight over its length and beam, at half its mean
/// draft, moving at `speed_m_s` over deep water (Havelock 1932, Proc. R.
/// Soc. A 138): k₀²/(πρU²) ∫ |P̂(k cos θ, k sin θ)|² e^(−2k z) sec⁵θ dθ with
/// k = k₀ sec²θ and k₀ = g/U². Its humps and hollows follow the Froude
/// number, as a displacement hull's do.
pub(crate) fn havelock_wave_resistance_n(hull: HullParameters, speed_m_s: f64) -> f64 {
    let (length_m, beam_m) = (hull.length_m, hull.beam_m);
    if speed_m_s <= 0.0 {
        return 0.0;
    }
    let patch_area_m2 = 4.0 * length_m * beam_m / 9.0;
    let peak_pa = hull.mass_kg * GRAVITY_M_S2 / patch_area_m2;
    let depth_m = 0.5 * hull.mass_kg / WATER_DENSITY_KG_M3 / patch_area_m2;
    let k0 = GRAVITY_M_S2 / (speed_m_s * speed_m_s);
    // Waves whose amplitude e^(−k z) has fallen under e^(−20) add nothing.
    let deepest = 2.0 * k0 * depth_m / 40.0;
    if deepest >= 1.0 {
        return 0.0;
    }
    let widest_rad = deepest.sqrt().acos();
    let steps = 128;
    let step_rad = widest_rad / f64::from(steps);
    let mut sum = 0.0;
    for index in 0..steps {
        let theta = (f64::from(index) + 0.5) * step_rad;
        let (sine, cosine) = theta.sin_cos();
        let k = k0 / (cosine * cosine);
        let transform = peak_pa
            * patch_axis_transform(k * cosine, 0.5 * length_m)
            * patch_axis_transform(k * sine, 0.5 * beam_m)
            * (-k * depth_m).exp();
        sum += transform * transform / cosine.powi(5);
    }
    k0 * k0 / (std::f64::consts::PI * WATER_DENSITY_KG_M3 * speed_m_s * speed_m_s) * sum * step_rad
}

/// ∫ (1 − (x/a)²) e^(ikx) dx over |x| < a.
fn patch_axis_transform(k: f64, a: f64) -> f64 {
    let ka = k * a;
    if ka.abs() < 1.0e-3 {
        return 4.0 * a / 3.0;
    }
    4.0 * (ka.sin() - ka * ka.cos()) / (k * k * k * a * a)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TrackSample {
    time_s: f64,
    /// Where the bow was in the water's mean frame, leaving out the waves'
    /// orbital displacement then, moved since with the water's drift.
    bow_m: PhysicsVector,
    /// Distance along the bow's track through the water since the track
    /// began, which anchors the foam's texture to the water.
    along_m: f64,
    /// The bow's speed through the water then.
    speed_m_s: f64,
    breaking_area_m2: f64,
}

struct Track {
    hull: HullParameters,
    samples: VecDeque<TrackSample>,
    drift_m_s: PhysicsVector,
    bow_m: PhysicsVector,
    forward: PhysicsVector,
    orbital_m: PhysicsVector,
    seen: bool,
}

/// The tracks of the boats in view, sampled on a fixed clock of world time.
#[derive(Default)]
pub struct WakeTracks {
    tracks: HashMap<String, Track>,
    time_s: Option<f64>,
}

/// The surface water's motion at a boat: its mean drift, the waves'
/// orbital displacement from its mean place and orbital velocity at the bow,
/// and the water velocity the boat's hull takes.
#[derive(Clone, Copy, Debug, Default)]
pub struct WaterMotion {
    pub drift_m_s: PhysicsVector,
    pub orbital_m: PhysicsVector,
    pub orbital_m_s: PhysicsVector,
    pub hull_water_m_s: PhysicsVector,
}

/// The velocity of what floats on the water: the current's and the whole surface
/// drift's.
pub fn water_drift_m_s(sample: &game::WorldEnvironment) -> PhysicsVector {
    sample.ocean.current_velocity_m_s.as_dvec2()
        + PhysicsVector::from(game::surface_drift_m_s(
            &sample.wave_forcing,
            f64::from(sample.celestial.geographic_latitude_degrees),
        ))
}

/// The surface water's motion at `boat` at world time `time_s`: the
/// current and the whole surface drift there, the whole sea's orbital
/// motion at the bow, and the water velocity the simulation gives its hull.
/// Compromise: the bow's orbital motion stands in for the hull's, whose
/// waterplane smooths the short waves'.
pub fn water_motion(
    world_geometry: WorldGeometry,
    match_seed: u64,
    time_s: f64,
    boat: &WakeBoat,
) -> WaterMotion {
    let ticks = time_s * TICKS_PER_SECOND as f64;
    let (tick, fraction) = (ticks.floor() as u64, ticks.fract() as f32);
    let (sample, hull) = game::procedural_boat_world_environment(
        world_geometry,
        match_seed,
        tick,
        boat.centre_m,
        boat.heading_rad,
        boat.hull,
    );
    let displacement = |tick| {
        game::sea_orbital_displacement_m(
            world_geometry,
            match_seed,
            tick,
            fraction,
            boat.bow_m.as_vec2(),
            &sample.sea,
        )
    };
    let orbital_m = displacement(tick);
    WaterMotion {
        drift_m_s: water_drift_m_s(&sample),
        orbital_m,
        orbital_m_s: (orbital_m - displacement(tick.saturating_sub(1))) * TICKS_PER_SECOND as f64,
        hull_water_m_s: hull.true_water_velocity_m_s,
    }
}

/// One boat as the tracks take it each frame: its bow, the centre and
/// heading of its hull, its velocity, and the waves' present orbital
/// displacement at its bow.
#[derive(Clone, Copy, Debug)]
pub struct WakeBoat {
    pub bow_m: PhysicsVector,
    pub centre_m: PhysicsVector,
    pub heading_rad: f64,
    pub velocity_m_s: PhysicsVector,
    pub orbital_m: PhysicsVector,
    pub hull: HullParameters,
}

impl WakeBoat {
    /// The boat `scene` draws at world time `time_s`; without its sea, the
    /// waves carry it nowhere.
    pub fn of_scene(
        scene: &BoatScene,
        world_geometry: WorldGeometry,
        match_seed: u64,
        time_s: f64,
    ) -> Self {
        let bow_m = scene.hull_m[0].as_dvec2();
        let stern_m = (0.5 * (scene.hull_m[7] + scene.hull_m[8])).as_dvec2();
        let ticks = time_s * TICKS_PER_SECOND as f64;
        Self {
            bow_m,
            centre_m: 0.5 * (bow_m + stern_m),
            heading_rad: (bow_m - stern_m).to_angle(),
            velocity_m_s: scene.velocity_m_s.as_dvec2(),
            orbital_m: scene.sea.map_or(PhysicsVector::ZERO, |sea| {
                game::sea_orbital_displacement_m(
                    world_geometry,
                    match_seed,
                    ticks.floor() as u64,
                    ticks.fract() as f32,
                    bow_m.as_vec2(),
                    &sea,
                )
            }),
            hull: scene.hull,
        }
    }
}

impl WakeTracks {
    /// Advances the tracks to world time `time_s` with `boats` keyed by
    /// `keys`; boats missing from them lose their tracks. `water` gives the
    /// water's motion at a boat, which a track takes when it samples. A clock
    /// jumping forward beyond a track's span, or back by more than dense
    /// foam's e-folding, starts every track afresh; the tracks keep the
    /// latest time they have seen through smaller steps back, which
    /// prediction takes when a late snapshot resets its tick, so a step back
    /// stalls them no longer than dense foam lasts.
    pub fn update(
        &mut self,
        world_geometry: WorldGeometry,
        time_s: f64,
        keys: &[String],
        boats: &[WakeBoat],
        water: impl Fn(&WakeBoat) -> WaterMotion,
    ) {
        let step_s = self.time_s.map_or(0.0, |latest| time_s - latest);
        if step_s > track_span_s() || step_s < -FOAM_EFOLDING_S {
            self.tracks.clear();
            self.time_s = None;
        }
        let elapsed_s = step_s.max(0.0);
        let span_s = track_span_s();
        let time_s = self.time_s.map_or(time_s, |latest| latest.max(time_s));
        self.time_s = Some(time_s);
        for track in self.tracks.values_mut() {
            track.seen = false;
            // Compromise: every sample of a track moves with the water at its
            // boat.
            for sample in &mut track.samples {
                sample.bow_m += track.drift_m_s * elapsed_s;
            }
        }
        for (key, boat) in keys.iter().zip(boats) {
            let track = self.tracks.entry(key.clone()).or_insert_with(|| {
                let water = water(boat);
                Track {
                    hull: boat.hull,
                    samples: straight_past(boat, water, time_s, sample_phase_s(key)),
                    drift_m_s: water.drift_m_s,
                    bow_m: boat.bow_m,
                    forward: PhysicsVector::from_angle(boat.heading_rad),
                    orbital_m: boat.orbital_m,
                    seen: false,
                }
            });
            track.seen = true;
            track.hull = boat.hull;
            track.bow_m = boat.bow_m;
            track.forward = PhysicsVector::from_angle(boat.heading_rad);
            track.orbital_m = boat.orbital_m;
            let last = *track
                .samples
                .back()
                .expect("a track keeps its newest sample");
            if time_s - last.time_s >= SAMPLE_INTERVAL_S {
                let water = water(boat);
                track.drift_m_s = water.drift_m_s;
                let speed_m_s = (boat.velocity_m_s - water.hull_water_m_s).length();
                let bow_m = boat.bow_m - water.orbital_m;
                track.samples.push_back(TrackSample {
                    time_s,
                    bow_m,
                    along_m: last.along_m
                        + displacement(world_geometry, last.bow_m, bow_m).length(),
                    speed_m_s,
                    breaking_area_m2: breaking_area_m2(boat.hull, speed_m_s),
                });
            }
            // The newest sample past the thinning age is removed when its
            // neighbours lie within the film's interval of each other.
            let aged = track
                .samples
                .partition_point(|sample| time_s - sample.time_s > THINNING_AGE_S);
            if (2..track.samples.len()).contains(&aged)
                && track.samples[aged].time_s - track.samples[aged - 2].time_s
                    <= FILM_SAMPLE_INTERVAL_S
            {
                track.samples.remove(aged - 1);
            }
            while track
                .samples
                .front()
                .is_some_and(|sample| time_s - sample.time_s > span_s)
                && track.samples.len() > 1
            {
                track.samples.pop_front();
            }
        }
        self.tracks.retain(|_, track| track.seen);
    }
}

/// A boat first seen has sailed straight through the water at its present
/// velocity. Compromises: a boat first seen in a turn takes a straight past
/// until its own track replaces it, as the turn's arc would draw full
/// circles; and as interest reaches only 2.5 m beyond the view's corners,
/// boats sail into view with this past rather than their own, and the wakes
/// of boats beyond it are missing.
fn straight_past(
    boat: &WakeBoat,
    water: WaterMotion,
    time_s: f64,
    phase_s: f64,
) -> VecDeque<TrackSample> {
    let through_water_m_s = boat.velocity_m_s - water.orbital_m_s - water.drift_m_s;
    let speed_m_s = through_water_m_s.length();
    let breaking_area_m2 = breaking_area_m2(
        boat.hull,
        (boat.velocity_m_s - water.hull_water_m_s).length(),
    );
    let span_s = if speed_m_s > 0.0 { track_span_s() } else { 0.0 };
    let mut ages = vec![phase_s];
    loop {
        let age_s = *ages.last().unwrap();
        let next_s = age_s
            + if age_s < THINNING_AGE_S {
                SAMPLE_INTERVAL_S
            } else {
                FILM_SAMPLE_INTERVAL_S
            };
        if next_s > span_s {
            break;
        }
        ages.push(next_s);
    }
    ages.into_iter()
        .rev()
        .map(|age_s| TrackSample {
            time_s: time_s - age_s,
            bow_m: boat.bow_m - water.orbital_m - through_water_m_s * age_s,
            along_m: speed_m_s * (track_span_s() - age_s),
            speed_m_s,
            breaking_area_m2,
        })
        .collect()
}

/// How long before its first sight a track's newest sample is taken, spread
/// over the sampling interval by its key, so tracks first seen together
/// sample, and query their water, in different frames.
fn sample_phase_s(key: &str) -> f64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    (hasher.finish() % 1024) as f64 / 1024.0 * SAMPLE_INTERVAL_S
}

fn displacement(
    world_geometry: WorldGeometry,
    from: PhysicsVector,
    to: PhysicsVector,
) -> PhysicsVector {
    PhysicsVector::from(world_geometry.minimum_image_displacement_m((to - from).into()))
}

/// How far the foam's short shadow reaches across the water at most.
/// Compromise: under a Sun lower than about 10° the shadow of foam 2 cm
/// thick would reach further. Keep synchronized with
/// `WAKE_FOAM_SHADOW_REACH_M` in wake.wgsl.
const FOAM_SHADOW_REACH_M: f32 = 0.12;

/// A vertex of a wake ribbon: its place in the field's clip space, its
/// distance across the track (positive to port) and along it through the
/// water, then the white water there as `wake-field.wgsl` reads it. Each
/// patch of white water covers the share of the water its foam's first and
/// film's second share give.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WakeVertex {
    pub clip: [f32; 2],
    pub lateral_m: f32,
    pub along_m: f32,
    /// The bow's white water beside the track: the distance of its inner
    /// edge from the track and the width it would cover if solid.
    pub band_m: [f32; 2],
    pub band_shares: [f32; 2],
    /// The stern's strip on the track: the half-width it would cover if
    /// solid.
    pub strip_half_m: f32,
    pub strip_shares: [f32; 2],
    /// How many times the eddies behind the hull have widened the foam here.
    pub spread: f32,
    pub texel_m: f32,
}

/// What the wake pass draws this frame: the ribbons, the field's texels
/// across and down, and the field's corner from the view centre and inverse
/// size in metres, as the scene reads it.
pub struct WakeFieldFrame {
    pub vertices: Vec<WakeVertex>,
    pub texels: [u32; 2],
    pub mapping: [f32; 4],
}

impl WakeTracks {
    /// The times and places a boat's track passed in the last `span_s`, up to the
    /// boat now, from `camera_m`; for the simple trial.
    pub fn simple_trial_path(
        &self,
        key: &str,
        world_geometry: WorldGeometry,
        camera_m: PhysicsVector,
        span_s: f64,
    ) -> Vec<(f64, PhysicsVector)> {
        let (Some(now_s), Some(track)) = (self.time_s, self.tracks.get(key)) else {
            return Vec::new();
        };
        track
            .samples
            .iter()
            .map(|sample| (sample.time_s, sample.bow_m + track.orbital_m))
            .chain([(now_s, track.bow_m)])
            .skip_while(|(time_s, _)| now_s - time_s > span_s)
            .map(|(time_s, at_m)| (time_s, displacement(world_geometry, camera_m, at_m)))
            .collect()
    }

    /// The ribbons of every track over a field covering a view of
    /// `view_size_m` about `camera_m`, at two scene pixels of
    /// `scene_footprint_m` per texel. `mapping` is zero when no foam shows.
    pub fn field(
        &self,
        world_geometry: WorldGeometry,
        camera_m: PhysicsVector,
        view_size_m: [f32; 2],
        scene_footprint_m: f32,
    ) -> WakeFieldFrame {
        let texel_m = 2.0 * scene_footprint_m;
        let margin_m = FOAM_SHADOW_REACH_M + texel_m;
        let texels =
            view_size_m.map(|size| ((size + 2.0 * margin_m) / texel_m).ceil().max(1.0) as u32);
        let size_m = texels.map(|count| count as f32 * texel_m);
        let corner_m = size_m.map(|size| -0.5 * size);
        let time_s = self.time_s.unwrap_or_default();
        // Whether anything within `reach_m` of a place lies in the field.
        let near = |relative_m: PhysicsVector, reach_m: f64| {
            (0..2).all(|axis| relative_m[axis].abs() <= f64::from(0.5 * size_m[axis]) + reach_m)
        };
        let mut ribbons = Vec::new();
        for track in self.tracks.values() {
            let mut ribbon_vertices = Vec::new();
            ribbon(
                track,
                world_geometry,
                camera_m,
                time_s,
                near,
                |relative_m| {
                    [
                        2.0 * (relative_m.x as f32 - corner_m[0]) / size_m[0] - 1.0,
                        1.0 - 2.0 * (relative_m.y as f32 - corner_m[1]) / size_m[1],
                    ]
                },
                texel_m,
                &mut ribbon_vertices,
            );
            if shows(&ribbon_vertices, texel_m) {
                ribbons.push(ribbon_vertices);
            }
        }
        let shows = !ribbons.is_empty();
        WakeFieldFrame {
            vertices: ribbons.concat(),
            texels,
            mapping: if shows {
                [
                    corner_m[0],
                    corner_m[1],
                    size_m[0].recip(),
                    size_m[1].recip(),
                ]
            } else {
                [0.0; 4]
            },
        }
    }
}

/// Whether a ribbon draws foam the field can hold inside it: white water
/// covering at least one 8-bit step of a texel across the track.
fn shows(vertices: &[WakeVertex], texel_m: f32) -> bool {
    let faintest_m = texel_m / 255.0;
    let (lowest, highest) = vertices
        .iter()
        .filter(|vertex| {
            vertex.band_m[1] * (vertex.band_shares[0] + vertex.band_shares[1]) >= faintest_m
                || 2.0 * vertex.strip_half_m * (vertex.strip_shares[0] + vertex.strip_shares[1])
                    >= faintest_m
        })
        .fold(
            ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
            |(lowest, highest), vertex| {
                (
                    [0, 1].map(|axis| lowest[axis].min(vertex.clip[axis])),
                    [0, 1].map(|axis| highest[axis].max(vertex.clip[axis])),
                )
            },
        );
    (0..2).all(|axis| lowest[axis] <= 1.0 && highest[axis] >= -1.0)
}

/// A point on a track's spine: its distance back from the bow along the
/// bow's path through the water, its place from the view centre, the time
/// since the bow passed it, the distance along the track through the
/// water, and the bow's speed through it and breaking area when the bow
/// passed.
#[derive(Clone, Copy)]
struct SpinePoint {
    back_m: f64,
    relative_m: PhysicsVector,
    age_s: f64,
    along_m: f64,
    speed_m_s: f64,
    breaking_area_m2: f64,
}

impl SpinePoint {
    fn lerp(self, other: Self, t: f64) -> Self {
        Self {
            back_m: self.back_m + (other.back_m - self.back_m) * t,
            relative_m: self.relative_m + (other.relative_m - self.relative_m) * t,
            age_s: self.age_s + (other.age_s - self.age_s) * t,
            along_m: self.along_m + (other.along_m - self.along_m) * t,
            speed_m_s: self.speed_m_s + (other.speed_m_s - self.speed_m_s) * t,
            breaking_area_m2: self.breaking_area_m2
                + (other.breaking_area_m2 - self.breaking_area_m2) * t,
        }
    }
}

fn spine_at(spine: &[SpinePoint], back_m: f64) -> SpinePoint {
    let next = spine
        .partition_point(|point| point.back_m < back_m)
        .clamp(1, spine.len() - 1);
    let (first, second) = (spine[next - 1], spine[next]);
    let span_m = second.back_m - first.back_m;
    first.lerp(second, ((back_m - first.back_m) / span_m).clamp(0.0, 1.0))
}

/// The widest half-breadth of the hull of `outline` from the bow to `back_m`
/// aft of it: the water its sides have pushed aside, where the bow's white
/// water lies.
fn pushed_half_breadth_m(hull: HullParameters, outline: &[PhysicsVector; 15], back_m: f64) -> f64 {
    let mut widest_m: f64 = 0.0;
    let mut previous = (0.0, 0.0);
    for point in &outline[..8] {
        let station = (0.5 * hull.length_m - point.x, point.y.abs());
        if station.0 >= back_m {
            let t = (back_m - previous.0) / (station.0 - previous.0).max(1.0e-9);
            return widest_m.max(previous.1 + (station.1 - previous.1) * t.clamp(0.0, 1.0));
        }
        widest_m = widest_m.max(station.1);
        previous = station;
    }
    widest_m
}

#[allow(clippy::too_many_arguments)]
fn ribbon(
    track: &Track,
    world_geometry: WorldGeometry,
    camera_m: PhysicsVector,
    time_s: f64,
    near: impl Fn(PhysicsVector, f64) -> bool,
    clip: impl Fn(PhysicsVector) -> [f32; 2],
    texel_m: f32,
    vertices: &mut Vec<WakeVertex>,
) {
    let hull = track.hull;
    let newest = track
        .samples
        .back()
        .expect("a track keeps its newest sample");
    // The samples ride the waves' present displacement at the bow, so the
    // white water beside the hull moves with it. Compromise: farther back
    // the track rides the bow's displacement rather than its own water's.
    let orbital_m = track.orbital_m;
    let head_along_m = newest.along_m
        + displacement(world_geometry, newest.bow_m, track.bow_m - orbital_m).length();
    let mut spine = vec![SpinePoint {
        back_m: 0.0,
        relative_m: displacement(world_geometry, camera_m, track.bow_m),
        age_s: 0.0,
        along_m: head_along_m,
        speed_m_s: newest.speed_m_s,
        breaking_area_m2: newest.breaking_area_m2,
    }];
    for sample in track.samples.iter().rev() {
        let previous = *spine.last().unwrap();
        let relative_m = displacement(world_geometry, camera_m, sample.bow_m + orbital_m);
        let step_m = (relative_m - previous.relative_m).length();
        if step_m < 1.0e-3 {
            continue;
        }
        spine.push(SpinePoint {
            back_m: previous.back_m + step_m,
            relative_m,
            age_s: time_s - sample.time_s,
            along_m: sample.along_m,
            speed_m_s: sample.speed_m_s,
            breaking_area_m2: sample.breaking_area_m2,
        });
    }
    if spine.len() < 2 {
        return;
    }
    let length_m = hull.length_m;
    let entry_m = hull.bow_length_m;
    let longest_m = spine.last().unwrap().back_m;
    // The spine's own points, the hull's stations and its stern, where the
    // stern's strip starts.
    let outline = hull_outline_m(hull);
    let mut stations: Vec<f64> = spine.iter().map(|point| point.back_m).collect();
    stations.extend(
        outline[..8]
            .iter()
            .map(|point| 0.5 * length_m - point.x)
            .filter(|&back_m| back_m < longest_m),
    );
    if length_m < longest_m {
        stations.push(length_m);
    }
    stations.sort_by(f64::total_cmp);
    stations.dedup_by(|a, b| (*a - *b).abs() < 1.0e-3);
    // The hull's length lies along its present centreline, and the wake
    // eases onto the bow's path over the next hull length, so the white
    // water beside the hull stays beside it as its stern skids in a turn.
    let bow_relative_m = spine[0].relative_m;
    let points: Vec<SpinePoint> = stations
        .iter()
        .map(|&back_m| {
            let mut point = spine_at(&spine, back_m);
            let on_path = ((back_m - length_m) / length_m).clamp(0.0, 1.0);
            point.relative_m =
                (bow_relative_m - track.forward * back_m).lerp(point.relative_m, on_path);
            point
        })
        .collect();
    let mut previous_pair: Option<[WakeVertex; 2]> = None;
    for (index, point) in points.iter().enumerate() {
        let before = points[index.saturating_sub(1)];
        let after = points[(index + 1).min(points.len() - 1)];
        let incoming = (point.relative_m - before.relative_m).normalize_or_zero();
        let outgoing = (after.relative_m - point.relative_m).normalize_or_zero();
        let tangent = (incoming + outgoing).normalize_or(outgoing);
        // Toward port, the spine runs from the bow aft.
        let port = PhysicsVector::new(tangent.y, -tangent.x);
        // The turbulent wake widens as a momentum wake does, as the cube
        // root of the distance behind the hull, and spreads its foam over
        // that width. The distance is how far the hull has gone through
        // the water at its speed then, so the foam behind a boat that
        // stops keeps spreading as it ages. Compromise: the film thins as
        // it spreads, where real surface films gather into narrow streaks
        // along the lines where the water converges, so on a reach the
        // film falls below sight after about 20 to 25 s.
        let behind_m = point.age_s * point.speed_m_s - length_m;
        let spread = (1.0 + behind_m.max(0.0) / length_m).cbrt();
        // Compromises: the breaking area splits into four equal shares, one
        // beside each side of the bow and two across the stern's strip, as
        // the pressure patch, symmetric fore and aft, radiates alike from
        // both ends, and each share is spread along the hull's entrance; and
        // the bow's white water stays beside the hull rather than also
        // running out along the first divergent crest. The bow's wave
        // breaks along the entrance, so its band widens from nothing at the
        // stem to its full width at the entrance's end. Compromise: the
        // entrance then holds half the breaking area the share gives it.
        let band_width_m =
            point.breaking_area_m2 / (4.0 * entry_m) * (point.back_m / entry_m).min(1.0) * spread;
        let band_shares = foam_shares(point.age_s).map(|share| share / spread);
        let band_inner_m = pushed_half_breadth_m(hull, &outline, point.back_m);
        let (strip_half_m, strip_shares) = if point.back_m >= length_m - 1.0e-6 {
            let stern = spine_at(&spine, point.back_m - length_m);
            (
                0.25 * point.breaking_area_m2 / entry_m * spread,
                foam_shares(stern.age_s).map(|share| share / spread),
            )
        } else {
            (0.0, [0.0; 2])
        };
        // Patches narrower than a texel widen to it, their edges blur by
        // under a third of their width and a texel, of which three spreads
        // are drawn, and the bow's band widens up to three times where it
        // breaks in patches. Compromise: it loses the rare wider patches.
        // Keep synchronized with the patches' width and blur in
        // wake-field.wgsl.
        let texel = f64::from(texel_m);
        let reach_m = (band_inner_m + 2.0 * (3.0 * band_width_m).max(texel))
            .max(3.0 * strip_half_m.max(0.5 * texel))
            + 2.0 * texel;
        let step_m = (point.relative_m - before.relative_m)
            .length()
            .max((after.relative_m - point.relative_m).length());
        if !near(point.relative_m, reach_m + step_m) {
            previous_pair = None;
            continue;
        }
        // On the inside of a bend tighter than the ribbon, its edge stops at
        // the centre of the bend. Compromise: white water beyond it is lost
        // there, and neighbouring parts of the ribbon overlap.
        let turn = incoming.perp_dot(outgoing);
        let bend_length_m = 0.5 * (after.back_m - before.back_m);
        let radius_m = if turn.abs() > 1.0e-6 {
            bend_length_m / incoming.angle_to(outgoing).abs().max(1.0e-6)
        } else {
            f64::INFINITY
        };
        let pair = [1.0, -1.0].map(|side: f64| {
            // The spine turns to port where the turn is negative.
            let inside = side * -turn > 0.0;
            let offset_m = if inside {
                reach_m.min(radius_m)
            } else {
                reach_m
            };
            WakeVertex {
                clip: clip(point.relative_m + port * (side * offset_m)),
                lateral_m: (side * offset_m) as f32,
                along_m: point.along_m as f32,
                band_m: [band_inner_m as f32, band_width_m as f32],
                band_shares: band_shares.map(|share| share as f32),
                strip_half_m: strip_half_m as f32,
                strip_shares: strip_shares.map(|share| share as f32),
                spread: spread as f32,
                texel_m,
            }
        });
        if let Some([port_before, starboard_before]) = previous_pair {
            let [port_after, starboard_after] = pair;
            vertices.extend([
                port_before,
                starboard_before,
                port_after,
                starboard_before,
                starboard_after,
                port_after,
            ]);
        }
        previous_pair = Some(pair);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dinghy() -> HullParameters {
        game::dinghy_parameters().hull
    }

    // A boat heading where it sails, or along x at rest.
    fn boat(bow_m: PhysicsVector, velocity_m_s: PhysicsVector) -> WakeBoat {
        let forward = velocity_m_s.normalize_or(PhysicsVector::X);
        WakeBoat {
            bow_m,
            centre_m: bow_m - forward * (0.5 * dinghy().length_m),
            heading_rad: forward.to_angle(),
            velocity_m_s,
            orbital_m: PhysicsVector::ZERO,
            hull: dinghy(),
        }
    }

    fn samples(tracks: &WakeTracks) -> Vec<TrackSample> {
        tracks.tracks["boat"].samples.iter().copied().collect()
    }

    #[test]
    fn a_boat_first_seen_has_a_straight_past_at_its_velocity() {
        let geometry = WorldGeometry::default();
        let bow_m = PhysicsVector::new(120.0, -40.0);
        let velocity_m_s = PhysicsVector::new(3.0, 4.0);
        let mut tracks = WakeTracks::default();
        tracks.update(
            geometry,
            500.0,
            &["boat".into()],
            &[boat(bow_m, velocity_m_s)],
            |_| WaterMotion::default(),
        );
        let past = samples(&tracks);
        assert!(
            500.0 - past[0].time_s > 10.0,
            "the past spans the foam's life"
        );
        for sample in past {
            let age_s = 500.0 - sample.time_s;
            assert!((sample.bow_m - (bow_m - velocity_m_s * age_s)).length() < 1.0e-9);
        }
    }

    // Prediction can step the world clock back when a late snapshot resets
    // its tick.
    #[test]
    fn a_small_step_back_in_time_keeps_the_track() {
        let geometry = WorldGeometry::default();
        let velocity_m_s = PhysicsVector::new(2.0, 0.0);
        let mut tracks = WakeTracks::default();
        for time_s in [0.0, 0.3, 0.6, 0.55, 0.9] {
            tracks.update(
                geometry,
                time_s,
                &["boat".into()],
                &[boat(velocity_m_s * time_s, velocity_m_s)],
                |_| WaterMotion::default(),
            );
        }
        let times: Vec<_> = samples(&tracks)
            .iter()
            .map(|sample| sample.time_s)
            .collect();
        assert!(
            times.contains(&0.3) && times.contains(&0.6),
            "samples {times:?}"
        );
    }

    // A boat that sails straight through the water is carried back and
    // forth by the waves; its track through the water's mean frame stays
    // straight.
    #[test]
    fn a_track_sampled_through_orbital_motion_is_straight_in_the_mean_frame() {
        let geometry = WorldGeometry::default();
        let velocity_m_s = PhysicsVector::new(0.0, 3.0);
        let orbit = |time_s: f64| {
            let phase = 2.0 * std::f64::consts::PI * time_s / 6.0;
            WaterMotion {
                orbital_m: PhysicsVector::new(1.2 * phase.sin(), 0.0),
                orbital_m_s: PhysicsVector::new(
                    1.2 * phase.cos() * 2.0 * std::f64::consts::PI / 6.0,
                    0.0,
                ),
                ..WaterMotion::default()
            }
        };
        let mut tracks = WakeTracks::default();
        for step in 0..=200 {
            let time_s = 0.05 * f64::from(step);
            let water = orbit(time_s);
            tracks.update(
                geometry,
                time_s,
                &["boat".into()],
                &[boat(
                    velocity_m_s * time_s + water.orbital_m,
                    velocity_m_s + water.orbital_m_s,
                )],
                |_| water,
            );
        }
        for sample in samples(&tracks) {
            assert!(
                sample.bow_m.x.abs() < 1.0e-9,
                "sample off the line by {} m",
                sample.bow_m.x
            );
        }
    }

    // Away from the view centre, the wake moves with the boat as the waves
    // carry both across its track.
    #[test]
    fn the_wake_rides_with_a_boat_away_from_the_view_centre() {
        let geometry = WorldGeometry::default();
        let velocity_m_s = PhysicsVector::new(0.0, 3.0);
        let start_m = PhysicsVector::new(9.0, -5.0);
        let view_m = [26.7, 15.0];
        let mut tracks = WakeTracks::default();
        for step in 0..=120 {
            let time_s = 0.05 * f64::from(step);
            let phase = 2.0 * std::f64::consts::PI * time_s / 6.0;
            let water = WaterMotion {
                orbital_m: PhysicsVector::new(1.2 * phase.sin(), 0.0),
                orbital_m_s: PhysicsVector::new(
                    1.2 * phase.cos() * 2.0 * std::f64::consts::PI / 6.0,
                    0.0,
                ),
                ..WaterMotion::default()
            };
            let mut carried = boat(
                start_m + velocity_m_s * time_s + water.orbital_m,
                velocity_m_s + water.orbital_m_s,
            );
            carried.heading_rad = velocity_m_s.to_angle();
            carried.orbital_m = water.orbital_m;
            tracks.update(geometry, time_s, &["boat".into()], &[carried], |_| water);
            // Every spine point drawn lies on the boat's present line of
            // travel.
            let frame = tracks.field(geometry, PhysicsVector::ZERO, view_m, 15.0 / 1080.0);
            let mut points: Vec<WakeVertex> = Vec::new();
            for vertex in &frame.vertices {
                if !points.contains(vertex) {
                    points.push(*vertex);
                }
            }
            // The middle of each spine point's ribbon vertices across the
            // track.
            let middle_x = |along_m: f32| {
                let across: Vec<_> = points
                    .iter()
                    .filter(|vertex| vertex.along_m == along_m)
                    .collect();
                across.iter().map(|vertex| vertex.clip[0]).sum::<f32>() / across.len() as f32
            };
            let head_along_m = points
                .iter()
                .map(|vertex| vertex.along_m)
                .fold(f32::MIN, f32::max);
            let head_x = middle_x(head_along_m);
            for vertex in &points {
                let off_m = (middle_x(vertex.along_m) - head_x) * 0.5 / frame.mapping[2];
                assert!(
                    off_m.abs() < 1.0e-3,
                    "the wake lies {off_m} m beside the boat's line at {time_s} s"
                );
            }
        }
    }

    #[test]
    fn boats_first_seen_together_sample_in_different_frames() {
        let geometry = WorldGeometry::default();
        let keys: Vec<String> = (0..4).map(|index| format!("boat {index}")).collect();
        let mut tracks = WakeTracks::default();
        let mut sampled_frames = vec![Vec::new(); keys.len()];
        for frame in 0..60 {
            let time_s = f64::from(frame) / 60.0;
            let boats: Vec<_> = (0..keys.len())
                .map(|index| {
                    let velocity_m_s = PhysicsVector::new(2.0, 0.0);
                    boat(
                        PhysicsVector::new(0.0, 5.0 * index as f64) + velocity_m_s * time_s,
                        velocity_m_s,
                    )
                })
                .collect();
            let counts: Vec<_> = keys
                .iter()
                .map(|key| {
                    tracks
                        .tracks
                        .get(key)
                        .map_or(0, |track| track.samples.len())
                })
                .collect();
            tracks.update(geometry, time_s, &keys, &boats, |_| WaterMotion::default());
            for (index, key) in keys.iter().enumerate() {
                if frame > 0 && tracks.tracks[key].samples.len() > counts[index] {
                    sampled_frames[index].push(frame);
                }
            }
        }
        assert!(
            sampled_frames
                .iter()
                .any(|frames| *frames != sampled_frames[0]),
            "every boat samples in frames {:?}",
            sampled_frames[0]
        );
    }

    #[test]
    fn samples_age_out_after_the_track_span() {
        let geometry = WorldGeometry::default();
        let velocity_m_s = PhysicsVector::new(2.0, 0.0);
        let mut tracks = WakeTracks::default();
        for step in 0..=1200 {
            let time_s = 0.1 * f64::from(step);
            tracks.update(
                geometry,
                time_s,
                &["boat".into()],
                &[boat(velocity_m_s * time_s, velocity_m_s)],
                |_| WaterMotion::default(),
            );
        }
        let oldest_s = 120.0 - samples(&tracks)[0].time_s;
        assert!(
            oldest_s <= track_span_s() && oldest_s > track_span_s() - 1.0,
            "oldest sample {oldest_s} s"
        );
    }

    // A track keeps few samples over the film's long life: a boat's ribbon
    // costs in proportion to them each frame.
    #[test]
    fn a_track_keeps_few_samples_over_the_films_life() {
        let geometry = WorldGeometry::default();
        let velocity_m_s = PhysicsVector::new(2.0, 0.0);
        let mut tracks = WakeTracks::default();
        for frame in 0..=60 * 200 {
            let time_s = f64::from(frame) / 60.0;
            tracks.update(
                geometry,
                time_s,
                &["boat".into()],
                &[boat(velocity_m_s * time_s, velocity_m_s)],
                |_| WaterMotion::default(),
            );
        }
        let kept = samples(&tracks);
        let oldest_s = 200.0 - kept[0].time_s;
        assert!(
            oldest_s > track_span_s() - FILM_SAMPLE_INTERVAL_S - 0.1,
            "the track spans {oldest_s} s"
        );
        assert!(kept.len() <= 150, "{} samples", kept.len());
    }

    // The foam behind a boat that stops keeps spreading as it ages.
    #[test]
    fn a_stopped_boats_wake_keeps_spreading() {
        let geometry = WorldGeometry::default();
        let velocity_m_s = PhysicsVector::new(3.0, 0.0);
        let mut tracks = WakeTracks::default();
        let mut spread_at = |time_s: f64, bow_m: PhysicsVector, velocity_m_s| {
            tracks.update(
                geometry,
                time_s,
                &["boat".into()],
                &[boat(bow_m, velocity_m_s)],
                |_| WaterMotion::default(),
            );
            // The foam the bow left 10 m behind where it stopped.
            let target_m = 60.0 - 10.0;
            let frame = tracks.field(geometry, bow_m, [26.7, 15.0], 15.0 / 1080.0);
            frame
                .vertices
                .iter()
                .min_by(|a, b| {
                    let along = |vertex: &&WakeVertex| (f64::from(vertex.along_m) - target_m).abs();
                    along(a).total_cmp(&along(b))
                })
                .map(|vertex| vertex.spread)
                .unwrap()
        };
        let mut stopped = None;
        for frame in 0..=60 * 30 {
            let time_s = f64::from(frame) / 60.0;
            let moving = time_s < 20.0;
            let bow_m = velocity_m_s * time_s.min(20.0);
            let spread = spread_at(
                time_s,
                bow_m,
                if moving {
                    velocity_m_s
                } else {
                    PhysicsVector::ZERO
                },
            );
            if (time_s - 21.0).abs() < 1.0e-9 {
                stopped = Some(spread);
            }
            if frame == 60 * 30 {
                assert!(
                    spread > stopped.unwrap() * 1.2,
                    "the foam spread {spread} times 9 s after the boat stopped, {} times 1 s after",
                    stopped.unwrap()
                );
            }
        }
    }

    // A clock stepping back further than dense foam lasts starts the tracks
    // afresh rather than stalling them.
    #[test]
    fn a_large_step_back_in_time_starts_afresh() {
        let geometry = WorldGeometry::default();
        let velocity_m_s = PhysicsVector::new(2.0, 0.0);
        let mut tracks = WakeTracks::default();
        for time_s in [0.0, 30.0, 30.3, 30.6, 20.0, 20.3] {
            tracks.update(
                geometry,
                time_s,
                &["boat".into()],
                &[boat(velocity_m_s * time_s, velocity_m_s)],
                |_| WaterMotion::default(),
            );
        }
        let newest_s = samples(&tracks).last().unwrap().time_s;
        assert!(newest_s <= 20.3, "the newest sample is at {newest_s} s");
    }

    #[test]
    fn samples_drift_with_the_water() {
        let geometry = WorldGeometry::default();
        let drift_m_s = PhysicsVector::new(0.3, -0.2);
        let velocity_m_s = PhysicsVector::new(0.0, 2.0);
        let mut tracks = WakeTracks::default();
        for step in 0..=20 {
            let time_s = 0.1 * f64::from(step);
            tracks.update(
                geometry,
                time_s,
                &["boat".into()],
                &[boat(velocity_m_s * time_s, velocity_m_s)],
                |_| WaterMotion {
                    drift_m_s,
                    ..WaterMotion::default()
                },
            );
        }
        // The newest sample of the straight past the boat was first seen
        // with, placed then and carried by the water for the 2 s since.
        let first = samples(&tracks)
            .into_iter()
            .rfind(|sample| sample.time_s <= 0.0)
            .unwrap();
        let placed_m = -(velocity_m_s - drift_m_s) * -first.time_s;
        assert!((first.bow_m - (placed_m + drift_m_s * 2.0)).length() < 1.0e-9);
    }

    #[test]
    fn only_boats_whose_foam_reaches_the_view_turn_the_field_on() {
        let geometry = WorldGeometry::default();
        let shows = |bow_m: PhysicsVector, speed_m_s: f64| {
            let mut tracks = WakeTracks::default();
            tracks.update(
                geometry,
                100.0,
                &["boat".into()],
                &[boat(bow_m, PhysicsVector::new(speed_m_s, 0.0))],
                |_| WaterMotion::default(),
            );
            tracks
                .field(geometry, PhysicsVector::ZERO, [26.7, 15.0], 15.0 / 1080.0)
                .mapping
                != [0.0; 4]
        };
        assert!(shows(PhysicsVector::ZERO, 4.5), "a reaching boat in view");
        assert!(!shows(PhysicsVector::ZERO, 0.5), "a boat ghosting along");
        assert!(
            !shows(PhysicsVector::new(0.0, 12.0), 4.5),
            "a boat sailing past the view"
        );
    }

    // With surface films in the water, foam's area-time integral is about
    // three times the one its degassing plume feeds (Callaghan, Deane and
    // Stokes 2017), and all of it starts dense.
    #[test]
    fn the_film_triples_the_foams_area_time_integral() {
        assert_eq!(foam_shares(0.0), [1.0, 0.0]);
        let step_s = 0.01;
        let (mut dense_s, mut total_s) = (0.0, 0.0);
        for index in 0..100_000 {
            let [dense, film] = foam_shares((f64::from(index) + 0.5) * step_s);
            dense_s += (-(f64::from(index) + 0.5) * step_s / FOAM_EFOLDING_S).exp() * step_s;
            total_s += (dense + film) * step_s;
        }
        assert!(
            (total_s / dense_s - 3.0).abs() < 0.01,
            "{total_s} s against a plume-fed {dense_s} s"
        );
    }

    // In a turn the stern skids across the bow's path; the white water
    // beside the hull lies along the hull as it is now.
    #[test]
    fn white_water_beside_the_hull_lies_along_its_present_centreline() {
        let geometry = WorldGeometry::default();
        let (radius_m, speed_m_s) = (12.0, 3.0);
        let length_m = dinghy().length_m;
        let on_circle = |time_s: f64| {
            let angle = speed_m_s * time_s / radius_m;
            PhysicsVector::new(radius_m * angle.sin(), radius_m * (1.0 - angle.cos()))
        };
        let mut tracks = WakeTracks::default();
        let mut frame = None;
        let mut heading_rad = 0.0;
        for step in 0..=200 {
            let time_s = 0.05 * f64::from(step);
            let bow_m = on_circle(time_s);
            // The hull lies along the chord to a stern on the bow's path,
            // turned a further 10 degrees as it skids.
            let stern_m = on_circle(time_s - length_m / speed_m_s);
            heading_rad = (bow_m - stern_m).to_angle() + 10.0_f64.to_radians();
            let forward = PhysicsVector::from_angle(heading_rad);
            let boat = WakeBoat {
                bow_m,
                centre_m: bow_m - forward * (0.5 * length_m),
                heading_rad,
                velocity_m_s: (on_circle(time_s + 0.01) - bow_m) / 0.01,
                orbital_m: PhysicsVector::ZERO,
                hull: dinghy(),
            };
            tracks.update(geometry, time_s, &["boat".into()], &[boat], |_| {
                WaterMotion::default()
            });
            frame = Some((
                tracks.field(geometry, bow_m, [26.7, 15.0], 15.0 / 1080.0),
                bow_m,
            ));
        }
        let (frame, bow_m) = frame.unwrap();
        let place_m = |vertex: &WakeVertex| {
            PhysicsVector::new(
                f64::from((vertex.clip[0] + 1.0) * 0.5 / frame.mapping[2] + frame.mapping[0]),
                f64::from((1.0 - vertex.clip[1]) * 0.5 / frame.mapping[3] + frame.mapping[1]),
            )
        };
        let head_along_m = frame
            .vertices
            .iter()
            .map(|vertex| vertex.along_m)
            .fold(f32::MIN, f32::max);
        let forward = PhysicsVector::from_angle(heading_rad);
        let mut checked = 0;
        // Each pair of a quad's first two vertices lies across the spine.
        for quad in frame.vertices.chunks(6) {
            let (port, starboard) = (&quad[0], &quad[1]);
            if f64::from(head_along_m - port.along_m) > 0.9 * length_m {
                continue;
            }
            let middle_m = 0.5 * (place_m(port) + place_m(starboard)) + bow_m;
            let off_m = forward.perp_dot(middle_m - bow_m);
            assert!(
                off_m.abs() < 2.0e-3,
                "the white water beside the hull lies {off_m} m off its centreline"
            );
            checked += 1;
        }
        assert!(checked > 3, "{checked} stations beside the hull");
    }

    #[test]
    fn havelock_resistance_matches_an_independent_evaluation() {
        // The design study's evaluation of the same integral for a 250 kg
        // hull, 4.05 m by 1.50 m, on 20000 directions.
        let hull = HullParameters {
            mass_kg: 250.0,
            length_m: 4.05,
            beam_m: 1.5,
            ..dinghy()
        };
        for (speed_m_s, resistance_n) in [(1.0, 0.152), (2.5, 29.09), (4.0, 94.3)] {
            let computed = havelock_wave_resistance_n(hull, speed_m_s);
            assert!(
                (computed / resistance_n - 1.0).abs() < 0.01,
                "{speed_m_s} m/s: {computed} N against {resistance_n} N"
            );
        }
    }
}
