use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, TAU};

use rapier2d_f64::prelude::Rotation;
use simulation::TICKS_PER_SECOND;
use wasm_bindgen::prelude::*;

use super::{
    BoatMotion, DinghyCanvas, Environment, MotionIntent, PlaygroundBoat, SharedSimulation, Vector,
    WorldGeometry, canvas_policy, dinghy_parameters,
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
    let policy = canvas_policy(controller).ok_or_else(|| JsError::new("Unknown canvas policy"))?;
    let (motion, environment) = fixture(bearing, wind, speed);
    let params = dinghy_parameters();
    let mut simulation = SharedSimulation::new();
    simulation.add_boat(params, motion);
    let to_hull = Rotation::new(-motion.angle_rad);
    let angle_deg = |angle: Option<f64>| angle.map_or(f64::NAN, f64::to_degrees);
    let mut values = Vec::with_capacity(((2 * HALF_WIDTH + 1).pow(2) * 12) as usize);

    for y in (-HALF_WIDTH..=HALF_WIDTH).rev() {
        for x in -HALF_WIDTH..=HALF_WIDTH {
            let forward = f64::from(y) / f64::from(HALF_WIDTH);
            let rudder_goal = f64::from(x) / f64::from(HALF_WIDTH) * params.max_rudder_angle_rad;
            let mut canvas = DinghyCanvas::default();
            canvas.set_policy(policy);
            let (trim, motor, exposed) =
                canvas.target_details(params, motion, environment, forward, 1.0);
            let sail_pose = trim
                .unwrap_or(motion.sail_angle_rad)
                .clamp(-params.max_sail_angle_rad, params.max_sail_angle_rad);
            let rudder_pose =
                rudder_goal.clamp(-params.max_rudder_angle_rad, params.max_rudder_angle_rad);
            let [sail, total] = simulation.sample_playground_loads(
                BoatMotion {
                    sail_angle_rad: sail_pose,
                    rudder_angle_rad: rudder_pose,
                    ..motion
                },
                environment,
                params.sail_area_m2 * exposed,
            );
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
                    rudder_goal.to_degrees(),
                    rudder_pose.to_degrees(),
                    angle_deg(trim),
                    angle_deg(motor),
                    sail_pose.to_degrees(),
                    exposed,
                ]
                .map(|value| value as f32),
            );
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
    let policy = canvas_policy(controller).ok_or_else(|| JsError::new("Unknown canvas policy"))?;
    let (start, environment) = fixture(bearing, wind, speed);
    let input = match input_name {
        "stick_left" => [0.0, 0.0, -1.0, 0.0],
        "stick_partial_up_left" => [0.0, 0.0, -0.75, 0.5],
        "keyboard_left" => [0.0, 1.0, 0.0, 0.0],
        "keyboard_full_ahead_left" => [1.0, 1.0, 0.0, 0.0],
        "keyboard_ahead_then_astern_at_10s" => [1.0, 0.0, 0.0, 0.0],
        _ => return Err(JsError::new("Unknown replay input")),
    };
    let geometry = WorldGeometry::default();
    let mut simulation = SharedSimulation::new_with_world_geometry(geometry);
    simulation.add_boat(dinghy_parameters(), start);
    let mut boat = PlaygroundBoat {
        simulation,
        geometry,
        seed: 0,
        tick: 0,
        input,
        intent: MotionIntent::default(),
        dinghy_canvas: DinghyCanvas::default(),
        sail_canvas: 1.0,
    };
    boat.set_canvas_policy(policy);
    const STEPS: u64 = 24 * TICKS_PER_SECOND;
    const STRIDE: u64 = TICKS_PER_SECOND / 4;
    let mut values = Vec::with_capacity((STEPS / STRIDE + 1) as usize * 6);
    let to_start = Rotation::new(-start.angle_rad);
    let mut previous_angle = start.angle_rad;
    let mut yaw = 0.0;
    for step in 0..=STEPS {
        if input_name == "keyboard_ahead_then_astern_at_10s" && step == 10 * TICKS_PER_SECOND {
            boat.set_player_input([-1.0, 0.0, 0.0, 0.0]);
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
                motion.sail_angle_rad.to_degrees(),
                boat.sail_canvas(),
            ]);
        }
        if step < STEPS {
            boat.step_in_environment(environment);
        }
    }
    Ok(values)
}
