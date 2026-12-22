use browser::{
    DEFAULT_VIEW_HEIGHT_M, boat_scene, bounded_canvas_dimensions, gameplay_view_height_m,
    player_motion_intent, scale_bar, view_width_m, viewport_interest_radius_m, windsock_extension,
    zoom_view_height_m,
};
use game::dinghy_parameters;
use rapier2d_f64::glamx::Vec2 as Vector;
use rapier2d_f64::prelude::Vector as PhysicsVector;
use simulation::{BoatMotion, MotionIntent};

const SCENE_SHADER: &str = include_str!(concat!(env!("OUT_DIR"), "/scene-production.wgsl"));

fn assert_vector_close(actual: Vector, expected: Vector) {
    assert!(
        (actual - expected).length() < 1.0e-5,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn boat_scene_follows_hull_and_surface_motion() {
    let motion = BoatMotion {
        position_m: PhysicsVector::new(3.0, 4.0),
        velocity_m_s: PhysicsVector::ZERO,
        angle_rad: std::f64::consts::PI / 2.0,
        angular_velocity_rad_s: 0.0,
        sail_angle_rad: std::f64::consts::PI / 2.0,
        sail_angular_velocity_rad_s: 0.0,
        rudder_angle_rad: 0.0,
        rudder_angular_velocity_rad_s: 0.0,
    };

    let parameters = dinghy_parameters();
    let scene = boat_scene(parameters, motion);

    assert_vector_close(
        scene.hull_m[0],
        Vector::new(3.0, 4.0 + parameters.hull.length_m as f32 / 2.0),
    );
    assert_vector_close(scene.sail_m[0], Vector::new(3.0, 4.4));
    assert_vector_close(scene.sail_m[1], Vector::new(5.0, 4.4));
    assert_vector_close(
        scene.rudder_m[0],
        Vector::new(3.0, 4.0 + parameters.rudder_position_m.x as f32),
    );
    assert_vector_close(
        scene.rudder_m[1],
        Vector::new(
            3.0,
            4.0 + parameters.rudder_position_m.x as f32 - parameters.rudder_draw_length_m as f32,
        ),
    );
}

#[test]
fn viewport_interest_covers_the_visible_rectangle_and_boat_margin() {
    assert!((viewport_interest_radius_m(4.0 / 3.0, 15.0) - 15.0).abs() < 1.0e-5);
}

#[test]
fn viewport_interest_remains_finite_at_extreme_zoom() {
    assert!(viewport_interest_radius_m(4.0, f32::MAX).is_finite());
    assert!(view_width_m(4.0, f32::MAX).is_finite());
    let scale = scale_bar(f32::MAX, 1.0);
    assert!(scale.distance_m.is_finite());
    assert!(scale.width_px.is_finite());
}

#[test]
fn canvas_dimensions_preserve_aspect_ratio_within_the_device_limit() {
    assert_eq!(
        bounded_canvas_dimensions(800, 600, 2.0, 8_192),
        (1_600, 1_200)
    );
    assert_eq!(
        bounded_canvas_dimensions(10_000, 5_000, 2.0, 8_192),
        (8_192, 4_096),
    );
}

#[test]
fn gameplay_views_trade_width_for_height_at_equal_area() {
    let reference_area_m2 = 400.0;
    for (width_px, height_px) in [(1920, 1080), (1080, 1920), (800, 800), (2100, 900)] {
        let aspect = width_px as f32 / height_px as f32;
        let height_m = gameplay_view_height_m(aspect, DEFAULT_VIEW_HEIGHT_M);
        let width_m = view_width_m(aspect, height_m);
        assert!((width_m * height_m - reference_area_m2).abs() < 1e-3);
        assert!((width_m / width_px as f32 - height_m / height_px as f32).abs() < 1e-6);
        let scale = scale_bar(height_m, height_px as f32);
        assert!((scale.distance_m * height_px as f32 / scale.width_px - height_m).abs() < 1e-4);
        assert!(viewport_interest_radius_m(aspect, height_m) >= width_m.hypot(height_m) / 2.0);
    }
    assert_eq!(
        gameplay_view_height_m(16.0 / 9.0, DEFAULT_VIEW_HEIGHT_M),
        15.0
    );
    assert_eq!(gameplay_view_height_m(1.0, DEFAULT_VIEW_HEIGHT_M), 20.0);
}

#[test]
fn gameplay_resize_keeps_zoom_and_reset_restores_default_area() {
    let zoomed = zoom_view_height_m(DEFAULT_VIEW_HEIGHT_M, 600.0);
    let landscape_height = gameplay_view_height_m(16.0 / 9.0, zoomed);
    let portrait_height = gameplay_view_height_m(9.0 / 16.0, zoomed);
    assert!((landscape_height * 16.0 / 9.0 - portrait_height).abs() < 1e-4);
    let restored = zoom_view_height_m(zoomed, -600.0);
    for aspect in [3.0 / 7.0, 1.0, 16.0 / 9.0, 7.0 / 3.0] {
        let height = gameplay_view_height_m(aspect, restored);
        assert!((height * view_width_m(aspect, height) - 400.0).abs() < 1e-3);
    }
}

#[test]
fn wheel_zoom_scales_without_an_artificial_view_limit() {
    let zoomed_out = zoom_view_height_m(15.0, 1_000.0);
    let restored = zoom_view_height_m(zoomed_out, -1_000.0);

    assert!(zoomed_out > 15.0);
    assert!((restored - 15.0).abs() < 1.0e-4);
}

#[test]
fn scale_bar_uses_real_world_distance_at_every_zoom() {
    let normal = scale_bar(15.0, 900.0);
    assert_eq!(normal.distance_m, 2.0);
    assert_eq!(normal.label, "2 m");
    assert!((normal.width_px - 120.0).abs() < 1.0e-5);

    let far = scale_bar(15_000.0, 900.0);
    assert_eq!(far.distance_m, 2_000.0);
    assert_eq!(far.label, "2 km");
    assert!((far.width_px - 120.0).abs() < 1.0e-5);

    let close = scale_bar(0.15, 900.0);
    assert_eq!(close.distance_m, 0.02);
    assert_eq!(close.label, "2 cm");
    assert!((close.width_px - 120.0).abs() < 1.0e-4);
}

#[test]
fn windsock_reveals_one_band_per_three_knots() {
    const THREE_KNOTS_M_S: f32 = 1.543_333_4;

    assert_eq!(windsock_extension(0.0), 0.0);
    assert!((windsock_extension(THREE_KNOTS_M_S) - 0.2).abs() < 1.0e-5);
    assert!((windsock_extension(2.0 * THREE_KNOTS_M_S) - 0.4).abs() < 1.0e-5);
    assert_eq!(windsock_extension(5.0 * THREE_KNOTS_M_S), 1.0);
    assert_eq!(windsock_extension(20.0), 1.0);
}

#[test]
fn scene_shader_satisfies_webgpu_validation() {
    let module =
        naga::front::wgsl::parse_str(SCENE_SHADER).expect("scene shader should be valid WGSL");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .expect("scene shader should satisfy WebGPU validation");
}

#[test]
fn boat_sprite_shader_satisfies_webgpu_validation() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/boat-sprite.wgsl"));
    let module = naga::front::wgsl::parse_str(shader).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::MULTISAMPLED_SHADING,
    )
    .validate(&module)
    .unwrap();
}

