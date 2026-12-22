#![cfg(feature = "sailor-trial")]

use game::controller::{
    Assist, Cap, Controller, Drive, Gate, Helm, Neutral, Reverse, Settings, Side, Switching,
};
use physics::prelude::Vector;
use simulation::{BoatMotion, Environment, HullShape, MotionIntent};

fn pose(boom_deg: f64) -> BoatMotion {
    BoatMotion {
        position_m: Vector::ZERO,
        angle_rad: 0.0,
        velocity_m_s: Vector::ZERO,
        angular_velocity_rad_s: 0.0,
        sail_angle_rad: boom_deg.to_radians(),
        sail_angular_velocity_rad_s: 0.0,
        rudder_angle_rad: 0.0,
        rudder_angular_velocity_rad_s: 0.0,
    }
}

fn wind(bearing_deg: f64, speed: f64) -> Environment {
    Environment {
        true_wind_velocity_m_s: -speed * Vector::from_angle(bearing_deg.to_radians()),
        water_depth_m: f64::INFINITY,
        ..Environment::default()
    }
}

#[test]
fn loaded_helm_can_change_without_retrimming_the_sail() {
    let motion = BoatMotion {
        velocity_m_s: Vector::new(2., 1.),
        ..pose(15.)
    };
    let env = wind(90., 6.);
    let command = |drive, helm| {
        let settings = Settings {
            drive,
            helm,
            ..Settings::default()
        };
        let mut controller = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
        controller.orders(
            motion,
            env,
            MotionIntent {
                forward: 0.5,
                turn: 0.5,
            },
        )
    };
    let direct = command(Drive::Simple, Helm::Direct);
    for helm in [Helm::LoadAware, Helm::FlowRelative] {
        let loaded = command(Drive::Simple, helm);
        assert_ne!(loaded.rudder, direct.rudder);
        assert_eq!(loaded.sails, direct.sails);
        for drive in [Drive::ForceTrim, Drive::Feather, Drive::AngleCanvas] {
            let alternative = command(drive, helm);
            assert_eq!(alternative.rudder, loaded.rudder);
            assert_ne!(alternative.sails[0], loaded.sails[0]);
        }
    }
}

#[test]
fn retained_backing_remembers_until_neutral_with_each_cap() {
    let env = wind(5., 20.);
    let backing = MotionIntent {
        forward: -1.,
        turn: 0.,
    };
    for cap in [Cap::None, Cap::Strict, Cap::Tapered] {
        let settings = Settings {
            cap,
            side: Side::RetainBacking,
            ..Settings::default()
        };
        let mut left = Controller::new(HullShape::Dinghy, settings, pose(0.), env).unwrap();
        let mut right = Controller::new(HullShape::Dinghy, settings, pose(0.), env).unwrap();
        left.orders(pose(-30.), env, backing);
        right.orders(pose(30.), env, backing);
        let command = |c: &mut Controller| c.orders(pose(30.), env, backing).sails[0];
        left.set_settings(Settings {
            helm: Helm::FlowRelative,
            ..settings
        })
        .unwrap();
        let a = command(&mut left);
        let b = command(&mut right);
        assert!(a.angle_rad.unwrap() < 0. && b.angle_rad.unwrap() > 0.);
        if cap == Cap::Strict {
            assert_eq!((a.canvas, b.canvas), (1., 0.));
        }
        left.orders(pose(30.), env, MotionIntent::default());
        assert_eq!(command(&mut left), b);
    }
}

#[test]
fn brig_transfer_preserves_sail_drive_and_respects_the_diagonal() {
    let env = wind(90., 6.);
    let motion = pose(0.);
    let assisted = Settings {
        gate: Gate::Quadrant,
        assist: Assist::Transfer,
        ..Settings::default()
    };
    assert!(assisted.validate(HullShape::Dinghy).is_err());
    let mut controller = Controller::new(HullShape::Brig, assisted, motion, env).unwrap();
    let mut base = Controller::new(HullShape::Brig, Settings::default(), motion, env).unwrap();
    let diagonal = MotionIntent {
        forward: 0.5,
        turn: 0.5,
    };
    assert_eq!(
        controller.orders(motion, env, diagonal).sails,
        base.orders(motion, env, diagonal).sails
    );
    let intent = MotionIntent {
        forward: 0.5,
        turn: 1.,
    };
    let assisted = controller.orders(motion, env, intent);
    let ordinary = base.orders(motion, env, intent);
    let load = |targets| {
        controller
            .brig()
            .unwrap()
            .target_load(motion, env.true_wind_velocity_m_s, targets)
    };
    let a = load(assisted.sails);
    let b = load(ordinary.sails);
    assert!((a.force_n.x - b.force_n.x).abs() < 1e-8);
    assert!(a.yaw_moment_n_m > b.yaw_moment_n_m);
}

