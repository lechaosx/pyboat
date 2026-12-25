use super::*;
use browser::{BoatScene, ClothPose};
use wgpu::util::DeviceExt;

const SIZE: (u32, u32) = (512, 512);
const VIEW_M: f32 = 9.0;
// A day on which no deck overcasts the origin, so the light keeps the
// sprites' colours bright.
const WORLD_TIME_SECONDS: f64 = 12.0 * 86_400.0 + 0.3;
// A night with a nearly full Moon high in a sky as clear.
const MOONLIT_TIME_SECONDS: f64 = 462_600.3;

struct Fixture {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    scene: wgpu::BindGroup,
    size: (u32, u32),
    view_m: f32,
    world_time_seconds: f64,
    light_every_pixel: bool,
    /// The height that the drawn sea wrote.
    surface_height: wgpu::Color,
}

impl Fixture {
    fn new() -> Self {
        Self::at(SIZE, VIEW_M)
    }

    fn at(size: (u32, u32), view_m: f32) -> Self {
        Self::lit(size, view_m, WORLD_TIME_SECONDS, 1.0)
    }

    /// The view at `world_time_seconds`, seen by an eye adapted to `eye_light`
    /// in scene light.
    fn lit(size: (u32, u32), view_m: f32, world_time_seconds: f64, eye_light: f32) -> Self {
        let (_, device, queue) =
            pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
        let uniform_layout = uniform_layout(&device, "boat fixture uniforms");
        let fields = CaptureFields::new(
            &device,
            &uniform_layout,
            &uniform_layout,
            browser::occluder_field_shader_source(),
            &[],
            browser::landform_horizon_shader_source(),
            &[],
            browser::baked_surface_shader_source(),
            &[],
            baked_surface_sizes((32, 32), 1 << 20),
            &[],
        );
        let options = Options {
            width: size.0,
            height: size.1,
            view_height_m: view_m,
            world_time_seconds,
            ..default_options()
        };
        let weather = game::procedural_weather(
            WorldGeometry::default(),
            options.seed,
            (world_time_seconds * TICKS_PER_SECOND as f64) as u64,
            Vector::ZERO,
        );
        assert!(
            weather.upper_cloudiness < 0.1,
            "a deck overcasts the boat fixtures' origin: upper cloudiness {}",
            weather.upper_cloudiness
        );
        let mut uniforms = scene_uniforms(
            &options,
            &capture_terrain_cache_frame(&options, &mut TerrainCache::default()).unwrap(),
            &BakedSurfaceFrame::direct(),
        )
        .unwrap();
        uniforms.exposure_and_output[0] = 0.0;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let adaptation_field =
            AdaptingField::new(&device, &uniform_layout, browser::VISION_COLOR_FORMAT);
        let terrain = TerrainDepth::new(&device, size);
        let bed_light =
            browser::BedLightMap::new(&device, &fields.bed_light, size, browser::Caustics::Off);
        let wave_tiles = WaveTiles::new(&device, &uniform_layout);
        let wave_tile_uniforms = capture_wave_tile_uniforms(&options).unwrap();
        wave_tiles.write(&queue, &wave_tile_uniforms);
        let bindings = fields.bindings(
            &device,
            &buffer,
            &capture_open_water(&device, &queue, &options).unwrap(),
            &adaptation_field,
            &terrain,
            &bed_light,
            None,
            &wave_tiles,
        );
        let uniform_group = bind_group(&device, &uniform_layout, &buffer, "boat fixture uniforms");
        let mut encoder = device.create_command_encoder(&Default::default());
        adaptation_field.encode_uniform(&mut encoder, eye_light, [1.0; 3]);
        fields.encode(
            &mut encoder,
            &uniform_group,
            &bindings,
            &uniform_group,
            None,
            &capture_field_grids(&options).unwrap(),
            (&wave_tiles, &wave_tile_uniforms),
            None,
        );
        queue.submit([encoder.finish()]);
        let layout = fields.scene_layout;
        let scene = bindings.scene;
        Self {
            device,
            queue,
            layout,
            scene,
            size,
            view_m,
            world_time_seconds,
            light_every_pixel: false,
            surface_height: SURFACE_HEIGHT_CLEAR,
        }
    }

