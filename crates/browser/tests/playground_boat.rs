#![cfg(feature = "playground")]
use browser::PlaygroundBoat;
use rapier2d_f64::prelude::Vector;
use simulation::{BoatMotion, Environment, SharedSimulation, WorldGeometry};

#[test]
fn world_rebase_preserves_physical_state() {
    let mut boat = PlaygroundBoat::spawn(WorldGeometry::default(), 7, 3600, Vector::ZERO).unwrap();
    boat.set_player_input([1.0, 0.5, 0.0, 0.0]);
    for _ in 0..12 {
        boat.step();
    }
    let motion = boat.motion();
    boat.rebase(WorldGeometry::new(32_000.0, 48_000.0).unwrap(), 8, 7200);
    // Rebuilt bodies store absolute rotations, so hinge angles return only to f64 round-off.
    let fields = |m: simulation::BoatMotion| {
        [
            m.position_m.x,
            m.position_m.y,
            m.velocity_m_s.x,
            m.velocity_m_s.y,
            m.angle_rad,
            m.angular_velocity_rad_s,
            m.sail_angle_rad,
            m.sail_angular_velocity_rad_s,
            m.rudder_angle_rad,
            m.rudder_angular_velocity_rad_s,
        ]
    };
    for (after, before) in fields(boat.motion()).into_iter().zip(fields(motion)) {
        assert!((after - before).abs() < 1.0e-12, "{after} != {before}");
    }
    assert_eq!(boat.tick(), 7200);
}

#[test]
fn spawning_finds_safe_water_and_does_not_advance_clock() {
    let center = Vector::new(-13_722.0, -29_750.0);
    let boat = PlaygroundBoat::spawn(WorldGeometry::default(), 0x5eed, 2220, center).unwrap();
    assert_eq!(boat.tick(), 2220);
    let depth_m = boat.environment().water_depth_m;
    let draft_m = game::dinghy_parameters().draft_m;
    assert!(depth_m > draft_m, "depth {depth_m} m, draft {draft_m} m");
}

#[test]
fn presentation_uses_nearest_longitude_image() {
    let geometry = WorldGeometry::default();
    let boat = PlaygroundBoat::spawn(geometry, 7, 3600, Vector::ZERO).unwrap();
    let motion = boat.motion();
    let near = boat.scene_near_camera(motion.position_m);
    let lap = boat.scene_near_camera(motion.position_m + Vector::new(geometry.width_m(), 0.0));
    for (near, lap) in near.hull_m.iter().zip(lap.hull_m) {
        assert!((f64::from(lap.x - near.x) - geometry.width_m()).abs() < 0.01);
        assert_eq!(lap.y, near.y);
    }
    assert_eq!(boat.motion(), motion);
}

#[test]
fn fixed_pose_loads_mirror_beam_wind_about_the_hull() {
    let parameters = game::dinghy_parameters();
    let motion = BoatMotion {
        position_m: Vector::ZERO,
        velocity_m_s: Vector::ZERO,
        angle_rad: 0.0,
        angular_velocity_rad_s: 0.0,
        sail_angle_rad: 0.0,
        sail_angular_velocity_rad_s: 0.0,
        rudder_angle_rad: 0.0,
        rudder_angular_velocity_rad_s: 0.0,
    };
    let mut simulation = SharedSimulation::new();
    simulation.add_boat(parameters, motion);
    let mut sample = |wind| {
        let environment = Environment {
            true_wind_velocity_m_s: Vector::new(0.0, wind),
            water_depth_m: f64::INFINITY,
            ..Environment::default()
        };
        simulation.sample_playground_loads(motion, environment, parameters.sail_area_m2)
    };
    let [sail, total] = sample(10.0);
    let [mirrored_sail, mirrored_total] = sample(-10.0);
    assert!(sail[1] > 0.0 && sail[2] < 0.0, "{sail:?}");
    // At rest in a beam wind, the triangular sail's center of pressure is a third of the boom aft of the mast.
    let arm_m = parameters.mast_position_m.x - parameters.boom_length_m / 3.0;
    assert!((sail[2] - arm_m * sail[1]).abs() < 1.0e-10, "{sail:?}");
    assert_eq!(total, sail);
    assert_eq!(mirrored_total, mirrored_sail);
    assert!((mirrored_sail[0] - sail[0]).abs() < 1.0e-10);
    assert!((mirrored_sail[1] + sail[1]).abs() < 1.0e-10);
    assert!((mirrored_sail[2] + sail[2]).abs() < 1.0e-10);
}

#[test]
fn brig_replays_the_same_start_and_preserves_its_rig_across_rebase() {
    use game::controller::{Gate, Settings};
    use simulation::HullShape;
    let geometry = WorldGeometry::default();
    let spawn = || {
        PlaygroundBoat::spawn_rig(geometry, 7, 3600, Vector::ZERO, 90., HullShape::Brig).unwrap()
    };
    let mut boat = spawn();
    let mut reference = spawn();
    for boat in [&mut boat, &mut reference] {
        boat.set_settings(Settings {
            gate: Gate::Quadrant,
            ..Settings::default()
        })
        .unwrap();
        boat.set_player_input([0.25, 1., 0., 0.]);
        for _ in 0..120 {
            boat.step();
        }
    }
    assert_eq!(boat.motion(), reference.motion());
    let rig = boat.brig().unwrap().angles();
    assert_eq!(rig, reference.brig().unwrap().angles());
    assert_ne!(rig, spawn().brig().unwrap().angles());
    boat.rebase(WorldGeometry::new(32_000., 48_000.).unwrap(), 7, 3720);
    assert_eq!(boat.brig().unwrap().angles(), rig);
    boat.step();
    assert!(boat.motion().velocity_m_s.is_finite());
}