#[test]
fn player_input_maps_keyboard_and_world_relative_motion() {
    let heading_rad = Some(135.0_f64.to_radians());

    let gamepad = player_motion_intent(heading_rad, 0.0, 0.0, 0.0, 1.0);
    assert!((gamepad.forward - 1.0).abs() < 1.0e-5);
    assert!((gamepad.turn + 1.0).abs() < 1.0e-5);

    assert_eq!(
        player_motion_intent(heading_rad, 1.0, -1.0, 0.0, 0.0),
        MotionIntent {
            forward: 1.0,
            turn: -1.0,
        }
    );

    let small_gamepad = player_motion_intent(heading_rad, 0.0, 0.0, 0.1, 0.1);
    let mapped_magnitude = small_gamepad.forward.abs().max(small_gamepad.turn.abs());
    assert!((mapped_magnitude - 0.02_f64.sqrt()).abs() < 1.0e-5);
}

#[test]
fn player_input_combines_keyboard_with_world_steering_in_boat_coordinates() {
    let heading_rad = Some(135.0_f64.to_radians());

    let intent = player_motion_intent(heading_rad, 1.0, 0.0, 0.0, -0.5);
    assert!((intent.forward - 0.5).abs() < 1.0e-5, "{intent:?}");
    assert!((intent.turn - 0.5).abs() < 1.0e-5, "{intent:?}");

    assert_eq!(
        player_motion_intent(heading_rad, 1.0, 1.0, 0.0, 2.0),
        MotionIntent {
            forward: 1.0,
            turn: 0.0,
        }
    );
}