    fn render(&self, scenes: &[BoatScene], images: [&[u8]; 5], name: &str) -> Vec<u8> {
        let size = self.size;
        let view_m = self.view_m;
        let mut sprites = BoatSprites::with_images(
            &self.device,
            &self.queue,
            &self.layout,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            images,
            self.light_every_pixel,
        )
        .unwrap();
        let output = capture_texture(&self.device, size.0, size.1);
        let output_view = output.create_view(&Default::default());
        let surface = surface_height_texture(&self.device, size).create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (view, clear) in [
            (
                &output_view,
                wgpu::Color {
                    r: 0.02,
                    g: 0.05,
                    b: 0.1,
                    a: 0.0,
                },
            ),
            (&surface, self.surface_height),
        ] {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        let cloth: Vec<ClothPose> = scenes
            .iter()
            .map(|scene| ClothMotion::new(scene).pose())
            .collect();
        sprites.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            Some(&output_view),
            size,
            &self.scene,
            &surface,
            scenes,
            &cloth,
            WorldGeometry::default(),
            0x5eed,
            Vector::ZERO,
            view_m,
            DroneCamera::PRODUCTION_HEIGHT_M,
            view_m / size.1 as f32,
            self.world_time_seconds,
        );
        let rgba = read_texture(&self.device, &self.queue, encoder, &output).unwrap();
        if let Ok(dir) = env::var("PYBOAT_BOAT_DEPTH_ARTIFACTS") {
            fs::create_dir_all(&dir).unwrap();
            let mut opaque = rgba.clone();
            for pixel in opaque.as_chunks_mut::<4>().0.iter_mut() {
                pixel[3] = 255;
            }
            write_png(
                &PathBuf::from(dir).join(format!("{name}.png")),
                size.0,
                size.1,
                &opaque,
            )
            .unwrap();
        }
        rgba
    }
}

fn scene(id: u64, heading: f64, damaged: bool) -> BoatScene {
    let mut scene = boat_scene(
        dinghy_parameters(),
        BoatMotion {
            position_m: PhysicsVector::ZERO,
            velocity_m_s: PhysicsVector::ZERO,
            angle_rad: heading,
            angular_velocity_rad_s: 0.0,
            sail_angle_rad: 0.75,
            sail_angular_velocity_rad_s: 0.0,
            rudder_angle_rad: 0.0,
            rudder_angular_velocity_rad_s: 0.0,
        },
    );
    scene.id = Some(id.to_string());
    scene.recently_damaged = damaged;
    scene.apparent_wind_velocity_m_s = Vector::new(4.0, 7.0);
    scene
}

#[test]
fn overlapping_boats_have_the_same_visible_surfaces_in_either_submission_order() {
    let fixture = Fixture::new();
    let a = scene(1, 0.0, false);
    let b = scene(2, 1.15, true);
    let forward = fixture.render(&[a.clone(), b.clone()], browser::BOAT_IMAGES, "forward");
    let reverse = fixture.render(&[b, a], browser::BOAT_IMAGES, "reverse");
    let changed = forward
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reverse.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(changed, 0, "submission order changes {changed} pixels");
}

#[test]
fn light_at_a_boats_corners_matches_the_light_in_every_pixel() {
    // Each eye is adapted to its light, or the moonlit boat would be black.
    for (name, time_seconds, eye_light) in [
        ("sunlit", WORLD_TIME_SECONDS, 1.0),
        ("moonlit", MOONLIT_TIME_SECONDS, 4e-7),
    ] {
        let mut fixture = Fixture::lit(SIZE, VIEW_M, time_seconds, eye_light);
        let boats = [scene(1, 0.4, false)];
        let corners = fixture.render(&boats, browser::BOAT_IMAGES, &format!("{name}-corners"));
        fixture.light_every_pixel = true;
        let pixels = fixture.render(&boats, browser::BOAT_IMAGES, &format!("{name}-pixels"));
        let largest = corners
            .iter()
            .zip(&pixels)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(
            largest <= 2,
            "the light at the corners changes a {name} pixel by {largest} levels"
        );
    }
}

fn cloth_image(alpha: u8) -> Vec<u8> {
    cloth_image_with(|_| alpha)
}

/// Cloth whose opacity follows the share of the way along the boom.
fn cloth_image_with(alpha: impl Fn(f32) -> u8) -> Vec<u8> {
    let mut rgba = vec![0; 1024 * 1536 * 4];
    for y in 985..1405 {
        for x in 48..474 {
            rgba[(y * 1024 + x) * 4..(y * 1024 + x) * 4 + 4].copy_from_slice(&[
                30,
                220,
                70,
                alpha((x - 48) as f32 / 426.0),
            ]);
        }
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 1024, 1536);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    png
}

