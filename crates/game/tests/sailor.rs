use game::{dinghy_parameters, sailor_targets};
use physics::prelude::{Rotation, Vector};
use simulation::{BoatMotion, DT_SECONDS, Environment, MotionIntent, SharedSimulation};

fn motion() -> BoatMotion {
    BoatMotion {
        position_m: Vector::ZERO,
        velocity_m_s: Vector::new(2.0, 0.0),
        angle_rad: 0.0,
        angular_velocity_rad_s: 0.1,
        sail_angle_rad: 0.3,
        sail_angular_velocity_rad_s: -0.2,
        rudder_angle_rad: 0.1,
        rudder_angular_velocity_rad_s: 0.2,
    }
}

#[test]
fn power_regimes_hold_fractional_sail_angles_and_direct_helm_targets() {
    let p = dinghy_parameters();
    for side in [-1.0, 1.0] {
        let state = BoatMotion {
            velocity_m_s: Vector::ZERO,
            sail_angle_rad: side * 0.3,
            ..motion()
        };
        let environment = Environment {
            true_wind_velocity_m_s: Vector::new(0.0, -6.0 * side),
            ..Environment::default()
        };
        for (power, expected_degrees) in [
            (0.0, 0.0),
            (1e-6, 45e-6),
            (0.5, 22.5),
            (1.0, 45.0),
            (-1e-6, -45e-6),
            (-0.5, -22.5),
            (-1.0, -45.0),
        ] {
            let targets = sailor_targets(
                p,
                state,
                environment,
                MotionIntent {
                    forward: power,
                    turn: 0.5,
                },
            );
            assert!(
                (targets.sheet_target_angle_rad.to_degrees() - side * expected_degrees).abs()
                    < 1e-10
            );
            assert_eq!(
                targets.sail_target_angle_rad,
                Some(targets.sheet_target_angle_rad)
            );
            assert_eq!(
                targets.rudder_target_angle_rad,
                Some(-0.5 * p.max_rudder_angle_rad)
            );
        }
    }
}

#[test]
fn fractional_power_interpolates_from_held_centerline_across_wind_headings() {
    let p = dinghy_parameters();
    for degrees in (-180..=180).step_by(15) {
        for sail_angle_rad in [-0.3, 0.0, 0.3] {
            let state = BoatMotion {
                velocity_m_s: Vector::ZERO,
                sail_angle_rad,
                ..motion()
            };
            let environment = Environment {
                true_wind_velocity_m_s: Rotation::new(f64::from(degrees).to_radians())
                    .transform_vector(Vector::new(-6.0, 0.0)),
                ..Environment::default()
            };
            for endpoint in [-1.0, 1.0] {
                let full = sailor_targets(
                    p,
                    state,
                    environment,
                    MotionIntent {
                        forward: endpoint,
                        turn: 0.0,
                    },
                );
                for fraction in [0.0, 1e-6, 0.25, 0.5, 0.75, 1.0] {
                    let target = sailor_targets(
                        p,
                        state,
                        environment,
                        MotionIntent {
                            forward: fraction * endpoint,
                            turn: 0.5,
                        },
                    );
                    let expected = fraction * full.sheet_target_angle_rad;
                    assert!(
                        (target.sheet_target_angle_rad - expected).abs() < 1e-12,
                        "wind={degrees}, sail={sail_angle_rad}, forward={}",
                        fraction * endpoint
                    );
                    assert_eq!(
                        target.sail_target_angle_rad,
                        Some(target.sheet_target_angle_rad)
                    );
                }
            }
        }
    }
}

#[test]
fn direct_helm_targets_ignore_flow_direction_and_history() {
    let mut p = dinghy_parameters();
    p.rudder_position_m.y = 0.4;
    for (velocity, current, angular_velocity) in [
        (2.0, 0.0, 0.0),
        (0.0, 0.0, 0.0),
        (-2.0, 0.0, 0.0),
        (0.0, 0.05, 0.0),
        (0.0, -0.05, 0.0),
        (0.0, -2.0, 0.0),
        (0.0, 2.0, 0.0),
        (0.0, 0.0, 1.0),
        (0.0, 0.0, -1.0),
        (0.0, 0.0, 0.0),
    ] {
        let state = BoatMotion {
            velocity_m_s: Vector::new(velocity, 0.0),
            angular_velocity_rad_s: angular_velocity,
            ..motion()
        };
        let environment = Environment {
            true_water_velocity_m_s: Vector::new(current, 0.0),
            ..Environment::default()
        };
        for turn in [-2.0_f64, -1.0, -0.5, 0.0, 0.25, 1.0, 2.0] {
            for forward in [-1.0, 0.0, 1.0] {
                let intent = MotionIntent { forward, turn };
                if intent == MotionIntent::default() {
                    continue;
                }
                let target = sailor_targets(p, state, environment, intent);
                assert_eq!(
                    target.rudder_target_angle_rad,
                    Some(-turn.clamp(-1.0, 1.0) * p.max_rudder_angle_rad),
                    "velocity={velocity}, current={current}, angular_velocity={angular_velocity}, turn={turn}, forward={forward}"
                );
            }
        }
    }
}

