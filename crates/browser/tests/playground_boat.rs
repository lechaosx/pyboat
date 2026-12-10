#![cfg(feature = "playground")]
use browser::PlaygroundBoat;
use rapier2d_f64::prelude::Vector;
use simulation::WorldGeometry;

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