#[test]
fn the_higher_sail_wins_when_the_same_boats_exchange_rig_heights() {
    let fixture = Fixture::new();
    let blank = transparent_png();
    let cloth = cloth_image(255);
    let images = [blank.as_slice(), cloth.as_slice(), &blank, &blank, &blank];
    for (near_id, far_id) in [(1, 2), (2, 1)] {
        let mut near = scene(near_id, 0.0, false);
        near.sail_luff_m = 5.0;
        let mut far = scene(far_id, 0.0, false);
        far.wreck = true;
        far.sail_luff_m = 0.5;
        let near_only = fixture.render(
            std::slice::from_ref(&near),
            images,
            &format!("near-{near_id}"),
        );
        let far_only = fixture.render(
            std::slice::from_ref(&far),
            images,
            &format!("far-{near_id}"),
        );
        let combined = fixture.render(&[near, far], images, &format!("heights-{near_id}"));
        let background = fixture.render(&[], images, "empty");
        let mut checked = 0;
        for (((near, far), combined), background) in near_only
            .as_chunks::<4>()
            .0
            .iter()
            .zip(far_only.as_chunks::<4>().0.iter())
            .zip(combined.as_chunks::<4>().0.iter())
            .zip(background.as_chunks::<4>().0.iter())
        {
            if near[3] == 255
                && far[3] == 255
                && near != far
                && near != background
                && far != background
            {
                assert_eq!(combined, near, "the lower sail hid the higher sail");
                checked += 1;
            }
        }
        assert!(
            checked > 100,
            "only {checked} overlapping sail pixels were exercised"
        );
    }
}

fn solid_image(rgba: [u8; 4]) -> Vec<u8> {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    png
}

#[test]
fn half_covered_rig_keeps_the_opaque_hull_behind_it() {
    let fixture = Fixture::at((1024, 1024), VIEW_M);
    let blank = transparent_png();
    // Relief can shade the retained hull samples differently from the rest
    // of the pixel. Black backing keeps the two samples' contribution fixed.
    let backing = solid_image([0, 0, 0, 255]);
    let planar_rig = |alpha| {
        let mut rgba = vec![0; 2172 * 724 * 4];
        // This strip covers the flat boom and leaves the mast's wood patch clear;
        // all covered samples must have the same incident light for this blend test.
        for y in 310..340 {
            for x in 28..2144 {
                rgba[(y * 2172 + x) * 4..(y * 2172 + x) * 4 + 4]
                    .copy_from_slice(&[30, 220, 70, alpha]);
            }
        }
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 2172, 724);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgba)
                .unwrap();
        }
        bytes
    };
    let opaque = planar_rig(255);
    let half = planar_rig(128);
    let boat = scene(1, 0.0, false);
    let images = |rig| {
        [
            backing.as_slice(),
            blank.as_slice(),
            rig,
            blank.as_slice(),
            blank.as_slice(),
        ]
    };
    let hull = fixture.render(std::slice::from_ref(&boat), images(&blank), "backing");
    let covered = fixture.render(std::slice::from_ref(&boat), images(&opaque), "opaque-rig");
    let blended = fixture.render(std::slice::from_ref(&boat), images(&half), "half-rig");
    let rig_only = fixture.render(
        &[boat],
        [&blank, &blank, &opaque, &blank, &blank],
        "rig-coverage",
    );
    let linear = |v: u8| {
        let x = f64::from(v) / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut checked = 0;
    for (((hull, covered), blended), rig) in hull
        .as_chunks::<4>()
        .0
        .iter()
        .zip(covered.as_chunks::<4>().0.iter())
        .zip(blended.as_chunks::<4>().0.iter())
        .zip(rig_only.as_chunks::<4>().0.iter())
    {
        if rig[3] == 255 && hull[3] == 255 {
            assert_eq!(blended[3], 255, "half coverage lost its opaque backing");
            for channel in 0..3 {
                let expected = (linear(hull[channel]) + linear(covered[channel])) * 0.5;
                assert!(
                    (linear(blended[channel]) - expected).abs() < 0.008,
                    "half coverage lost its backing: hull={hull:?}, opaque={covered:?}, half={blended:?}"
                );
            }
            checked += 1;
        }
    }
    assert!(
        checked > 100,
        "only {checked} rig-over-hull pixels were exercised"
    );
}

