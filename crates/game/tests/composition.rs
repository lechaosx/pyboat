#![cfg(feature = "sailor-trial")]

use game::controller::{Assist, Cap, Controller, Drive, Gate, Helm, Settings, Side, Switching};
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
