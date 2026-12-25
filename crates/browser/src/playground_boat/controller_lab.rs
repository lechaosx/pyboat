use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, TAU};

use rapier2d_f64::prelude::Rotation;
use simulation::TICKS_PER_SECOND;
use wasm_bindgen::prelude::*;

use super::{
    BoatMotion, Controller, Environment, MotionIntent, PlaygroundBoat, SharedSimulation, Vector,
    WorldGeometry, configuration,
};

fn fixture(bearing: i32, wind: i32, speed: i32) -> (BoatMotion, Environment) {
    let wind_from = match bearing {
        0 => Vector::X,
        45 => Vector::splat(FRAC_1_SQRT_2),
        -45 => Vector::new(FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
        90 => Vector::Y,
        -90 => -Vector::Y,
        135 => Vector::new(-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
        -135 => Vector::splat(-FRAC_1_SQRT_2),
        180 => -Vector::X,
        _ => Vector::from_angle(f64::from(bearing).to_radians()),
    };
    let motion = BoatMotion {
        position_m: Vector::ZERO,
        angle_rad: FRAC_PI_2,
        velocity_m_s: Vector::new(0.0, f64::from(speed)),
        angular_velocity_rad_s: 0.0,
        sail_angle_rad: 0.0,
        sail_angular_velocity_rad_s: 0.0,
        rudder_angle_rad: 0.0,
        rudder_angular_velocity_rad_s: 0.0,
    };
    let environment = Environment {
        true_wind_velocity_m_s: f64::from(wind) * Vector::new(wind_from.y, -wind_from.x),
        water_depth_m: f64::INFINITY,
        ..Environment::default()
    };
    (motion, environment)
}

#[wasm_bindgen]
pub fn sample_stick_map(
    controller: &str,
    bearing: i32,
    wind: i32,
    speed: i32,
) -> Result<Vec<f32>, JsError> {
    const HALF_WIDTH: i32 = 64;
    let (shape, settings) = configuration(controller).map_err(JsError::new)?;
    let (motion, environment) = fixture(bearing, wind, speed);
    let initial = Controller::new(shape, settings, motion, environment).map_err(JsError::new)?;
    let params = initial.parameters();
    let mut simulation = SharedSimulation::new();
    simulation.add_boat(params, motion);
    let to_hull = Rotation::new(-motion.angle_rad);
    let angle_deg = |angle: Option<f64>| angle.map_or(f64::NAN, f64::to_degrees);
    let fields = if initial.brig().is_some() { 20 } else { 12 };
    let wind = to_hull.transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s);
    let mut values = Vec::with_capacity(((2 * HALF_WIDTH + 1).pow(2) * fields) as usize);

    for y in (-HALF_WIDTH..=HALF_WIDTH).rev() {
        for x in -HALF_WIDTH..=HALF_WIDTH {
            let forward = f64::from(y) / f64::from(HALF_WIDTH);
            let intent = MotionIntent {
                forward,
                turn: -f64::from(x) / f64::from(HALF_WIDTH),
            };
            let orders = initial.clone().orders(motion, environment, intent);
            let rudder_goal = orders.rudder;
            let trim = orders.sails[0].angle_rad;
            let exposed = orders.sails[0].canvas;
            let sail_pose = trim
                .unwrap_or(motion.sail_angle_rad)
                .clamp(-params.max_sail_angle_rad, params.max_sail_angle_rad);
            let rudder_pose = rudder_goal
                .unwrap_or(motion.rudder_angle_rad)
                .clamp(-params.max_rudder_angle_rad, params.max_rudder_angle_rad);
            let [mut sail, mut total] = simulation.sample_playground_loads(
                BoatMotion {
                    sail_angle_rad: sail_pose,
                    rudder_angle_rad: rudder_pose,
                    ..motion
                },
                environment,
                params.sail_area_m2 * exposed,
            );
            if let Some(rig) = initial.brig() {
                let load = rig.target_load(motion, wind, orders.sails);
                sail = [load.force_n.x, load.force_n.y, load.yaw_moment_n_m];
                for j in 0..3 {
                    total[j] += sail[j];
                }
            }
            let hull_sail = to_hull.transform_vector(Vector::new(sail[0], sail[1]));
            let hull_total = to_hull.transform_vector(Vector::new(total[0], total[1]));
            values.extend(
                [
                    hull_sail.x,
                    hull_sail.y,
                    sail[2],
                    hull_total.x,
                    hull_total.y,
                    total[2],
                    angle_deg(rudder_goal),
                    rudder_pose.to_degrees(),
                ]
                .map(|value| value as f32),
            );
            if let Some(rig) = initial.brig() {
                for (target, current) in orders.sails.into_iter().zip(rig.angles()) {
                    values.extend(
                        [
                            angle_deg(target.angle_rad),
                            target.angle_rad.unwrap_or(current).to_degrees(),
                            target.canvas,
                        ]
                        .map(|v| v as f32),
                    );
                }
            } else {
                values.extend(
                    [
                        angle_deg(trim),
                        angle_deg(orders.motor),
                        sail_pose.to_degrees(),
                        exposed,
                    ]
                    .map(|v| v as f32),
                );
            }
        }
    }
    Ok(values)
}

#[wasm_bindgen]
pub fn sample_stick_replay(
    controller: &str,
    bearing: i32,
    wind: i32,
    speed: i32,
    input_name: &str,
) -> Result<Vec<f64>, JsError> {
    let (shape, settings) = configuration(controller).map_err(JsError::new)?;
    let (start, environment) = fixture(bearing, wind, speed);
    let input = match input_name {
        "stick_left" => [0.0, 0.0, -1.0, 0.0],
        "stick_partial_up_left" => [0.0, 0.0, -0.75, 0.5],
        "keyboard_left" => [0.0, 1.0, 0.0, 0.0],
        "keyboard_full_ahead_left" => [1.0, 1.0, 0.0, 0.0],
        "keyboard_ahead_then_astern_at_10s" | "keyboard_ahead_then_let_go_at_10s" => {
            [1.0, 0.0, 0.0, 0.0]
        }
        _ => return Err(JsError::new("Unknown replay input")),
    };
    let geometry = WorldGeometry::default();
    let mut simulation = SharedSimulation::new_with_world_geometry(geometry);
    let controller = Controller::new(shape, settings, start, environment).map_err(JsError::new)?;
    simulation.add_boat(controller.parameters(), start);
    let mut boat = PlaygroundBoat {
        simulation,
        geometry,
        seed: 0,
        tick: 0,
        input,
        intent: MotionIntent::default(),
        controller,
    };

    const STEPS: u64 = 24 * TICKS_PER_SECOND;
    const STRIDE: u64 = TICKS_PER_SECOND / 4;
    let fields = if boat.brig().is_some() { 12 } else { 6 };
    let mut values = Vec::with_capacity((STEPS / STRIDE + 1) as usize * fields);
    let to_start = Rotation::new(-start.angle_rad);
    let mut previous_angle = start.angle_rad;
    let mut yaw = 0.0;
    for step in 0..=STEPS {
        if step == 10 * TICKS_PER_SECOND {
            match input_name {
                "keyboard_ahead_then_astern_at_10s" => {
                    boat.set_player_input([-1.0, 0.0, 0.0, 0.0]);
                }
                "keyboard_ahead_then_let_go_at_10s" => boat.set_player_input([0.0; 4]),
                _ => {}
            }
        }
        let motion = boat.motion();
        yaw += (motion.angle_rad - previous_angle + PI).rem_euclid(TAU) - PI;
        previous_angle = motion.angle_rad;
        if step % STRIDE == 0 {
            let velocity = Rotation::new(-motion.angle_rad).transform_vector(motion.velocity_m_s);
            let displacement = to_start.transform_vector(motion.position_m - start.position_m);
            values.extend([
                step as f64 / TICKS_PER_SECOND as f64,
                yaw.to_degrees(),
                velocity.x,
                displacement.y,
            ]);
            if let Some(rig) = boat.brig() {
                for (index, angle) in rig.angles().into_iter().enumerate() {
                    values.extend([angle.to_degrees(), rig.sail_canvas(index)]);
                }
            } else {
                values.extend([motion.sail_angle_rad.to_degrees(), boat.sail_canvas()]);
            }
        }
        if step < STEPS {
            boat.step_in_environment(environment);
        }
    }
    Ok(values)
}
