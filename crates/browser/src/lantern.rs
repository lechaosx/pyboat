use rapier2d_f64::glamx::{Mat4, Vec2, Vec3, Vec4};
use simulation::WorldGeometry;

use crate::{BoatScene, BoatSpriteVertex};

pub(crate) const LANTERN_REACH_M: f32 = 12.0;

// A one-candle lantern is a representative fixture, not a measured lamp:
// NIST's candela history gives the candle scale (https://www.nist.gov/si-redefinition/candela).
// An isotropic 1 cd emitter has 4π lm. A 1 cm luminous sphere represents the
// flame's finite extent; its radiance is I/(πr²), including for its visible mesh.
const LANTERN_INTENSITY_CD: f32 = 1.0;
const LANTERN_RADIUS_M: f32 = 0.01;
const LOWER_CAP_HALF_WIDTH_M: f32 = 0.055;
const LOWER_CAP_TOP_M: f32 = 0.068;
const FLAME_HEIGHT_M: f32 = 0.21;

pub(crate) fn lantern_flicker(time_seconds: f64, seed: u64) -> (f32, [f32; 3]) {
    // A sheltered single flame is not a periodic oscillator (Chen et al.,
    // 2019, doi:10.1038/s41598-018-36754-w). These small filtered fluctuations
    // represent residual airflow, rather than a calibrated combustion model.
    let noise = |rate: f64, channel: u64| {
        let phase = time_seconds * rate;
        let epoch = phase.floor() as i64;
        let t = (phase - phase.floor()) as f32;
        let sample = |epoch: i64| {
            let mut bits = (epoch as u64) ^ seed.wrapping_mul(0x9e3779b97f4a7c15) ^ channel;
            bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
            bits ^= bits >> 31;
            ((bits >> 40) as f32 / 16777215.0) * 2.0 - 1.0
        };
        let blend = t * t * (3.0 - 2.0 * t);
        sample(epoch) * (1.0 - blend) + sample(epoch + 1) * blend
    };
    (
        1.0 + 0.08 * noise(2.0, 0) + 0.02 * noise(8.0, 1),
        [
            0.001 * noise(2.0, 2),
            0.001 * noise(2.0, 3),
            0.002 * noise(2.0, 4),
        ],
    )
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub(crate) struct LanternSource {
    pub position_and_intensity: [f32; 4],
    pub cockpit_height_flux_and_spread: [f32; 4],
}

#[cfg(any(target_arch = "wasm32", feature = "playground"))]
pub(crate) fn cockpit_light(
    lamp_height_m: f32,
    intensity_cd: f32,
    hull_length_m: f32,
    hull_half_beam_m: f32,
) -> [f32; 4] {
    // Replace the cockpit and lower cap by circular footprints. The power
    // reaching the cockpit is the candela times its unoccluded solid angle.
    // Rays carry equal power per cosine interval, which also gives ⟨r²⟩.
    let below_flame_m = FLAME_HEIGHT_M + crate::boat_asset::COCKPIT_FLOOR_BELOW_SHEER_M;
    let cockpit_radius_m = (0.5 * hull_length_m * hull_half_beam_m).sqrt();
    let cap_radius_m = 2.0 * LOWER_CAP_HALF_WIDTH_M / std::f32::consts::PI.sqrt();
    let cap_distance_m = FLAME_HEIGHT_M - LOWER_CAP_TOP_M;
    let cutoff_cosine = cap_distance_m / cap_distance_m.hypot(cap_radius_m);
    let rim_cosine = below_flame_m / below_flame_m.hypot(cockpit_radius_m);
    let flux_lm = std::f32::consts::TAU * intensity_cd * (cutoff_cosine - rim_cosine).max(0.0);
    let footprint_sigma_m =
        below_flame_m * (0.5 * ((cutoff_cosine * rim_cosine).recip() - 1.0)).sqrt();
    [
        lamp_height_m - below_flame_m,
        flux_lm,
        footprint_sigma_m,
        0.0,
    ]
}

pub(crate) fn lantern_intensity_cd(world: WorldGeometry, sun_height: f32) -> f32 {
    LANTERN_INTENSITY_CD
        * (1.0 - game::celestial_disc_visibility_at_height(world, 0.0, sun_height, 0.00465))
}

pub(crate) fn lantern_projection(position_m: Vec3, face: usize) -> Mat4 {
    let (direction, up) = [
        (Vec3::X, -Vec3::Y),
        (-Vec3::X, -Vec3::Y),
        (Vec3::Y, Vec3::Z),
        (-Vec3::Y, -Vec3::Z),
        (Vec3::Z, -Vec3::Y),
        (-Vec3::Z, -Vec3::Y),
    ][face];
    let right = direction.cross(up);
    let up = right.cross(direction);
    let row = |axis: Vec3| axis.extend(-axis.dot(position_m));
    let w = row(direction);
    let near = LANTERN_RADIUS_M;
    let far_m = LANTERN_REACH_M;
    let z = w * (far_m / (far_m - near)) - Vec4::W * (near * far_m / (far_m - near));
    Mat4::from_cols(row(right), row(up), z, w).transpose()
}

pub(crate) fn lantern_mesh(
    scene: &BoatScene,
    intensity_cd: f32,
    displacement_m: [f32; 3],
) -> Vec<BoatSpriteVertex> {
    let stern = (scene.hull_m[7] + scene.hull_m[8]) * 0.5;
    let forward = (scene.hull_m[0] - stern).normalize();
    let port = Vec2::new(-forward.y, forward.x);
    let mount = crate::boat_asset::lantern_mount(scene);
    let vertex = |[x, y, z]: [f32; 3]| BoatSpriteVertex {
        image: 1,
        position_m: mount + forward * x + port * y,
        height_m: z,
        sail: false,
        uv: [0.0; 2],
        shade: 2.0,
        opacity: 1.0,
    };
    let corners = |x: f32, y: f32, z| [[-x, -y, z], [x, -y, z], [x, y, z], [-x, y, z]];
    let mut vertices = Vec::with_capacity(228);
    let lower_cap_bottom_m = LOWER_CAP_TOP_M - 0.02;
    let foot = corners(0.063, 0.105, crate::boat_asset::THWART_TOP_M);
    let neck = corners(0.028, 0.028, lower_cap_bottom_m);
    for (i, j) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
        vertices.extend([foot[i], foot[j], neck[j], foot[i], neck[j], neck[i]].map(vertex));
    }
    let mut block = |lower: [f32; 3], upper: [f32; 3]| {
        let corners: [[f32; 3]; 8] = std::array::from_fn(|i| {
            [
                if i & 1 == 0 { lower[0] } else { upper[0] },
                if i & 2 == 0 { lower[1] } else { upper[1] },
                if i & 4 == 0 { lower[2] } else { upper[2] },
            ]
        });
        for face in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            for i in [face[0], face[1], face[2], face[0], face[2], face[3]] {
                vertices.push(vertex(corners[i]));
            }
        }
    };
    block(
        [
            -LOWER_CAP_HALF_WIDTH_M,
            -LOWER_CAP_HALF_WIDTH_M,
            lower_cap_bottom_m,
        ],
        [
            LOWER_CAP_HALF_WIDTH_M,
            LOWER_CAP_HALF_WIDTH_M,
            LOWER_CAP_TOP_M,
        ],
    );
    for x in [-0.05_f32, 0.05] {
        for y in [-0.05_f32, 0.05] {
            block(
                [x - 0.004, y - 0.004, LOWER_CAP_TOP_M],
                [x + 0.004, y + 0.004, 0.28],
            );
        }
    }
    let eaves = corners(0.06, 0.06, 0.28);
    let peak = [0.0, 0.0, 0.315];
    for (i, j) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
        vertices.extend([eaves[i], eaves[j], peak].map(vertex));
    }
    vertices.extend([eaves[0], eaves[2], eaves[1], eaves[0], eaves[3], eaves[2]].map(vertex));
    let position_m = mount + forward * displacement_m[0] + port * displacement_m[1];
    let emission = intensity_cd / (LANTERN_RADIUS_M.powi(2) * game::ZENITH_DAYLIGHT_LUX);
    for uv in [
        [-1.0, -1.0],
        [1.0, -1.0],
        [1.0, 1.0],
        [-1.0, -1.0],
        [1.0, 1.0],
        [-1.0, 1.0],
    ] {
        vertices.push(BoatSpriteVertex {
            image: 1,
            position_m,
            height_m: FLAME_HEIGHT_M + displacement_m[2],
            sail: false,
            uv,
            shade: 3.0 + emission,
            opacity: 1.0,
        });
    }
    vertices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lantern_footing_touches_the_fore_thwart() {
        let scene = crate::boat_scene(
            game::dinghy_parameters(),
            simulation::BoatMotion {
                position_m: Default::default(),
                velocity_m_s: Default::default(),
                angle_rad: 0.0,
                angular_velocity_rad_s: 0.0,
                sail_angle_rad: 0.0,
                sail_angular_velocity_rad_s: 0.0,
                rudder_angle_rad: 0.0,
                rudder_angular_velocity_rad_s: 0.0,
            },
        );
        let hull = crate::hull_sprite_mesh(&scene);
        let fixture = lantern_mesh(&scene, 1.0, [0.0; 3]);
        let footing_m = fixture
            .iter()
            .map(|v| v.height_m)
            .min_by(f32::total_cmp)
            .unwrap();
        for foot in fixture.iter().filter(|v| v.height_m == footing_m) {
            assert!(
                hull.as_chunks::<3>().0.iter().any(|triangle| {
                    if triangle
                        .iter()
                        .any(|v| v.height_m != footing_m || v.position_m.x <= 0.0)
                    {
                        return false;
                    }
                    let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|v| v.position_m);
                    let p = foot.position_m;
                    let sides = [(a, b), (b, c), (c, a)].map(|(a, b)| (b - a).perp_dot(p - a));
                    sides.iter().all(|&s| s >= 0.0) || sides.iter().all(|&s| s <= 0.0)
                }),
                "footing vertex {foot:?} does not meet the fore thwart"
            );
        }
    }

    #[test]
    fn flicker_is_continuous_independent_and_stable_after_long_world_times() {
        let start = 1e9;
        let a = lantern_flicker(start, 1);
        let b = lantern_flicker(start + 0.01, 1);
        let other = lantern_flicker(start, 2);
        assert_ne!(a, b);
        assert_ne!(a, other);
        assert_eq!(a, lantern_flicker(start, 1));
        let before_boundary = lantern_flicker(start + 0.5 - 1e-7, 1);
        let after_boundary = lantern_flicker(start + 0.5 + 1e-7, 1);
        assert!((before_boundary.0 - after_boundary.0).abs() < 1e-6);
        for i in 0..1000 {
            let (power, movement) = lantern_flicker(start + f64::from(i) * 0.01, 1);
            assert!(power.is_finite() && power > 0.0);
            assert!(
                movement
                    .into_iter()
                    .all(|distance| distance.abs() < LANTERN_RADIUS_M)
            );
        }
        let mean = (0..10000)
            .map(|i| lantern_flicker(start + f64::from(i) * 0.01, 1).0)
            .sum::<f32>()
            / 10000.0;
        assert!((mean - 1.0).abs() < 0.03, "mean {mean}");
    }

    #[test]
    fn the_lantern_lights_as_the_sun_sets_without_changing_its_night_output() {
        let world = WorldGeometry::default();
        assert_eq!(lantern_intensity_cd(world, 0.1), 0.0);
        assert_eq!(lantern_intensity_cd(world, -0.1), 1.0);
        assert_eq!(lantern_intensity_cd(world, -1.0), 1.0);
        assert!((lantern_intensity_cd(world, 0.0) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn point_shadows_cover_receivers_above_below_and_around_a_low_lantern() {
        use rapier2d_f64::glamx::Vec3;
        let lamp = Vec3::new(2.0, -1.0, 0.8);
        for (face, direction) in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z]
            .into_iter()
            .enumerate()
        {
            let projection = lantern_projection(lamp, face);
            let near = projection.project_point3(lamp + direction);
            let far = projection.project_point3(lamp + 2.0 * direction);
            assert!(
                near.x.abs() < 1e-5 && near.y.abs() < 1e-5,
                "face {face}: {near:?}"
            );
            assert!(
                near.z > 0.0 && near.z < far.z && far.z < 1.0,
                "face {face}: {near:?} {far:?}"
            );
        }
    }
}
