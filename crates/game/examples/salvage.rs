//! Looks at salvage runs without a screen.
//!
//! `starts` lists the conditions where matches of some seeds start, and `trace`
//! follows a player who only sails ahead.

use game::salvage::{Orders, Run, START};
use game::{
    celestial_lighting, match_start_m, procedural_world_environment, world_celestial_conditions,
};
use physics::prelude::Rotation;
use simulation::{MotionIntent, TICKS_PER_SECOND, WorldGeometry};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("starts") => starts(),
        Some("trace") => trace(),
        _ => eprintln!("salvage starts|trace"),
    }
}

fn trace() {
    let mut run = Run::new(START, 1);
    let from = run.motion(0);
    println!("bound {:.0}°", from.angle_rad.to_degrees());
    for second in 0..40 {
        let motion = run.motion(0);
        let unturn = Rotation::new(-from.angle_rad);
        let sailed_m = unturn.transform_vector(motion.position_m - from.position_m);
        let nearest_m = run
            .cargo()
            .iter()
            .map(|cargo| (run.cargo_position_m(cargo, 0.0) - motion.position_m).length())
            .fold(f64::INFINITY, f64::min);
        println!(
            "{second} s: {:.1} m ahead, {:.1} m aside, {:.2} m/s, turned {:.0}°, nearest cargo {nearest_m:.1} m, {:.0} kg",
            sailed_m.x,
            sailed_m.y,
            motion.velocity_m_s.length(),
            (motion.angle_rad - from.angle_rad).to_degrees(),
            run.boats()[0].cargo_kg(),
        );
        for _ in 0..TICKS_PER_SECOND {
            run.step(Orders {
                intent: MotionIntent {
                    forward: 1.0,
                    turn: 0.0,
                },
            });
        }
    }
}

fn starts() {
    let world = WorldGeometry::default();
    for seed in 1..=4_u64 {
        for hour in (0..240).step_by(2) {
            let tick = (seed * 30 * 24 + hour) * 3600 * TICKS_PER_SECOND;
            let place_m = match_start_m(world, seed, tick);
            let sample = procedural_world_environment(world, seed, tick, place_m.as_vec2());
            let sun_deg = celestial_lighting(world_celestial_conditions(
                world,
                (tick / TICKS_PER_SECOND) as f64,
                place_m.as_vec2(),
            ))
            .sun_direction[2]
                .asin()
                .to_degrees();
            println!(
                "seed {seed} tick {tick} at {:.0},{:.0}: wind {:.1} m/s, gust {:.1}, waves {:.1} m, {:.0} m deep, sun {sun_deg:.0}°, rain {:.2}, cloud {:.2}",
                place_m.x,
                place_m.y,
                sample.weather.wind_velocity_m_s.length(),
                sample.weather.surface_gust_velocity_m_s.length(),
                sample.ocean.significant_wave_height_m,
                sample.environment.water_depth_m,
                sample.weather.rain_intensity,
                sample.weather.cloudiness,
            );
        }
    }
}
