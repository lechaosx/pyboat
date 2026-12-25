//! Fog as the pictures show it.

use game::{
    fog::{FogLayer, fog_layer, fog_pattern},
    procedural_weather,
};
use rapier2d_f64::glamx::Vec2;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

/// The weather's fog changes by about a spread over 500 m, and patches add up
/// to about one and a half.
const LOOKOUT_SPACING_M: f32 = 150.0;
const LEAST_EXCESS: f32 = -2.0;
/// Searching a wider view costs more than drawing fog that isn't there.
const WIDEST_SEARCH_M: f32 = 900.0;

/// Whether fog may lie in a view around `camera_m`.
pub(crate) fn fog_in_view(
    world_geometry: WorldGeometry,
    match_seed: u64,
    camera_m: [f32; 2],
    view_m: [f32; 2],
    time_seconds: f64,
) -> bool {
    if view_m[0].max(view_m[1]) > WIDEST_SEARCH_M {
        return true;
    }
    let tick = (time_seconds * TICKS_PER_SECOND as f64) as u64;
    let steps = view_m.map(|size_m| (size_m / LOOKOUT_SPACING_M).ceil() as i32);
    (0..=steps[1]).any(|y| {
        (0..=steps[0]).any(|x| {
            let place = |axis: usize, step: i32| {
                f64::from(camera_m[axis])
                    + f64::from(view_m[axis]) * (f64::from(step) / f64::from(steps[axis]) - 0.5)
            };
            let at_m = world_geometry.wrap_position_m([place(0, x), place(1, y)]);
            let at_m = Vec2::new(at_m[0] as f32, at_m[1] as f32);
            fog_layer(&procedural_weather(world_geometry, match_seed, tick, at_m)).excess
                > LEAST_EXCESS
        })
    })
}

/// `fog_cover` in shader/fog-layer.wgsl.
fn fog_cover(optical_depth: f32) -> [f32; 2] {
    let depth = optical_depth.max(1e-6);
    let cover = 1.0 - (-depth / (1.0 + depth / 0.7)).exp();
    let path = (1.0 - 0.85) * 1.66 * depth;
    [cover, 1.0 - (-path / (2.0 + path) / cover).exp()]
}

/// The share of the light on it that the fog sends back at the middle of a
/// view, to which the eye adapts. Compromise: it stands for the whole view,
/// though banks are smaller than views of several kilometres.
pub fn fog_reflectance(
    world_geometry: WorldGeometry,
    match_seed: u64,
    camera_m: [f32; 2],
    seconds: f64,
) -> f32 {
    let tick = (seconds * TICKS_PER_SECOND as f64) as u64;
    let camera_m = Vec2::from(camera_m);
    let weather = procedural_weather(world_geometry, match_seed, tick, camera_m);
    let wind_m_s = weather.wind_velocity_m_s - weather.surface_gust_velocity_m_s;
    let pattern = fog_pattern(world_geometry, match_seed, seconds, camera_m, wind_m_s);
    let [cover, whiteness] = fog_cover(fog_layer(&weather).fog(pattern).optical_depth);
    cover * whiteness
}

/// The share of the contrast between a boat and the sea that fog of this depth
/// leaves: that of the steps in lightness, the cube root of the light, that the
/// two make with the fog drawn over them.
fn fog_visibility(optical_depth: f32) -> f32 {
    const SEA: f32 = 0.03;
    const BOAT: f32 = 0.2;
    let [cover, whiteness] = fog_cover(optical_depth);
    let fog = cover * (whiteness + (1.0 - whiteness) * SEA);
    let lightness = |albedo: f32| ((1.0 - cover) * albedo + fog).cbrt();
    (lightness(BOAT) - lightness(SEA)) / (BOAT.cbrt() - SEA.cbrt())
}

/// `fog_visibility` at `nodes` by `nodes` places from the view's top left to
/// its bottom right, edges included. Compromise: a wind taken at the centre
/// carries the whole pattern, and the height of land is left out.
pub(crate) fn fog_visibilities(
    world_geometry: WorldGeometry,
    match_seed: u64,
    camera_m: [f64; 2],
    view_m: [f32; 2],
    seconds: f64,
    nodes: usize,
) -> Vec<f32> {
    let tick = (seconds * TICKS_PER_SECOND as f64) as u64;
    let place = |right: f64, down: f64| {
        let at_m = world_geometry.wrap_position_m([
            camera_m[0] + f64::from(view_m[0]) * (right - 0.5),
            camera_m[1] - f64::from(view_m[1]) * (down - 0.5),
        ]);
        Vec2::new(at_m[0] as f32, at_m[1] as f32)
    };
    let weather =
        |right, down| procedural_weather(world_geometry, match_seed, tick, place(right, down));
    let centre = weather(0.5, 0.5);
    let wind_m_s = centre.wind_velocity_m_s - centre.surface_gust_velocity_m_s;
    // A simple picture's view is too small for the weather to bend in it.
    let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]
        .map(|[right, down]| fog_layer(&weather(right, down)));
    (0..nodes * nodes)
        .map(|node| {
            let [right, down] =
                [node % nodes, node / nodes].map(|step| step as f32 / (nodes - 1) as f32);
            let mix = |part: fn(&FogLayer) -> f32| {
                let row = |first: usize| {
                    part(&corners[first]) * (1.0 - right) + part(&corners[first + 1]) * right
                };
                row(0) * (1.0 - down) + row(2) * down
            };
            let layer = FogLayer {
                excess: mix(|layer| layer.excess),
                top_m: mix(|layer| layer.top_m),
                optical_depth: mix(|layer| layer.optical_depth),
            };
            let pattern = fog_pattern(
                world_geometry,
                match_seed,
                seconds,
                place(right.into(), down.into()),
                wind_m_s,
            );
            fog_visibility(layer.fog(pattern).optical_depth)
        })
        .collect()
}