#[test]
fn cost_against_the_current_position_can_prefer_a_shorter_move() {
    let motion = pose(-60.);
    let env = wind(175., 6.);
    let command = |switching| {
        let settings = Settings {
            side: Side::Directional,
            switching,
            ..Settings::default()
        };
        let mut controller = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
        controller
            .orders(
                motion,
                env,
                MotionIntent {
                    forward: 1.,
                    turn: 0.,
                },
            )
            .sails[0]
            .angle_rad
            .unwrap()
    };
    assert!(command(Switching::None) > 0.);
    assert!(command(Switching::Travel) < 0.);
}

#[test]
fn bounded_assist_accounts_for_the_final_side_choice() {
    let motion = pose(-30.);
    let env = wind(90., 6.);
    let drive_force = |gate| {
        let settings = Settings {
            gate,
            assist: Assist::Bounded,
            side: Side::Directional,
            switching: Switching::Physical,
            ..Settings::PRODUCTION
        };
        let mut controller = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
        let sail = controller
            .orders(
                motion,
                env,
                MotionIntent {
                    forward: 0.5,
                    turn: 1.,
                },
            )
            .sails[0];
        let p = controller.parameters();
        simulation::flat_plate_force(
            env.true_wind_velocity_m_s,
            sail.angle_rad.unwrap(),
            p.air_density_kg_m3,
            p.sail_area_m2 * sail.canvas,
            p.sail_base_drag_coefficient,
        )
        .x
    };
    let p = game::dinghy_parameters();
    let full_drive =
        0.5 * p.air_density_kg_m3 * p.sail_area_m2 * env.true_wind_velocity_m_s.length_squared();
    assert!(
        (drive_force(Gate::Quadrant) - drive_force(Gate::Off)).abs()
            <= 0.05 * 0.5 * full_drive + 1e-8
    );
}

#[test]
fn force_trim_reports_the_geometric_target_before_load_compensation() {
    let motion = pose(0.);
    let env = wind(90., 4.);
    let settings = Settings {
        drive: Drive::ForceTrim,
        ..Settings::default()
    };
    let mut controller = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
    let orders = controller.orders(motion, env, MotionIntent::default());
    assert!(orders.sails[0].angle_rad.unwrap().abs() < 1e-12);
    assert!(orders.motor.unwrap() < 0.);
}

#[test]
fn brig_wheel_travel_limits_actual_rudder_speed() {
    use game::brig::{HELM_WHEEL_RADIUS_M, wheel_angle_rad};
    let mut sim = simulation::SharedSimulation::new();
    let p = game::brig::parameters();
    let turns = wheel_angle_rad(-p.max_rudder_angle_rad) / std::f64::consts::TAU;
    assert!((turns - 3.5).abs() < 1e-6, "{turns} turns to hard over");
    assert!((p.max_rudder_actuator_torque_n_m() - 15_435.).abs() < 1e-6);
    sim.add_boat(p, pose(0.));
    let target = p.max_rudder_angle_rad / 4.;
    for _ in 0..4 * simulation::TICKS_PER_SECOND {
        sim.advance_playground_rig(wind(0., 0.), None, 1., target, 0., None);
        let speed =
            wheel_angle_rad(sim.motion(0).rudder_angular_velocity_rad_s) * HELM_WHEEL_RADIUS_M;
        assert!(speed.abs() <= 1.2, "{speed} m/s at the rim");
    }
    assert!((sim.motion(0).rudder_angle_rad - target).abs() < 1e-5);
}

