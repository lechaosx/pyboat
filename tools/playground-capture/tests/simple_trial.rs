//! The trial `simple` of web/src/trials.ts shows the water's motion and the ground
//! as the simulation has them. Delete this file with the trial.

use browser::{BoatScene, SimpleTrialFrame, SimpleTrialPicture, boat_scene};
use game::{
    dinghy_parameters, procedural_ground_elevation_m, procedural_water_depth_m,
    procedural_water_height_m, procedural_world_environment, sea_orbital_displacement_m,
    surface_drift_m_s,
};
use rapier2d_f64::glamx::{DVec2, Vec2 as Vector};
use simulation::{BoatMotion, TICKS_PER_SECOND, WorldGeometry};

const SEED: u64 = 0x5eed;
const SIZE: u32 = 1024;
const VIEW_M: f32 = 12.0;

/// A picture in display values from 0 to 1.
struct Picture(Vec<[f32; 3]>);

impl Picture {
    /// What the last of the frames shows, each a camera's place, a tick and boats.
    fn after(frames: &[(Vector, u64, &[BoatScene])]) -> Self {
        pollster::block_on(async {
            let instance = wgpu::Instance::default();
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();
            let size = wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            };
            let format = wgpu::TextureFormat::Rgba8Unorm;
            let target = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let mut picture = SimpleTrialPicture::new(&device, format);
            let mut drawn_tick = frames[0].1;
            for &(camera_m, tick, scenes) in frames {
                picture.draw(
                    &device,
                    &queue,
                    &target.create_view(&Default::default()),
                    (SIZE, SIZE),
                    &SimpleTrialFrame {
                        world_geometry: WorldGeometry::default(),
                        match_seed: SEED,
                        clock: (tick, 0.0),
                        camera_m,
                        view_height_m: VIEW_M,
                        scenes,
                        flotsam: &[],
                        elapsed_seconds: (tick - drawn_tick) as f64 / TICKS_PER_SECOND as f64,
                    },
                );
                drawn_tick = tick;
            }
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(4 * SIZE * SIZE),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * SIZE),
                        rows_per_image: None,
                    },
                },
                size,
            );
            queue.submit(Some(encoder.finish()));
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, |result| result.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let bytes = buffer.slice(..).get_mapped_range().unwrap();
            let pixels = bytes.as_chunks::<4>().0.iter();
            Self(
                pixels
                    .map(|&[r, g, b, _]| [r, g, b].map(|value| f32::from(value) / 255.0))
                    .collect(),
            )
        })
    }

    /// The pixels no further than `radius_m` from a place, itself from the
    /// view's centre.
    fn around(&self, place_m: Vector, radius_m: f32) -> impl Iterator<Item = [f32; 3]> {
        let pixels_per_m = SIZE as f32 / VIEW_M;
        let at = Vector::new(place_m.x, -place_m.y) * pixels_per_m + 0.5 * SIZE as f32;
        let reach = radius_m * pixels_per_m;
        let range = move |at: f32| {
            (at - reach).round().max(0.0) as u32..=((at + reach).round() as u32).min(SIZE - 1)
        };
        range(at.y).flat_map(move |y| range(at.x).map(move |x| self.0[(y * SIZE + x) as usize]))
    }
}

fn own_boat(position_m: Vector, velocity_m_s: Vector) -> BoatScene {
    let mut boat = boat_scene(
        dinghy_parameters(),
        BoatMotion {
            position_m: position_m.as_dvec2(),
            velocity_m_s: velocity_m_s.as_dvec2(),
            angle_rad: 0.0,
            angular_velocity_rad_s: 0.0,
            sail_angle_rad: 0.0,
            sail_angular_velocity_rad_s: 0.0,
            rudder_angle_rad: 0.0,
            rudder_angular_velocity_rad_s: 0.0,
        },
    );
    boat.is_local = true;
    boat
}

