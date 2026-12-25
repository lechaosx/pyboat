//! Finds starts for salvage runs and prints them for `STARTS` in `salvage.rs`:
//! `cargo run --release -p game --example salvage_starts -- 36` stops after 36.
//!
//! It draws stretches of sea by day, with some shoals and a wind to sail in, and
//! keeps those where cargo is soon adrift and a player who only sails ahead
//! comes to no harm at first.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use game::salvage::{MATCH_SEED, Orders, Run, Start};
use game::{
    celestial_lighting, procedural_water_depth_m, procedural_world_environment,
    world_celestial_conditions,
};
use physics::prelude::Vector;
use simulation::{MotionIntent, TICKS_PER_SECOND, WorldGeometry};

fn main() {
    let wanted: usize = std::env::args()
        .nth(1)
        .and_then(|wanted| wanted.parse().ok())
        .expect("how many starts to find");
    let (draws, found) = (AtomicU64::new(0), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
            scope.spawn(|| {
                while found.load(Relaxed) < wanted {
                    let start = drawn(draws.fetch_add(1, Relaxed));
                    if busy(start) && found.fetch_add(1, Relaxed) < wanted {
                        println!(
                            "    start({}, {:?}, {:?}, {}),",
                            start.tick, start.middle_m[0], start.middle_m[1], start.luck
                        );
                    }
                }
            });
        }
    });
}

/// Whether a few pieces are adrift together when the player comes, who then
/// takes no harm at first by only sailing ahead, and the trader has room.
fn busy(start: Start) -> bool {
    const ENOUGH: usize = 3;
    if !inviting(WorldGeometry::default(), start) {
        return false;
    }
    let mut run = Run::new(start);
    while !run.run_ahead() {}
    run.find().is_some_and(|(_, together)| together >= ENOUGH) && harmless(&mut run)
}

/// One of an endless number of places and times, by golden-ratio steps.
fn drawn(draw: u64) -> Start {
    const YEAR_HOURS: f64 = 365.0 * 24.0;
    let world = WorldGeometry::default();
    let share = |step: f64| (draw as f64 * step).fract();
    Start {
        tick: (YEAR_HOURS * share(0.819_172_513_396_164_4)) as u64 * 3600 * TICKS_PER_SECOND,
        middle_m: [
            ((share(0.671_043_606_703_789_3) - 0.5) * world.width_m()).round(),
            // Short of the sea ice.
            ((share(0.549_700_477_901_970_3) - 0.5) * 0.5 * world.height_m()).round(),
        ],
        luck: draw,
    }
}

fn harmless(run: &mut Run) -> bool {
    run.join(0);
    let seconds = run.tick() as f64 / TICKS_PER_SECOND as f64;
    let deep = |place_m: Vector| {
        procedural_water_depth_m(run.world(), MATCH_SEED, seconds, place_m.as_vec2()) > 1.0
    };
    let player_afloat = run
        .player()
        .is_some_and(|player| deep(run.motion(player).position_m));
    let trader_afloat = run.trader().is_some_and(|trader| {
        let trader_m = run.motion(trader).position_m;
        (0..16).all(|step| {
            let bearing = Vector::from_angle(std::f64::consts::TAU / 16.0 * f64::from(step));
            deep(trader_m + 6.0 * bearing)
        })
    });
    if !player_afloat || !trader_afloat {
        return false;
    }
    for _ in 0..15 * TICKS_PER_SECOND {
        run.step(Orders {
            intent: MotionIntent {
                forward: 1.0,
                turn: 0.0,
            },
            ..Orders::default()
        });
    }
    run.player().is_some_and(|player| {
        let boat = &run.boats()[player];
        boat.damage == 0.0 && boat.water_kg == 0.0 && run.motion(player).velocity_m_s.length() > 0.5
    })
}

fn inviting(world: WorldGeometry, start: Start) -> bool {
    const RADIUS_M: f64 = 100.0;
    let middle_m = Vector::from(start.middle_m);
    let sample = |place_m: Vector, seconds: u64| {
        let tick = start.tick + seconds * TICKS_PER_SECOND;
        procedural_world_environment(world, MATCH_SEED, tick, place_m.as_vec2())
    };
    let here = sample(middle_m, 0);
    let sun_height = celestial_lighting(world_celestial_conditions(
        world,
        (start.tick / TICKS_PER_SECOND) as f64,
        middle_m.as_vec2(),
    ))
    .sun_direction[2];
    if !(1.0..15.0).contains(&here.environment.water_depth_m)
        || sun_height < 0.2
        // While the player sails there, gusts included.
        || (0..=8).any(|minute| {
            let then = sample(middle_m, 60 * minute);
            !(4.0..13.0).contains(&then.environment.true_wind_velocity_m_s.length())
                || then.weather.rain_intensity > 0.3
        })
    {
        return false;
    }
    let shoals = (0..24)
        .filter(|&index| {
            let ring = f64::from(1 + index % 3) / 3.0;
            let bearing = Vector::from_angle(std::f64::consts::TAU / 24.0 * f64::from(index));
            sample(middle_m + RADIUS_M * ring * bearing, 0)
                .environment
                .water_depth_m
                < 0.8
        })
        .count();
    (1..=8).contains(&shoals)
}