#[test]
fn brig_tackle_limits_yardarm_and_clew_travel() {
    use game::brig::{FORE_AND_AFT_SAILS, YARDS};
    let mut sim = simulation::SharedSimulation::new();
    let motion = pose(0.);
    let mut c =
        Controller::new(HullShape::Brig, Settings::default(), motion, wind(0., 0.)).unwrap();
    sim.add_boat(c.parameters(), motion);
    let initial = c.brig().unwrap().angles();
    let orders = c.step(
        &mut sim,
        wind(90., 0.1),
        MotionIntent {
            forward: 1.,
            turn: 0.,
        },
    );
    let angles = c.brig().unwrap().angles();
    let radii = [
        YARDS[0].span_m / 2.,
        YARDS[1].span_m / 2.,
        FORE_AND_AFT_SAILS[0].chord_m[0],
        FORE_AND_AFT_SAILS[1].chord_m[0],
    ];
    for (i, parts) in [2., 2., 2., 4.].into_iter().enumerate() {
        let travel = (angles[i] - initial[i]) * radii[i] * parts;
        assert!(travel * (orders.sails[i].angle_rad.unwrap() - initial[i]) > 0.);
        assert!(
            travel.abs() <= 1.2 * simulation::DT_SECONDS + 1e-12,
            "line {i} travelled {travel} m"
        );
    }
}

#[test]
fn bracing_against_air_resistance_slows_a_symmetric_yard() {
    let travel = |speed| {
        let motion = pose(0.);
        let mut sim = simulation::SharedSimulation::new();
        let mut c =
            Controller::new(HullShape::Brig, Settings::default(), motion, wind(0., 0.)).unwrap();
        sim.add_boat(c.parameters(), motion);
        let before = c.brig().unwrap().angles()[0];
        c.step(
            &mut sim,
            wind(90., speed),
            MotionIntent {
                forward: 1.,
                turn: 0.,
            },
        );
        (c.brig().unwrap().angles()[0] - before).abs()
    };
    assert!(travel(11.) < travel(1.));
}

#[test]
fn quartic_assist_braces_the_main_progressively_when_the_fore_loses_drive() {
    let motion = pose(0.);
    let env = wind(22., 11.);
    let settings = Settings {
        gate: Gate::Always,
        assist: Assist::Quartic,
        ..Settings::default()
    };
    let mut c = Controller::new(HullShape::Brig, settings, motion, env).unwrap();
    let start = c.brig().unwrap().angles()[1];
    let mut order = |turn| c.orders(motion, env, MotionIntent { forward: 1., turn });
    let side = -start.signum();
    let partial = order(0.1 * side).sails[1].angle_rad.unwrap();
    let full = order(side).sails[1].angle_rad.unwrap();
    assert!(side * (partial - start) > 0. && side * (full - partial) > 0.);
    assert_eq!(full.abs(), game::brig::YARDS[1].brace_limit_rad);
}

#[test]
fn smooth_neutral_eases_cloth_on_both_sides_of_zero() {
    let motion = pose(0.);
    for bearing in [5., 22., 45., 90., 130., 170.] {
        let env = wind(bearing, 11.);
        for shape in [HullShape::Dinghy, HullShape::Brig] {
            let settings = Settings {
                neutral: Neutral::Smooth,
                ..Settings::default()
            };
            let mut c = Controller::new(shape, settings, motion, env).unwrap();
            let mut order = |forward| c.orders(motion, env, MotionIntent { forward, turn: 0. });
            let neutral = order(0.).sails;
            for forward in [-0.001, 0.001] {
                for (sail, rest) in order(forward).sails.into_iter().zip(neutral) {
                    assert!((sail.canvas - rest.canvas).abs() < 0.03);
                }
            }
        }
    }
}

#[test]
fn path_reverse_gathers_before_crossing_forward_drive() {
    let settings = Settings {
        neutral: Neutral::Smooth,
        guarded_path: true,
        side: Side::NearBacking,
        backing_limit: true,
        ..Settings::default()
    };
    let backing = MotionIntent {
        forward: -1.,
        turn: 0.,
    };
    let order = |angle, bearing| {
        let motion = pose(angle);
        let env = wind(bearing, 17.);
        let mut c = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
        c.orders(motion, env, backing).sails[0]
    };
    let same_side = order(37., 53.);
    assert_eq!(same_side.canvas, 0.);
    assert!(same_side.angle_rad.is_some_and(|target| target > 0.));
    let crossing = order(65., 90.);
    assert_eq!(crossing.canvas, 0.);
    assert_eq!(crossing.angle_rad, None);
}

#[test]
fn peak_backing_gathers_at_neutral_and_sets_fractional_cloth_astern() {
    let motion = pose(-60.);
    let env = wind(22., 11.);
    let settings = Settings {
        neutral: Neutral::Smooth,
        reverse: Reverse::Peak,
        guarded_path: true,
        side: Side::NearBacking,
        backing_limit: true,
        gather_neutral: true,
        direct_sheets: true,
        ..Settings::default()
    };
    let mut c = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
    let mut order = |forward| {
        c.orders(motion, env, MotionIntent { forward, turn: 0. })
            .sails[0]
    };
    assert_eq!(order(0.).canvas, 0.);
    let light = order(-0.01);
    assert_eq!(light.angle_rad, order(-1.).angle_rad);
    assert!((light.canvas - 0.01).abs() < 1e-10);
}

