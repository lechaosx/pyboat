use browser::player_motion_intent;
use game::{
    controller::*, procedural_boat_environment as ocean, procedural_world_environment as world,
};
use physics::prelude::Vector;
use simulation::{BoatMotion, HullShape, MotionIntent, SharedSimulation, WorldGeometry};
const SEED: u64 = 0x5eed;
fn geo() -> WorldGeometry {
    WorldGeometry::new(64000., 64000.).unwrap()
}
fn loc(i: i32) -> (Vector, u64) {
    (
        Vector::new(
            ((i * 197 + 19) % 509 - 254) as f64 * 100.,
            ((i * 281 + 71) % 487 - 243) as f64 * 100.,
        ),
        ((i * 17971) % 864000) as u64 * 60,
    )
}
fn wrap(a: f64) -> f64 {
    (a + 180.).rem_euclid(360.) - 180.
}
fn run(i: i32, d: bool, k: &str, side: f64, mode: usize) {
    let (pos, t) = loc(i);
    let timed = k.ends_with("clock");
    let label = k;
    let zero = k.ends_with("Z");
    let k = k.trim_end_matches("Z");
    let leg = if d { 360 } else { 1800 };

    let k = k.trim_end_matches("clock");
    let g = geo();
    let sign: f64 = if i % 2 == 0 { 1. } else { -1. };
    let hull = if d {
        HullShape::Dinghy
    } else {
        HullShape::Brig
    };
    let p = if d {
        game::dinghy_parameters()
    } else {
        game::brig::parameters()
    };
    let wind = world(g, SEED, t, pos.as_vec2())
        .environment
        .true_wind_velocity_m_s;
    let angle = wind.y.atan2(wind.x) + (sign * 90.).to_radians();
    let start = ocean(g, SEED, t, pos, angle, p.hull);
    let m = BoatMotion {
        position_m: pos,
        velocity_m_s: start.true_water_velocity_m_s,
        angle_rad: angle,
        angular_velocity_rad_s: 0.,
        sail_angle_rad: 0.,
        sail_angular_velocity_rad_s: 0.,
        rudder_angle_rad: 0.,
        rudder_angular_velocity_rad_s: 0.,
    };
    let mut s = SharedSimulation::new_with_world_geometry(g);
    s.add_boat(p, m);
    let base = Settings {
        neutral: Neutral::Smooth,
        guarded_path: true,
        side: if d { Side::NearBacking } else { Side::Original },
        backing_limit: d,
        gate: Gate::Always,
        assist: Assist::Forward,
        ..Settings::default()
    };
    let mut c = Controller::new(hull, base, m, start).unwrap();
    let pre = if d { 600 } else { 7200 };
    let warm = Vector::from_angle(angle + (sign * 30.).to_radians());
    let mut depth = 1e9f64;
    for j in 0..pre {
        let m = s.motion(0);
        let e = ocean(g, SEED, t + j, m.position_m, m.angle_rad, p.hull);
        depth = depth.min(e.water_depth_m);
        c.step(
            &mut s,
            e,
            player_motion_intent(Some(m.angle_rad), 0., 0., warm.x as f32, warm.y as f32),
        );
    }
    c.set_settings(match mode {
        0 => base,
        7 => Settings {
            assist: Assist::Astern,
            ..base
        },
        2.. => panic!("expected 0, 1 or 7"),
        1 => Settings {
            assist: Assist::Projected,
            ..base
        },
    })
    .unwrap();
    let m0 = s.motion(0);
    let env = |m: BoatMotion, j| ocean(g, SEED, t + pre + j, m.position_m, m.angle_rad, p.hull);
    let e0 = env(m0, 0);
    let w0 = e0.true_wind_velocity_m_s;
    let wdir = |w: Vector| (-w).to_angle().to_degrees();
    let a0 = m0.angle_rad.to_degrees();
    let _from = wrap(wdir(w0) - a0) * sign;
    let l = p.hull.length_m;
    let axis = Vector::from_angle(m0.angle_rad);
    let mut neg = 0;
    let mut start = None;
    let mut a = [0.; 4];
    let mut b = [0.; 4];
    let mut ast = [0; 4];
    let mut lat = [0f64; 4];
    let mut peak = 0f64;
    let mut cross = 0;
    let mut stick = Vector::ZERO;
    let mut origin = pos;
    let mut beam = axis;
    let mut release = leg;
    let mut blade = 0.;
    let mut active = 0;
    let mut stop = 0;
    let mut held = 0;
    let mut trigger_speed = 0.;
    let mut trigger_yaw = 0.;
    let h = sign * side;
    let mut ahead0 = 0.;
    for j in 0..=14400 {
        if start.is_none() && j >= if d { 1200 } else { 7200 } {
            break;
        }
        let m = s.motion(0);
        let e = if std::env::var_os("FREEZE").is_some() {
            simulation::Environment {
                wave_acceleration_m_s2: Vector::ZERO,
                wave_yaw_moment_m2_s2: 0.,
                ..e0
            }
        } else {
            env(m, j)
        };
        assert!(m.position_m.x.abs() < 31999.);
        depth = depth.min(e.water_depth_m);
        let ahead =
            (m.velocity_m_s - e.true_water_velocity_m_s).dot(Vector::from_angle(m.angle_rad));
        if j == 0 {
            ahead0 = ahead;
        }
        if if timed {
            j == leg
        } else {
            j % 15 == 0 && start.is_none() && neg >= 60 && ahead < 0.
        } {
            start = Some(j);
            origin = m.position_m;
            beam = Vector::from_angle(m.angle_rad).perp();
            trigger_speed = ahead;
            trigger_yaw = -h * m.angular_velocity_rad_s.to_degrees();
        }
        neg = if ahead < 0. { neg + 1 } else { 0 };
        let mut u = player_motion_intent(Some(m.angle_rad), -1., 0., 0., 0.);
        let mut idx = 0;
        if let Some(t0) = start {
            let z = j - t0;
            peak = peak.max((m.position_m - origin).dot(beam).abs() / l);
            if z >= leg {
                if z == leg {
                    blade = -h * m.rudder_angle_rad.to_degrees();
                }
                if cross == 0 && h * m.rudder_angle_rad > 0. {
                    cross = z - leg + 1;
                }
                if z < 2 * leg && -h * m.rudder_angle_rad.to_degrees() > 29.95 {
                    stop += 1;
                }
            }
            if z > 0 && z % leg == 0 {
                lat[(z / leg - 1) as usize] = peak;
            }
            if z == 4 * leg {
                break;
            }
            idx = (z / leg) as usize;
            if k == "cue" && z % 30 == 0 && -h * m.angular_velocity_rad_s.to_degrees() >= 0.25 {
                release = release.min(z + 30);
            }
            release = release.min(match k {
                "k0" => 0,
                "k4" => 240,
                "k6" => 360,
                "k8" => 480,
                "k12" => 720,
                _ => leg,
            });
            let turn = if z < release {
                h
            } else if z < leg {
                0.
            } else {
                -h
            };
            if k.starts_with('p') && !(k.contains("key") && z >= leg) {
                let cadence = if d {
                    30
                } else if k.ends_with("slow") {
                    300
                } else {
                    120
                };
                let strength: f64 = if k.contains("diag") && z >= leg {
                    1.
                } else {
                    match k.as_bytes()[1] {
                        b'q' => 0.25,
                        b'h' => 0.5,
                        _ => 1.,
                    }
                };
                if z % cadence == 0 {
                    let jitter = if k.ends_with("clean") {
                        0.
                    } else {
                        (((z / cadence * 73 + i as u64 * 47) % 101) as f64 / 50. - 1.) * 6.
                    };
                    stick = Vector::from_angle(
                        m.angle_rad + (turn * strength).atan2(-1.) + jitter.to_radians(),
                    );
                }
                u = player_motion_intent(Some(m.angle_rad), 0., 0., stick.x as f32, stick.y as f32);
            } else {
                u = player_motion_intent(Some(m.angle_rad), -1., turn as f32, 0., 0.);
            }
            if k == "body" {
                u = MotionIntent {
                    turn: 0.5 * turn,
                    forward: -1.,
                };
            }
            if k == "quarter" {
                u = MotionIntent {
                    turn,
                    forward: -0.25,
                };
            }
            if zero && z >= leg {
                u.turn = 0.;
            }
            if -u.forward < u.turn.abs() {
                active += 1;
            }
            if -u.forward <= 0. {
                held += 1;
            }
            b[idx] -= ahead / (60. * l);
            if ahead < 0. {
                ast[idx] += 1;
            }
        }
        c.step(&mut s, e, u);
        if start.is_some() {
            a[idx] += wrap((s.motion(0).angle_rad - m.angle_rad).to_degrees())
                * if idx == 0 { -h } else { h };
        }
    }
    let trigger = start.unwrap_or(0) as f64 / 60.;
    print!(
        "{i} {side} {label} {mode} {depth} {ahead0} {trigger} {trigger_speed} {trigger_yaw} {release} {blade} {cross} {stop} {active} {held}"
    );
    for n in 0..4 {
        print!(" {} {} {} {}", a[n], b[n], ast[n], lat[n]);
    }
    println!();
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let i = args[1].parse().unwrap();
    let side = args[2].parse().unwrap();
    let k = &args[3];
    let mode = args[4].parse().unwrap();
    run(i, args[5] == "Dinghy", k, side, mode);
}
