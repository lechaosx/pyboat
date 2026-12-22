use browser::player_motion_intent;
use game::{
    controller::*, procedural_boat_environment as ocean, procedural_world_environment as world,
};
use physics::prelude::Vector;
use simulation::{BoatMotion, HullShape, SharedSimulation, WorldGeometry};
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
fn run(i: i32, d: bool, k: &str, level: f64, mode: usize) {
    let (pos, t) = loc(i);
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
    let from = wrap(wdir(w0) - a0) * sign;
    let l = p.hull.length_m;
    let axis = Vector::from_angle(m0.angle_rad);
    let points = simulation::hull_outline_m(p.hull);
    let v0 = (m0.velocity_m_s - e0.true_water_velocity_m_s).dot(axis);
    let horizon = if matches!(k, "sweep" | "target") {
        if d { 1800 } else { 21600 }
    } else if d {
        1200
    } else {
        7200
    };
    let wait = if d { 180 } else { 900 };
    let leg = if d { 360 } else { 1800 };
    let long = std::env::var_os("LONG").is_some();
    let analog = std::env::var_os("ANALOG").is_some();
    let mut yaw = 0f64;
    let mut extent = 0f64;
    let mut ground = 0f64;
    let mut flow = 0f64;
    let mut maxyaw = 0f64;
    let mut back = 0.;
    let mut rev = 0;
    let mut active = 0;
    let mut neg = 0;
    let mut pos0 = Vector::ZERO;
    let mut event = None;
    let mut end = horizon;
    let mut a = [0.; 2];
    let mut b = [0.; 2];
    let mut time = [0.; 2];
    let mut hold = [0f64; 2];
    let mut arrest = 0.;
    let mut drift = 0f64;
    let mut last = 0;
    let mut streak = 0;
    let mut stick = Vector::ZERO;
    let mut w = 0f64;
    let mut gdist = 0f64;
    let mut hit = 0;
    let mut carry = 0.;
    let mut clear = 0.;
    let mut width = 0f64;
    let mut lateral = 0f64;
    let mut off = 0;
    let mut peaks = 0f64;
    for j in 0..=horizon + 2 * leg + wait + horizon {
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
        let v = m.velocity_m_s - e.true_water_velocity_m_s;
        let ahead = v.dot(Vector::from_angle(m.angle_rad));
        let groundv = m.velocity_m_s.dot(axis);
        let delta = (m.position_m - m0.position_m) / l;
        let x = delta.dot(axis);
        lateral = lateral.max(delta.dot(axis.perp()).abs());
        let local = Vector::from_angle(m0.angle_rad - m.angle_rad);
        if hit == 0 {
            for pt in &points {
                width = width.max((delta.dot(axis.perp()) + pt.dot(local.perp()) / l).abs());
            }
        }
        let fore = x + points
            .iter()
            .map(|pt| pt.dot(local) / l)
            .fold(-1., f64::max)
            - 0.5;
        extent = extent.max(fore);
        ground = ground.max(x);
        maxyaw = maxyaw.max(yaw.abs());
        if j % 15 == 0
            && j < horizon
            && event.is_none()
            && match k {
                "depart" | "resume" | "ease" => groundv <= 0.2,
                "s" | "mirror" => ahead < 0. && neg >= 60,
                _ => false,
            }
        {
            event = Some(j);
            pos0 = m.position_m;
            arrest = extent;
            end = j + if matches!(k, "s" | "mirror") {
                if long { 4 * leg } else { 2 * leg }
            } else {
                wait + horizon
            };
        }
        let mut f = -1.;
        let mut steering_leg = None;
        let mut r = 0.;
        let mut world_angle = None;
        match k {
            "back" => f = -level,
            "body" | "quarter" | "half" => {
                f = -level;
                r = sign;
            }
            "diagonal" => world_angle = Some(135.),
            "fixed" => world_angle = Some(180.),
            "coast" => f = 0.,
            "sweep" | "target" => {
                let goal = from + 60.;
                if j % 15 == 0 {
                    let angle = if k == "sweep" {
                        yaw + (goal - yaw).clamp(-level, level)
                    } else {
                        goal
                    };
                    stick = Vector::from_angle((a0 + sign * angle).to_radians());
                }
                if (yaw - goal).abs() <= 10. && ahead > 0. {
                    streak += 1;
                } else {
                    streak = 0;
                }
                last = last.max(streak);
                if wrap(wdir(e.true_wind_velocity_m_s) - a0 - sign * goal).abs() < 35. {
                    off += 1;
                }
            }
            _ => {}
        }
        if let Some(start) = event {
            let z = j - start;
            if matches!(k, "s" | "mirror") {
                let idx = (z / leg).min(1) as usize;
                f = -level;
                r = sign * if idx == 0 { 1. } else { -1. } * if k == "mirror" { -1. } else { 1. };
                if long && idx == 1 && r * m.rudder_angle_rad < 0. && clear == 0. {
                    clear = (z - leg) as f64 / 60.;
                }
                if j < end {
                    if long {
                        if z == leg {
                            hold[0] = m.rudder_angle_rad.to_degrees() * r;
                        }
                        if z == 2 * leg {
                            hold[1] = m.rudder_angle_rad.to_degrees() * r;
                            arrest = a[1];
                        }
                        if idx == 1 && r * m.angular_velocity_rad_s < 0. {
                            peaks += 1. / 60.;
                        }
                    }
                    steering_leg = Some(idx);
                    b[idx] -= ahead / (60. * l);
                    if ahead < 0. {
                        time[idx] += 1. / leg as f64;
                    }
                }
            } else {
                if z <= wait {
                    drift = drift.max((m.position_m - pos0).length() / l);
                    peaks = peaks.max(m.velocity_m_s.length());
                    if z < wait {
                        hold[0] += v.length() / wait as f64;
                        hold[1] += m.velocity_m_s.length() / wait as f64;
                    }
                    clear = extent;
                }
                if z < wait {
                    f = 0.;
                } else {
                    if k == "depart" {
                        f = 1.;
                        r = -sign;
                        if yaw < -90. {
                            r = 0.;
                        }
                        if ahead > 0. {
                            streak += 1;
                        } else {
                            streak = 0;
                        }
                    } else {
                        f = if k == "ease" { -level } else { -1. };
                        if ahead < 0. {
                            streak += 1;
                        } else {
                            streak = 0;
                        }
                    }
                    last = last.max(streak);
                }
            }
        }
        neg = if ahead < 0. { neg + 1 } else { 0 };
        if neg > wait && x <= -1. && hit == 0 {
            hit = j;
        }
        if j == end {
            gdist = x;
            break;
        }
        let u = if let Some(angle) = world_angle {
            let dir = Vector::from_angle((a0 + sign * angle).to_radians());
            player_motion_intent(Some(m.angle_rad), 0., 0., dir.x as f32, dir.y as f32)
        } else if matches!(k, "target" | "sweep") {
            player_motion_intent(Some(m.angle_rad), 0., 0., stick.x as f32, stick.y as f32)
        } else {
            if analog {
                if j % 15 == 0 {
                    stick = Vector::from_angle(m.angle_rad + r.atan2(f)) * f.abs().max(r.abs());
                }
                player_motion_intent(Some(m.angle_rad), 0., 0., stick.x as f32, stick.y as f32)
            } else {
                player_motion_intent(Some(m.angle_rad), f as f32, r as f32, 0., 0.)
            }
        };
        if u.forward < 0. {
            rev += 1;
            if -u.forward < u.turn.abs() {
                active += 1;
            }
        }
        flow += v.dot(axis) / (60. * l);
        w = w.max(flow);
        carry += e.true_water_velocity_m_s.dot(axis) / (60. * l);
        back += (-ahead).max(0.) / (60. * l);
        c.step(&mut s, e, u);
        let heading_change = wrap((s.motion(0).angle_rad - m.angle_rad).to_degrees());
        yaw += sign * heading_change;
        if let Some(idx) = steering_leg {
            a[idx] -= r * heading_change;
        }
    }
    let event = event.map_or(-1., |j| j as f64 / 60.);
    let dur = end as f64 / 60.;
    let grounded = m0.velocity_m_s.dot(axis);
    println!(
        "{i} {hull:?} {k} {level} {mode} {a0} {from} {v0} {grounded} {depth} {l} {dur} {event} {extent} {ground} {w} {gdist} {flow} {carry} {maxyaw} {yaw} {back} {lateral} {rev} {active} {hit} {arrest} {clear} {drift} {peaks} {last} {off} {} {} {} {} {} {} {} {} {width}",
        hold[0], hold[1], a[0], a[1], b[0], b[1], time[0], time[1]
    );
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let d = args[1] == "Dinghy";
    let i = args[2].parse().unwrap();
    let mode = args[3].parse().unwrap();
    for k in ["body", "diagonal", "quarter", "half", "target", "depart"] {
        run(
            i,
            d,
            k,
            match k {
                "quarter" => 0.25,
                "half" => 0.5,
                _ => 1.,
            },
            mode,
        );
    }
}