#[test]
fn direct_sheets_keep_the_backing_destination_at_small_reverse() {
    let motion = pose(0.);
    let env = wind(22., 11.);
    let settings = Settings {
        neutral: Neutral::Smooth,
        guarded_path: true,
        direct_sheets: true,
        ..Settings::default()
    };
    let mut c = Controller::new(HullShape::Brig, settings, motion, wind(0., 0.)).unwrap();
    let mut order = |forward| {
        c.orders(motion, env, MotionIntent { forward, turn: 0. })
            .sails
    };
    let light = order(-0.01);
    let full_effort = order(-0.05);
    for i in [2, 3] {
        assert!(light[i].angle_rad.is_some());
        assert_eq!(light[i].angle_rad, full_effort[i].angle_rad);
    }
}

#[test]
fn smooth_neutral_eases_sheet_motion_towards_free_swing() {
    for shape in [HullShape::Dinghy, HullShape::Brig] {
        let angle = |forward| {
            let mut sim = simulation::SharedSimulation::new();
            let motion = pose(0.);
            let settings = Settings {
                neutral: Neutral::Smooth,
                ..Settings::default()
            };
            let mut c = Controller::new(shape, settings, motion, wind(0., 0.)).unwrap();
            sim.add_boat(c.parameters(), motion);
            c.step(&mut sim, wind(22., 11.), MotionIntent { forward, turn: 0. });
            c.brig()
                .map_or(sim.motion(0).sail_angle_rad, |rig| rig.angles()[2])
        };
        let free = angle(0.);
        let small = (angle(0.001) - free).abs();
        let tiny = (angle(0.0001) - free).abs();
        assert!(
            tiny > 0. && tiny < small * 0.2,
            "{shape:?}: {small} vs {tiny}"
        );
    }
}

#[test]
fn smooth_turn_uses_the_stick_for_both_blend_and_sheet_effort() {
    let motion = pose(0.);
    let env = wind(130., 6.);
    let command = |forward, turn| {
        let settings = Settings {
            neutral: Neutral::Smooth,
            gate: Gate::Quadrant,
            ..Settings::default()
        };
        let mut controller = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
        controller.orders(motion, env, MotionIntent { forward, turn })
    };
    let turn = command(0., 1.);
    assert!(turn.motor.is_some());
    assert_eq!(turn.sheet_effort, 1.);
    let light = command(0.001, 0.03);
    assert_ne!(light.sails, command(0.001, 0.).sails);
    assert!(light.sheet_effort > command(0.001, 0.).sheet_effort);
}

#[test]
fn quartic_assist_obeys_a_mixed_input_gate() {
    let motion = pose(0.);
    let env = wind(22., 11.);
    let order = |gate, turn| {
        let settings = Settings {
            gate,
            assist: Assist::Quartic,
            ..Settings::default()
        };
        let mut c = Controller::new(HullShape::Brig, settings, motion, env).unwrap();
        c.orders(motion, env, MotionIntent { forward: 0.5, turn })
            .sails
    };
    assert_eq!(order(Gate::Quadrant, 1.), order(Gate::Always, 0.5));
    assert_ne!(order(Gate::Quadrant, 1.), order(Gate::Always, 1.));
}

#[test]
fn fractional_yard_turn_starts_at_the_drive_order_when_the_gate_opens() {
    let motion = pose(0.);
    let env = wind(90., 11.);
    let settings = Settings {
        gate: Gate::Quadrant,
        assist: Assist::TurnTrim,
        ..Settings::default()
    };
    let mut c = Controller::new(HullShape::Brig, settings, motion, env).unwrap();
    let mut order = |turn| {
        c.orders(motion, env, MotionIntent { forward: 0.5, turn })
            .sails
    };
    for (a, b) in order(0.5).iter().zip(order(0.5 + 1e-10)) {
        assert!((a.canvas - b.canvas).abs() < 1e-8);
        assert!((a.angle_rad.unwrap() - b.angle_rad.unwrap()).abs() < 1e-8);
    }
}