#[test]
fn backing_uses_raw_wind_side_even_when_drive_retains_boom_side() {
    let p = dinghy_parameters();
    let state = BoatMotion {
        velocity_m_s: Vector::ZERO,
        sail_angle_rad: -0.3,
        ..motion()
    };
    let beta = 175_f64.to_radians();
    let environment = Environment {
        true_wind_velocity_m_s: Rotation::new(beta).transform_vector(Vector::new(-6.0, 0.0)),
        ..Environment::default()
    };
    let drive = sailor_targets(
        p,
        state,
        environment,
        MotionIntent {
            forward: 1.0,
            turn: 0.0,
        },
    );
    assert_eq!(drive.sheet_target_angle_rad, -p.max_sail_angle_rad);
    let back = sailor_targets(
        p,
        state,
        environment,
        MotionIntent {
            forward: -1.0,
            turn: 0.0,
        },
    );
    assert!((back.sheet_target_angle_rad.to_degrees() + 2.5).abs() < 1e-10);
}

#[test]
fn targets_reflect_and_rotate_with_the_boat_and_flows() {
    let p = dinghy_parameters();
    let state = motion();
    let environment = Environment {
        true_wind_velocity_m_s: Vector::new(-3.0, 5.0),
        true_water_velocity_m_s: Vector::new(0.3, -0.2),
        ..Environment::default()
    };
    let intent = MotionIntent {
        forward: -0.5,
        turn: 0.25,
    };
    let target = sailor_targets(p, state, environment, intent);
    let reflected = BoatMotion {
        position_m: Vector::new(state.position_m.x, -state.position_m.y),
        velocity_m_s: Vector::new(state.velocity_m_s.x, -state.velocity_m_s.y),
        angle_rad: -state.angle_rad,
        angular_velocity_rad_s: -state.angular_velocity_rad_s,
        sail_angle_rad: -state.sail_angle_rad,
        sail_angular_velocity_rad_s: -state.sail_angular_velocity_rad_s,
        rudder_angle_rad: -state.rudder_angle_rad,
        rudder_angular_velocity_rad_s: -state.rudder_angular_velocity_rad_s,
    };
    let reflected_environment = Environment {
        true_wind_velocity_m_s: Vector::new(
            environment.true_wind_velocity_m_s.x,
            -environment.true_wind_velocity_m_s.y,
        ),
        true_water_velocity_m_s: Vector::new(
            environment.true_water_velocity_m_s.x,
            -environment.true_water_velocity_m_s.y,
        ),
        ..environment
    };
    let mirrored = sailor_targets(
        p,
        reflected,
        reflected_environment,
        MotionIntent {
            turn: -intent.turn,
            ..intent
        },
    );
    assert!((target.sheet_target_angle_rad + mirrored.sheet_target_angle_rad).abs() < 1e-12);
    assert_eq!(
        target.rudder_target_angle_rad,
        mirrored.rudder_target_angle_rad.map(|angle| -angle)
    );
    let rotation = Rotation::new(0.734);
    let rotated = BoatMotion {
        position_m: rotation.transform_vector(state.position_m),
        velocity_m_s: rotation.transform_vector(state.velocity_m_s),
        angle_rad: state.angle_rad + 0.734,
        ..state
    };
    let rotated_environment = Environment {
        true_wind_velocity_m_s: rotation.transform_vector(environment.true_wind_velocity_m_s),
        true_water_velocity_m_s: rotation.transform_vector(environment.true_water_velocity_m_s),
        ..environment
    };
    let turned = sailor_targets(p, rotated, rotated_environment, intent);
    assert!((target.sheet_target_angle_rad - turned.sheet_target_angle_rad).abs() < 1e-12);
    assert_eq!(
        target.rudder_target_angle_rad,
        turned.rudder_target_angle_rad
    );
}

/// A dinghy, at first at rest with its sail in the middle, in a steady wind that comes from
/// where x points.
struct Trip {
    simulation: SharedSimulation,
    environment: Environment,
}