#[test]
fn water_passes_a_boat_as_waves_and_drift_carry_it() {
    const TICKS: u64 = TICKS_PER_SECOND / 2;
    const FRAMES: u64 = 15;
    let velocity_m_s = Vector::new(3.0, 0.0);
    let world = WorldGeometry::default();
    let edge_m = 0.5 * world.width_m() as f32;
    let open_sea_at_the_edge = (0..200)
        .map(|index| Vector::new(edge_m - 1.0, 100.0 * index as f32))
        .find(|&place_m| procedural_water_depth_m(world, SEED, 36_000.0, place_m) > 200.0)
        .unwrap();
    for (start_m, time) in [
        (Vector::new(13325.3, -5213.1), 1_359_700),
        // A gale.
        (Vector::new(19159.0, -2515.4), 50_600),
        (open_sea_at_the_edge, 36_000),
    ] {
        let boats: Vec<_> = (0..=FRAMES)
            .map(|frame| {
                let ticks = frame * TICKS / FRAMES;
                let at_m = start_m + velocity_m_s * (ticks as f32 / TICKS_PER_SECOND as f32);
                let tick = time * TICKS_PER_SECOND + ticks;
                (at_m, tick, [own_boat(at_m, velocity_m_s)])
            })
            .collect();
        let frames: Vec<_> = (boats.iter())
            .map(|(at_m, tick, boat)| (*at_m, *tick, boat.as_slice()))
            .collect();
        let picture = Picture::after(&frames);
        let &(camera_m, tick, _) = frames.last().unwrap();

        let water = procedural_world_environment(world, SEED, tick, camera_m);
        let drift_m_s = water.ocean.current_velocity_m_s.as_dvec2()
            + DVec2::from(surface_drift_m_s(
                &water.wave_forcing,
                f64::from(water.celestial.geographic_latitude_degrees),
            ));
        let drift_m = drift_m_s * (TICKS as f64 / TICKS_PER_SECOND as f64);
        let mut greens: Vec<_> = picture.0.iter().map(|[_, g, _]| *g).collect();
        greens.sort_by(f32::total_cmp);
        // Dots and the boat cover less than half of it.
        let sea = greens[greens.len() / 2];
        let mut moved_m: f64 = 0.0;
        let (mut dots, mut clear) = (0, 0);
        for y in -7..=7 {
            for x in -7..=7 {
                let calm_m = camera_m.round() + Vector::new(x as f32, y as f32) + drift_m.as_vec2();
                let wrapped_m = world.wrap_position_m(calm_m.as_dvec2().into());
                let displacement_m = sea_orbital_displacement_m(
                    world,
                    SEED,
                    tick,
                    0.0,
                    DVec2::from(wrapped_m).as_vec2(),
                    &water.sea,
                );
                let at_m = calm_m - camera_m + displacement_m.as_vec2();
                let beside_the_boat = at_m.y.abs() > 1.5;
                if at_m.abs().max_element() > 0.5 * VIEW_M - 0.6 || !beside_the_boat {
                    continue;
                }
                moved_m = moved_m.max(displacement_m.length());
                let lit = |at_m| {
                    let mut around = picture.around(at_m, 0.02);
                    around.any(|[_, g, _]| g > sea + 0.15)
                };
                assert!(lit(at_m), "no dot at {at_m} from {camera_m}");
                dots += 1;
                clear += usize::from(!lit(at_m + 0.35));
            }
        }
        assert!(dots > 50, "{dots} dots at {camera_m}");
        assert!(moved_m > 0.2, "{moved_m} m at {camera_m}");
        // The wind's strokes cross some gaps.
        assert!(clear * 10 > dots * 9, "{clear} of {dots} at {camera_m}");
    }
}

#[test]
fn hatching_shows_the_ground_that_the_own_boat_can_touch() {
    const TIME: u64 = 18_000;
    let world = WorldGeometry::default();
    let camera_m = Vector::new(-8351.5, 1131.0);
    let depth_m = |place_m: Vector| {
        let place_m = camera_m + place_m;
        procedural_water_height_m(world, SEED, TIME as f64, place_m)
            - procedural_ground_elevation_m(world, SEED, TIME as f64, place_m)
    };
    let yellow = |[r, _, b]: [f32; 3]| r - b;
    for sinkage_m in [0.0, 0.4] {
        let mut boat = own_boat(camera_m + 100.0, Vector::ZERO);
        boat.sinkage_m = sinkage_m;
        let draft_m = dinghy_parameters().draft_m as f32 + sinkage_m;
        let picture = Picture::after(&[(camera_m, TIME * TICKS_PER_SECOND, &[boat])]);
        let (mut free, mut shoal) = (0, 0);
        for y in -22..=22 {
            for x in -22..=22 {
                let place_m = 0.25 * Vector::new(x as f32, y as f32);
                let depth_m = depth_m(place_m);
                if depth_m > draft_m + 0.1 {
                    let most = picture
                        .around(place_m, 0.02)
                        .map(yellow)
                        .fold(-1.0, f32::max);
                    assert!(most < -0.3, "{most} over {depth_m} m, drawing {draft_m} m");
                    free += 1;
                } else if (0.1..0.5 * draft_m).contains(&depth_m) {
                    // A line passes within half of their distance.
                    let most = picture
                        .around(place_m, 0.36)
                        .map(yellow)
                        .fold(-1.0, f32::max);
                    assert!(most > -0.1, "{most} over {depth_m} m, drawing {draft_m} m");
                    shoal += 1;
                }
            }
        }
        assert!(free > 50 && shoal > 50, "{free} free, {shoal} shoal");
    }
}

#[test]
fn no_water_shows_on_land_beside_a_lantern_at_night() {
    const TIME: u64 = 33_600;
    let world = WorldGeometry::default();
    let camera_m = Vector::new(-8347.0, 1130.0);
    let boat = [own_boat(camera_m, Vector::ZERO)];
    let tick = TIME * TICKS_PER_SECOND;
    // Only the dots, which drift, tell from the picture when the trial began.
    let [new, older] = [0, 4 * TICKS_PER_SECOND].map(|earlier| {
        Picture::after(&[(camera_m, tick - earlier, &boat), (camera_m, tick, &boat)])
    });
    let (mut land, mut sea) = (0, 0);
    for y in -22..=22 {
        for x in -22..=22 {
            let place_m = 0.25 * Vector::new(x as f32, y as f32);
            let at_m = camera_m + place_m;
            let depth_m = procedural_water_height_m(world, SEED, TIME as f64, at_m)
                - procedural_ground_elevation_m(world, SEED, TIME as f64, at_m);
            let pixels = new.around(place_m, 0.1).zip(older.around(place_m, 0.1));
            let changed = pixels
                .map(|([_, new, _], [_, older, _])| (new - older).abs())
                .fold(0.0, f32::max);
            if depth_m < -0.2 {
                assert!(changed < 0.01, "{changed} on land at {place_m}");
                land += 1;
            } else if depth_m > 0.2 && changed > 0.05 {
                sea += 1;
            }
        }
    }
    assert!(land > 50 && sea > 50, "{land} on land, {sea} at sea");
}