fn move_scene(scene: &mut BoatScene, offset: Vector) {
    scene.hull_m = scene.hull_m.map(|p| p + offset);
    scene.sail_m = scene.sail_m.map(|p| p + offset);
    scene.rudder_m = scene.rudder_m.map(|p| p + offset);
    scene.tiller_end_m += offset;
}

#[test]
fn nearby_boats_keep_rig_depth_order_while_rocking() {
    let fixture = Fixture::new();
    let mut a = scene(1, 0.3, false);
    let mut b = scene(2, -0.3, false);
    move_scene(&mut a, Vector::new(0.0, 1.05));
    move_scene(&mut b, Vector::new(0.0, -1.05));
    let sea = game::sea_components(
        WorldGeometry::default(),
        0x5eed,
        game::OceanWaveForcing {
            surface_wind_velocity_m_s: Vector::new(12.0, 6.0),
            open_water_m: f64::INFINITY,
            swell: game::Swell::NONE,
            water_depth_m: 100.0,
        },
    );
    a.sea = Some(sea);
    b.sea = Some(sea);
    let pose = browser::drawn_boat_pose(
        WorldGeometry::default(),
        0x5eed,
        WORLD_TIME_SECONDS,
        Vector::new(0.0, 1.05),
        0.3,
        a.sea.as_ref(),
        VIEW_M / SIZE.1 as f32,
    );
    assert!(
        pose.deck_slope.length() > 0.001,
        "the fixture must exercise boat tilt"
    );
    let forward = fixture.render(
        &[a.clone(), b.clone()],
        browser::BOAT_IMAGES,
        "nearby-tilted",
    );
    let reverse = fixture.render(&[b, a], browser::BOAT_IMAGES, "nearby-tilted-reversed");
    let changed = forward
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reverse.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        changed, 0,
        "tilted boat submission order changes {changed} pixels"
    );
}

#[test]
fn boat_coverage_survives_gameplay_and_wide_views() {
    for (size, view_m, name) in [
        ((1920, 1080), 240.0, "wide"),
        ((640, 360), 240.0, "wide"),
        ((640, 360), 15.0, "gameplay"),
    ] {
        let fixture = Fixture::at(size, view_m);
        let image = fixture.render(
            &[scene(1, 0.0, false)],
            browser::BOAT_IMAGES,
            &format!("{name}-{}", size.1),
        );
        assert!(image.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }
}

#[test]
fn bow_windsock_stays_above_the_rocking_deck() {
    let fixture = Fixture::at((768, 768), 6.0);
    let blank = transparent_png();
    let hull = solid_image([30, 220, 70, 255]);
    let mut rgba = vec![0; 1024 * 1536 * 4];
    for y in 1085..1339 {
        for x in 509..1018 {
            rgba[(y * 1024 + x) * 4..(y * 1024 + x) * 4 + 4].copy_from_slice(&[220, 30, 30, 255]);
        }
    }
    let mut sock = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut sock, 1024, 1536);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    let mut boat = scene(1, 0.3, false);
    boat.sea = Some(game::sea_components(
        WorldGeometry::default(),
        0x5eed,
        game::OceanWaveForcing {
            surface_wind_velocity_m_s: Vector::new(12.0, 6.0),
            open_water_m: f64::INFINITY,
            swell: game::Swell::NONE,
            water_depth_m: 100.0,
        },
    ));
    for (i, speed) in [0.0, 3.0, 8.0].into_iter().enumerate() {
        boat.apparent_wind_velocity_m_s = Vector::new(-speed, -speed * 0.3);
        boat.windsock = Some(browser::Windsock {
            anchor_m: boat.hull_m[0],
            apparent_wind_velocity_m_s: boat.apparent_wind_velocity_m_s,
        });
        let sock_only = fixture.render(
            std::slice::from_ref(&boat),
            [&blank, &sock, &blank, &blank, &blank],
            &format!("sock-only-{i}"),
        );
        let combined = fixture.render(
            std::slice::from_ref(&boat),
            [&hull, &sock, &blank, &blank, &blank],
            &format!("sock-deck-{i}"),
        );
        fixture.render(
            std::slice::from_ref(&boat),
            browser::BOAT_IMAGES,
            &format!("sock-art-{i}"),
        );
        let mut checked = 0;
        for (sock, combined) in sock_only
            .as_chunks::<4>()
            .0
            .iter()
            .zip(combined.as_chunks::<4>().0.iter())
        {
            if sock[3] == 255 {
                assert_eq!(sock, combined, "the deck occluded the raised windsock");
                checked += 1;
            }
        }
        assert!(
            checked > 100,
            "only {checked} windsock pixels were exercised"
        );
    }
}