impl Trip {
    fn new(wind_m_s: f64, degrees_off_the_wind: f64) -> Self {
        let mut simulation = SharedSimulation::new();
        simulation.add_boat(
            dinghy_parameters(),
            BoatMotion {
                position_m: Vector::ZERO,
                velocity_m_s: Vector::ZERO,
                angle_rad: degrees_off_the_wind.to_radians(),
                angular_velocity_rad_s: 0.0,
                sail_angle_rad: 0.0,
                sail_angular_velocity_rad_s: 0.0,
                rudder_angle_rad: 0.0,
                rudder_angular_velocity_rad_s: 0.0,
            },
        );
        Self {
            simulation,
            environment: Environment {
                true_wind_velocity_m_s: Vector::new(-wind_m_s, 0.0),
                ..Environment::default()
            },
        }
    }

    /// The motion after each tick.
    fn sail(
        &mut self,
        seconds: f64,
        order: impl Fn(usize, BoatMotion) -> MotionIntent,
    ) -> Vec<BoatMotion> {
        (0..(seconds / DT_SECONDS) as usize)
            .map(|tick| {
                let motion = self.simulation.motion(0);
                let targets = sailor_targets(
                    dinghy_parameters(),
                    motion,
                    self.environment,
                    order(tick, motion),
                );
                self.simulation
                    .advance_controlled_with_environments(&[self.environment], &[Some(targets)]);
                self.simulation.motion(0)
            })
            .collect()
    }

    fn reach_full_speed(&mut self) {
        let course = self.simulation.motion(0).angle_rad;
        self.sail(30.0, |_, motion| MotionIntent {
            forward: 1.0,
            turn: (4.0 * Rotation::new(course - motion.angle_rad).angle()).clamp(-1.0, 1.0),
        });
    }
}

fn fastest_m_s(motions: &[BoatMotion]) -> f64 {
    motions
        .iter()
        .map(|motion| motion.velocity_m_s.length())
        .fold(0.0, f64::max)
}

#[test]
fn without_an_order_a_boat_stops_soon_up_to_150_degrees_off_the_wind_and_later_on_a_run() {
    for wind_m_s in [6.0, 14.0] {
        for (degrees, seconds) in [
            (50.0, 30.0),
            (90.0, 30.0),
            (135.0, 30.0),
            (150.0, 30.0),
            (162.0, 90.0),
            (180.0, 90.0),
        ] {
            let mut trip = Trip::new(wind_m_s, degrees);
            trip.reach_full_speed();
            trip.sail(seconds, |_, _| MotionIntent::default());

            let motions = trip.sail(20.0, |_, _| MotionIntent::default());

            let at = format!("{wind_m_s} m/s from {degrees} degrees off the bow");
            // The wind and a loose sail push a lying hull along at up to a fifteenth of the
            // wind's speed; a sailing boat makes a sixth and more.
            let fastest_m_s = fastest_m_s(&motions);
            assert!(fastest_m_s < 0.1 * wind_m_s, "{fastest_m_s} m/s in {at}");
            let sail_swing_rad: f64 = motions
                .windows(2)
                .map(|pair| (pair[1].sail_angle_rad - pair[0].sail_angle_rad).abs())
                .sum();
            assert!(sail_swing_rad < 0.5, "{sail_swing_rad} rad in {at}");
        }
    }
}

#[test]
fn a_new_boat_waits_for_its_first_order() {
    let mut trip = Trip::new(10.0, 180.0);
    let fastest_m_s = fastest_m_s(&trip.sail(20.0, |_, _| MotionIntent::default()));
    assert!(fastest_m_s < 1.0, "{fastest_m_s} m/s");
}

#[test]
fn letting_go_between_taps_of_the_tiller_turns_the_boat_little_further() {
    for degrees in [90.0, 135.0, 180.0] {
        for side in [-1.0, 1.0] {
            // Turning by next to nothing holds the sail and the rudder in the middle.
            let [held_rad, let_go_rad] = [1e-9, 0.0].map(|between_taps| {
                let mut trip = Trip::new(8.0, degrees);
                trip.reach_full_speed();
                trip.sail(8.0, |tick, _| MotionIntent {
                    forward: 0.0,
                    turn: if tick % 25 < 15 { between_taps } else { side },
                })
                .iter()
                .map(|motion| motion.angular_velocity_rad_s * DT_SECONDS)
                .sum::<f64>()
                .abs()
            });
            assert!(
                let_go_rad < 1.5 * held_rad,
                "{let_go_rad} against {held_rad} rad, {degrees} degrees off the wind, {side}"
            );
        }
    }
}