#[test]
fn reverse_turn_preserves_the_path_guard_and_boom_torque_limit() {
    let motion = pose(65.);
    let env = wind(90., 17.);
    let command = |guarded_path, backing_limit, assist| {
        let settings = Settings {
            guarded_path,
            backing_limit,
            gate: Gate::Always,
            assist,
            ..Settings::default()
        };
        let mut c = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
        c.orders(
            motion,
            env,
            MotionIntent {
                forward: -1.,
                turn: 1.,
            },
        )
        .sails[0]
    };
    for assist in [Assist::Blend, Assist::Bounded] {
        let guarded = command(true, false, assist);
        assert_eq!((guarded.canvas, guarded.angle_rad), (0., None));
    }
    let settings = Settings {
        gate: Gate::Always,
        neutral: Neutral::Smooth,
        guarded_path: true,
        ..Settings::default()
    };
    let mut c = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
    let near = c.orders(
        motion,
        env,
        MotionIntent {
            forward: -0.05 + 1e-10,
            turn: 1.,
        },
    );
    assert!(near.sheet_effort < 1e-7);
    let barely_turning = c.orders(
        motion,
        env,
        MotionIntent {
            forward: -0.02,
            turn: 1e-10,
        },
    );
    assert!(barely_turning.sheet_effort < 1e-7);
    let limited = command(false, true, Assist::Blend);
    assert!(limited.canvas > 0. && limited.canvas < command(false, false, Assist::Blend).canvas);
}

#[test]
fn a_zero_drive_turn_requires_a_way_to_set_canvas_after_gathering() {
    for (drive, assist) in [
        (Drive::Shared, Assist::Blend),
        (Drive::AngleCanvas, Assist::Transfer),
    ] {
        let settings = Settings {
            gate: Gate::Zero,
            gather_neutral: true,
            drive,
            assist,
            ..Settings::default()
        };
        assert!(settings.validate(HullShape::Brig).is_err());
        assert!(
            Settings {
                gate: Gate::Always,
                ..settings
            }
            .validate(HullShape::Brig)
            .is_ok()
        );
    }
}

#[test]
fn smooth_turn_keeps_the_same_boom_command_through_neutral() {
    let motion = pose(0.);
    let env = wind(130., 6.);
    for (drive, peak) in [
        (Drive::AngleCanvas, false),
        (Drive::AngleCanvas, true),
        (Drive::Simple, true),
    ] {
        let settings = Settings {
            neutral: Neutral::Smooth,
            gate: Gate::Quadrant,
            reverse: if peak { Reverse::Peak } else { Reverse::Trim },
            drive,
            gather_neutral: peak,
            direct_sheets: peak,
            guarded_path: true,
            backing_limit: true,
            ..Settings::default()
        };
        let mut c = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
        let mut motor = |forward| {
            c.orders(motion, env, MotionIntent { forward, turn: 0.5 })
                .motor
                .unwrap()
        };
        for forward in [-1e-10, 1e-10] {
            assert!((motor(forward) - motor(0.)).abs() < 1e-7);
        }
        let mut order = |turn| {
            c.orders(
                motion,
                env,
                MotionIntent {
                    forward: -0.01,
                    turn,
                },
            )
            .motor
            .unwrap()
        };
        assert!((order(0.01) - order(0.01 + 1e-10)).abs() < 1e-7);
    }
}

#[test]
fn force_trim_compensates_the_exposed_sail_at_the_mast() {
    let motion = pose(0.);
    let env = wind(130., 4.);
    let settings = Settings {
        drive: Drive::ForceTrim,
        gather_neutral: true,
        gate: Gate::Always,
        ..Settings::default()
    };
    let mut c = Controller::new(HullShape::Dinghy, settings, motion, env).unwrap();
    let mut sim = simulation::SharedSimulation::new();
    let p = c.parameters();
    sim.add_boat(p, motion);
    for _ in 0..simulation::TICKS_PER_SECOND {
        c.step(&mut sim, env, MotionIntent::default());
    }
    let turning = BoatMotion {
        angular_velocity_rad_s: 0.8,
        ..motion
    };
    let mast_wind =
        env.true_wind_velocity_m_s - p.mast_position_m.perp() * turning.angular_velocity_rad_s;
    for turn in [0., 1.] {
        let o = c.orders(turning, env, MotionIntent { forward: 0.5, turn });
        assert_eq!(
            o.motor,
            o.sails[0].dinghy_actuator_angle(p, mast_wind, c.canvas())
        );
    }
}
