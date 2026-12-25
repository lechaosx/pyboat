use game::fog::{FogPattern, fog_layer, fog_pattern};
use game::procedural_weather;
use physics::glamx::Vec2;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

const WIND_M_S: Vec2 = Vec2::new(5.0, -3.0);

fn places() -> impl Iterator<Item = Vec2> {
    (0..2_000).map(|n| Vec2::new((n % 50) as f32 * 137.0, (n / 50) as f32 * 151.0))
}

fn patches(seconds: f64, moved_m: Vec2) -> Vec<f32> {
    places()
        .map(|at_m| {
            let world = WorldGeometry::default();
            fog_pattern(world, 7, seconds, at_m + moved_m, WIND_M_S).patches
        })
        .collect()
}

fn correlation(left: &[f32], right: &[f32]) -> f32 {
    let product = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    product(left, right) / (product(left, left) * product(right, right)).sqrt()
}

#[test]
fn patches_ride_the_wind() {
    let before = patches(1_000.0, Vec2::ZERO);
    let carried = correlation(&before, &patches(1_080.0, 80.0 * WIND_M_S));
    let fixed = correlation(&before, &patches(1_080.0, Vec2::ZERO));
    assert!(
        carried > 0.7 && carried > fixed + 0.3,
        "carried {carried}, fixed {fixed}"
    );
}

/// The cloud scheme spreads the water evenly up to one spread on either side,
/// thinning linearly, whose standard deviation is 1/√6.
#[test]
fn patches_spread_as_the_cloud_scheme_does() {
    let patches: Vec<f32> = (0..20)
        .flat_map(|n| patches(97.0 * f64::from(n), Vec2::ZERO))
        .collect();
    let deviation =
        (patches.iter().map(|patch| patch * patch).sum::<f32>() / patches.len() as f32).sqrt();
    assert!((deviation - 0.408).abs() < 0.04, "{deviation}");
}

#[test]
fn patches_join_in_time_and_across_the_seam() {
    let world = WorldGeometry::default();
    let edge_m = 0.5 * world.width_m() as f32;
    for n in 0..4_000 {
        let seconds = 0.1 * f64::from(n);
        let at = |x_m: f32, seconds| {
            fog_pattern(world, 7, seconds, Vec2::new(x_m, 900.0), WIND_M_S).patches
        };
        let step = (at(0.0, seconds + 0.01) - at(0.0, seconds - 0.01)).abs();
        let seam = (at(edge_m - 0.05, seconds) - at(0.05 - edge_m, seconds)).abs();
        assert!(
            step < 0.02 && seam < 0.03,
            "at {seconds} s: step {step}, seam {seam}"
        );
    }
}

#[test]
fn fog_lies_where_calm_surface_air_holds_more_water_than_it_can() {
    let world = WorldGeometry::default();
    let mut fogged = 0;
    for n in 0..60_000_u32 {
        let at = Vec2::new(
            (n % 251) as f32 * 250.0 - 31_000.0,
            (n % 197) as f32 * 220.0 - 21_000.0,
        );
        let mut weather = procedural_weather(world, 3, u64::from(n) * 977 * TICKS_PER_SECOND, at);
        let mut fog_in_wind = |wind_m_s| {
            weather.wind_velocity_m_s = weather.surface_gust_velocity_m_s + wind_m_s;
            fog_layer(&weather).fog(FogPattern::default())
        };
        let (calm, gale) = (fog_in_wind(Vec2::ZERO), fog_in_wind(Vec2::new(20.0, 0.0)));
        assert_eq!(
            calm.optical_depth > 0.0,
            weather.relative_humidity > 1.0,
            "{weather:?}"
        );
        if calm.optical_depth > 0.0 {
            assert!(calm.top_m > 0.0 && calm.top_m < 600.0, "{calm:?}");
            assert!(gale.optical_depth < calm.optical_depth, "{weather:?}");
            fogged += 1;
        }
    }
    assert!(fogged > 100, "{fogged}");
}