#[test]
fn the_line_to_a_hooked_piece_is_whole_while_the_boat_leans_towards_it() {
    let mut fixture = Fixture::new();
    fixture.surface_height = wgpu::Color::TRANSPARENT;
    let mut boat = scene(1, 0.0, false);
    boat.heel = 0.35;
    boat.apparent_wind_velocity_m_s = Vector::ZERO;
    let without = fixture.render(std::slice::from_ref(&boat), browser::BOAT_IMAGES, "no-line");
    let piece_m = Vector::new(0.0, 3.0);
    boat.hooked_m = Some(piece_m);
    let with = fixture.render(&[boat], browser::BOAT_IMAGES, "line");

    let pixels_per_m = SIZE.1 as f32 / VIEW_M;
    let shows = |position_m: Vector| {
        let x = SIZE.0 as f32 / 2.0 + position_m.x * pixels_per_m;
        let y = SIZE.1 as f32 / 2.0 - position_m.y * pixels_per_m;
        let near = |middle: f32| middle as usize - 5..=middle as usize + 5;
        near(y).any(|y| {
            near(x).any(|x| {
                let at = (y * SIZE.0 as usize + x) * 4;
                with[at + 3] == 255 && with[at..at + 3] != without[at..at + 3]
            })
        })
    };
    for step in 0..=20 {
        // From outside the hull to the piece.
        let along = 0.4 + 0.6 * step as f32 / 20.0;
        assert!(shows(along * piece_m), "no line {along} of the way");
    }
}

#[test]
fn filtered_cloth_shows_its_hull_backing_instead_of_the_sea() {
    let fixture = Fixture::new();
    let blank = transparent_png();
    let hull = solid_image([220, 0, 0, 255]);
    let cloth = cloth_image(128);
    let opaque = cloth_image(255);
    let boat = scene(1, 0.0, false);
    let backing = fixture.render(
        std::slice::from_ref(&boat),
        [&hull, &blank, &blank, &blank, &blank],
        "solid-hull",
    );
    let coverage = fixture.render(
        std::slice::from_ref(&boat),
        [&blank, &opaque, &blank, &blank, &blank],
        "sail-coverage",
    );
    let combined = fixture.render(
        &[boat],
        [&hull, &cloth, &blank, &blank, &blank],
        "filtered-sail-backing",
    );
    let mut checked = 0;
    for ((backing, cloth), combined) in backing
        .as_chunks::<4>()
        .0
        .iter()
        .zip(coverage.as_chunks::<4>().0.iter())
        .zip(combined.as_chunks::<4>().0.iter())
    {
        if backing[3] == 255 && cloth[3] == 255 {
            assert_eq!(combined[3], 255, "the cloth punched a hole in the hull");
            assert!(
                combined[0] > 80,
                "the filtered cloth lost its red hull backing"
            );
            checked += 1;
        }
    }
    assert!(checked > 100);
}

#[test]
fn thin_cloth_shows_the_sail_below_it() {
    let fixture = Fixture::new();
    let blank = transparent_png();
    let cloth = cloth_image_with(|along| if along < 0.5 { 64 } else { 255 });
    let images = [&blank, cloth.as_slice(), &blank, &blank, &blank];
    let mut above = scene(1, 0.0, false);
    above.sail_luff_m = 5.0;
    let mut below = scene(2, 0.0, false);
    below.sail_luff_m = 0.5;
    // The dense half of the lower sail lies below the thin half of the upper.
    let half_boom_m = 0.5 * (below.sail_m[1] - below.sail_m[0]);
    move_scene(&mut below, -half_boom_m);
    let above_only = fixture.render(std::slice::from_ref(&above), images, "thin-above");
    let below_only = fixture.render(std::slice::from_ref(&below), images, "dense-below");
    let combined = fixture.render(&[above, below], images, "thin-over-dense");
    let mut checked = 0;
    for ((above, below), combined) in above_only
        .as_chunks::<4>()
        .0
        .iter()
        .zip(below_only.as_chunks::<4>().0)
        .zip(combined.as_chunks::<4>().0)
    {
        if (1..255).contains(&above[3]) && below[3] == 255 {
            assert_eq!(combined[3], 255, "the thin cloth hid the sail below it");
            checked += 1;
        }
    }
    assert!(
        checked > 100,
        "only {checked} pixels of thin cloth over a sail were exercised"
    );
}
