use super::*;
use browser::BoatScene;

fn probe_shadows(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: wgpu::CommandEncoder,
    map_view: &wgpu::TextureView,
    frame_buffer: &wgpu::Buffer,
    normal: [f32; 3],
    points: &[[f32; 4]],
) -> Vec<u8> {
    probe(
        device,
        queue,
        encoder,
        &[
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(map_view),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: frame_buffer.as_entire_binding(),
            },
        ],
        &format!(
            "boat_shadow_receiver_normal = vec3<f32>({:?}, {:?}, {:?});
    return boat_shadow_transmittance(probe.xyz, u32(probe.w));",
            normal[0], normal[1], normal[2]
        ),
        points,
    )
}

// One value per point of `points`, which `body` returns from `probe`, the
// point, with the boat-shadow bindings `bindings` bound.
fn probe(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    bindings: &[wgpu::BindGroupEntry],
    body: &str,
    points: &[[f32; 4]],
) -> Vec<u8> {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("boat shadow probes"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{}\n{}",
                include_str!("../../../crates/browser/src/shader/components/boat-shadows.wgsl"),
                r#"
@group(1) @binding(0) var<storage, read> probes: array<vec4<f32>>;
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
fn probe_value(probe: vec4<f32>) -> f32 {
    BODY
}
@fragment fn fragment(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(vec3<f32>(probe_value(probes[u32(p.x)])), 1.0);
}
"#
            )
            .replace("BODY", body)
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shadow visibility probes"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            targets: &[Some(wgpu::TextureFormat::Rgba8UnormSrgb.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let frame = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: bindings,
    });
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(points),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let input = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    let output = capture_texture(device, points.len() as u32, 1);
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &output.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &frame, &[]);
        pass.set_bind_group(1, &input, &[]);
        pass.draw(0..3, 0..1);
    }
    read_texture(device, queue, encoder, &output).unwrap()
}

fn boat(position: Vector) -> BoatScene {
    let mut scene = boat_scene(
        dinghy_parameters(),
        BoatMotion {
            position_m: PhysicsVector::new(f64::from(position.x), f64::from(position.y)),
            velocity_m_s: PhysicsVector::ZERO,
            angle_rad: 0.0,
            angular_velocity_rad_s: 0.0,
            sail_angle_rad: 0.6,
            sail_angular_velocity_rad_s: 0.0,
            rudder_angle_rad: 0.0,
            rudder_angular_velocity_rad_s: 0.0,
        },
    );
    scene.apparent_wind_velocity_m_s = Vector::new(0.0, 8.0);
    scene
}

// The scene bindings boat sprites take.
pub(super) fn sprite_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let mut entries = vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        ADAPTING_FIELD_LAYOUT_ENTRY,
    ];
    entries.extend(browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES);
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}

#[test]
fn mast_casts_a_shadow_beyond_the_caster_far_plane() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let layout = sprite_layout(&device);
    let blank = transparent_png();
    let mut sprites = BoatSprites::with_images(
        &device,
        &queue,
        &layout,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [&blank, &blank, browser::BOAT_IMAGES[2], &blank, &blank],
        false,
    )
    .unwrap();
    let scene = boat(Vector::new(-14900.0, -5330.0));
    let world = WorldGeometry::default();
    let camera = Vector::new(-14900.0, -5330.0);
    let conditions = world_celestial_conditions(world, 37.0, camera);
    let sun = rapier2d_f64::glamx::Vec3::from_array(
        game::celestial_directions_at_height(world, celestial_orbit(conditions), conditions, 0.0).0,
    );
    let pose = browser::drawn_boat_pose(world, 0x5eed, 37.0, camera, 0.0, None, 0.01);
    let mast = scene.sail_m[0] - camera;
    let caster = rapier2d_f64::glamx::Vec3::new(mast.x, mast.y, pose.sheer_m + 2.0);
    let receiver = caster - sun * 40.0;
    let mut encoder = device.create_command_encoder(&Default::default());
    sprites.prepare_shadows(
        &device,
        &queue,
        &mut encoder,
        std::slice::from_ref(&scene),
        &[ClothMotion::new(&scene).pose()],
        world,
        0x5eed,
        camera,
        (960, 600),
        12.0,
        browser::DroneCamera::PRODUCTION_HEIGHT_M,
        0.01,
        37.0,
        false,
    );
    let rgba = probe_shadows(
        &device,
        &queue,
        encoder,
        &sprites.shadows.view,
        &sprites.shadows.uniforms,
        [1.0, 0.0, 0.0],
        &[
            receiver.extend(0.0).to_array(),
            (receiver + rapier2d_f64::glamx::Vec3::Y * 0.5)
                .extend(0.0)
                .to_array(),
        ],
    );
    assert!(rgba[0] < 50, "mast ray remained lit: {rgba:?}");
    assert_eq!(
        rgba[4], 255,
        "empty texels shadowed a receiver beyond far depth"
    );

    let receiver = rapier2d_f64::glamx::Vec3::new(mast.x + 0.043, mast.y, pose.sheer_m + 0.8);
    let mut caster_boat = scene.clone();
    let cloth = ClothMotion::new(&caster_boat).pose();
    let sail = browser::sail_mesh_with_cloth(&caster_boat, 37.0, cloth);
    let face = sail
        .as_chunks::<3>()
        .0
        .iter()
        .find(|face| {
            face.iter().all(|v| v.height_m > 2.5 && v.height_m < 4.0)
                && (face[0].position_m - face[1].position_m).length() > 0.01
                && (face[1].position_m - face[2].position_m).length() > 0.01
        })
        .unwrap();
    let caster = face
        .iter()
        .map(|v| {
            rapier2d_f64::glamx::Vec3::new(
                v.position_m.x - camera.x,
                v.position_m.y - camera.y,
                pose.sheer_m + v.height_m,
            )
        })
        .sum::<rapier2d_f64::glamx::Vec3>()
        / 3.0;
    let target = receiver + sun * ((caster.z - receiver.z) / sun.z);
    let shift = (target - caster).truncate();
    for point in caster_boat
        .hull_m
        .iter_mut()
        .chain(caster_boat.sail_m.iter_mut())
        .chain(caster_boat.rudder_m.iter_mut())
    {
        *point += shift;
    }
    caster_boat.tiller_end_m += shift;
    let mut cloth_caster = BoatSprites::with_images(
        &device,
        &queue,
        &layout,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [&blank, browser::BOAT_IMAGES[1], &blank, &blank, &blank],
        false,
    )
    .unwrap();
    let mut encoder = device.create_command_encoder(&Default::default());
    cloth_caster.prepare_shadows(
        &device,
        &queue,
        &mut encoder,
        std::slice::from_ref(&caster_boat),
        &[cloth],
        world,
        0x5eed,
        camera,
        (960, 600),
        12.0,
        browser::DroneCamera::PRODUCTION_HEIGHT_M,
        0.01,
        37.0,
        false,
    );
    let rgba = probe_shadows(
        &device,
        &queue,
        encoder,
        &cloth_caster.shadows.view,
        &cloth_caster.shadows.uniforms,
        [1.0, 0.0, 0.0],
        &[receiver.extend(0.0).to_array()],
    );
    assert!(
        rgba[0] < 50,
        "the other boat's sail failed to shadow the mast receiver: {rgba:?}"
    );
}

// Linear light from the Sun's coverage map of one boat at rest, read by
// `read` at each of `points`: offsets in texels from where the Sun's beam
// passes the hull's sheer amidships, the hull lying along x. `read` returns
// the share of light from `uv` and `m`, a texel's width in metres. A
// `smeared` read takes the anisotropic sampler. The flag reports whether
// the adapter supports anisotropic filtering.
fn probe_sun_coverage(read: &str, smeared: bool, points: &[[f32; 4]]) -> (Vec<f32>, bool) {
    let (adapter, device, queue) =
        pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let blank = transparent_png();
    let mut sprites = BoatSprites::with_images(
        &device,
        &queue,
        &sprite_layout(&device),
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [browser::BOAT_IMAGES[0], &blank, &blank, &blank, &blank],
        false,
    )
    .unwrap();
    let world = WorldGeometry::default();
    let camera = Vector::new(-14900.0, -5330.0);
    let time_seconds = 37.0;
    let conditions = world_celestial_conditions(world, time_seconds, camera);
    let sun =
        game::celestial_directions_at_height(world, celestial_orbit(conditions), conditions, 0.0).0;
    assert!(sun[2] > 0.5, "the Sun stands too low: {sun:?}");
    let pose = browser::drawn_boat_pose(world, 0x5eed, time_seconds, camera, 0.0, None, 0.01);
    let scene = boat(camera);
    let mut encoder = device.create_command_encoder(&Default::default());
    sprites.prepare_shadows(
        &device,
        &queue,
        &mut encoder,
        std::slice::from_ref(&scene),
        &[ClothMotion::new(&scene).pose()],
        world,
        0x5eed,
        camera,
        (960, 600),
        12.0,
        browser::DroneCamera::PRODUCTION_HEIGHT_M,
        0.01,
        time_seconds,
        false,
    );
    let centre = scene.hull_m.iter().sum::<Vector>() / scene.hull_m.len() as f32 - camera;
    let [_, frame, map, sampler, smear_sampler, ..] = sprites.shadows.scene_entries();
    let rgba = probe(
        &device,
        &queue,
        encoder,
        &[frame, map, if smeared { smear_sampler } else { sampler }],
        &format!(
            "let sun = vec3<f32>({:?}, {:?}, {:?});
    let texels = f32(textureDimensions(boat_sun_coverage_map).x);
    let uv = boat_sun_coverage_uv(vec3<f32>({:?}, {:?}, {:?}), sun) + probe.xy / texels;
    let m = 1.0 / (boat_shadow_frame.coverage.z * texels);
    {read}",
            sun[0], sun[1], sun[2], centre.x, centre.y, pose.sheer_m
        ),
        points,
    );
    let light = rgba
        .chunks(4)
        .map(|pixel| {
            let srgb = f32::from(pixel[0]) / 255.0;
            if srgb <= 0.040_45 {
                srgb / 12.92
            } else {
                ((srgb + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    let anisotropic = adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING);
    (light, anisotropic)
}

/// Read at a spread σ of 3 texels, a straight edge of the Sun's coverage map
/// widens to about 2σ between 16% and 84% of its light. The tent mips and
/// the blend between the levels that bracket σ² match its variance, but
/// blending makes the profile peakier than a normal one: a model of the
/// filter chain on a texel lattice puts the width at about 0.80 to 0.93 of
/// 2σ over every edge phase. The test accepts 0.76 to 1.01 as margin.
#[test]
fn coverage_map_spreads_an_edge_by_the_requested_sigma() {
    // Three lines across the hull, about where the Sun's beam passes its
    // sheer amidships, at σ = 3 texels.
    let sigma = 3.0;
    let offsets: Vec<f32> = (-384..=384).map(|step| step as f32 * 0.125).collect();
    let lines = [-8.0, 0.0, 8.0];
    let points: Vec<[f32; 4]> = lines
        .iter()
        .flat_map(|&along| offsets.iter().map(move |&across| [along, across, 0.0, 0.0]))
        .collect();
    let (light, _) = probe_sun_coverage(
        &format!("return boat_sun_coverage(uv, {sigma:?} * m);"),
        false,
        &points,
    );
    let profiles: Vec<&[f32]> = light.chunks(offsets.len()).collect();
    // Where `profile` first crosses `level` from its darkest point, outward
    // along `step`.
    let crossing = |profile: &[f32], step: isize, level: f32| -> f32 {
        let mut index = (0..profile.len())
            .min_by(|&a, &b| profile[a].total_cmp(&profile[b]))
            .unwrap();
        loop {
            let next = index.checked_add_signed(step).unwrap();
            if (profile[index] - level) * (profile[next] - level) <= 0.0 {
                let share = (level - profile[index]) / (profile[next] - profile[index]);
                return offsets[index] + share * (offsets[next] - offsets[index]);
            }
            index = next;
        }
    };
    for profile in &profiles {
        assert!(
            profile.iter().cloned().fold(1.0, f32::min) < 0.05
                && profile[0] > 0.99
                && profile[profile.len() - 1] > 0.99,
            "a line does not cross the hull's shadow: {profile:?}"
        );
    }
    // Each edge runs at a slope to the lines' normal, which widens its profile
    // along them by the secant of that slope. The hull's silhouette may be
    // soft itself, which only widens a profile further, so the sharper edge
    // measures the read.
    let width = [-1, 1]
        .map(|step| {
            let slope = (crossing(profiles[2], step, 0.5) - crossing(profiles[0], step, 0.5))
                / (lines[2] - lines[0]);
            (crossing(profiles[1], step, 0.84) - crossing(profiles[1], step, 0.16)).abs()
                / (1.0 + slope * slope).sqrt()
        })
        .into_iter()
        .fold(f32::INFINITY, f32::min);
    assert!(
        (0.76..=1.01).contains(&(width / (2.0 * sigma))),
        "the edge widens to {width:.2} texels between 16% and 84%, for σ = {sigma} texels",
    );
}

#[test]
fn coverage_map_spreads_the_shadow_along_the_beam() {
    // Integrate the footprint in two dimensions so a rotating filter can move
    // darkness between slices without appearing to gain or lose it.
    let points: Vec<[f32; 4]> = (-42..=42)
        .flat_map(|x| (-42..=42).map(move |y| [x as f32 * 1.75, y as f32 * 1.75, 0.0, 0.0]))
        .collect();
    let moments = |light: Vec<f32>| {
        let samples = points
            .iter()
            .zip(light)
            .map(|(p, light)| (Vector::new(p[0], p[1]), 1.0 - light));
        let (sum, first, second) = samples.fold(
            (0.0, Vector::ZERO, Vector::ZERO),
            |(sum, first, second), (p, dark)| (sum + dark, first + p * dark, second + p * p * dark),
        );
        let center = first / sum;
        (sum, center, second / sum - center * center)
    };
    let (sharp, anisotropic) =
        probe_sun_coverage("return boat_sun_coverage(uv, 0.0);", false, &points);
    let (sharp_sum, sharp_center, sharp_variance) = moments(sharp);
    let measure = |direction: Vector, spread: f32| {
        let (light, _) = probe_sun_coverage(
            &format!(
                "return boat_sun_coverage_smeared(uv, vec2<f32>({:?}, {:?}), {spread:?} * m, 1.0 * m);",
                direction.x, direction.y
            ),
            true,
            &points,
        );
        let (sum, center, variance) = moments(light);
        assert!(
            (sum / sharp_sum - 1.0).abs() < 0.02,
            "the shadow holds {sharp_sum:.1} darkness, {sum:.1} once smeared"
        );
        assert!(
            center.distance(sharp_center) < 1.0,
            "the shadow moves from {sharp_center} to {center} when smeared"
        );
        variance - sharp_variance
    };
    if anisotropic {
        // The hardware chooses the kernel, so compare the effect of rotating
        // and doubling the footprint without assuming a particular variance.
        let narrow = measure(Vector::Y, 6.0);
        let wide = measure(Vector::Y, 12.0);
        let rotated = measure(Vector::X, 12.0);
        assert!(
            narrow.y > 0.0 && wide.y > 2.0 * narrow.y,
            "more spread should broaden the shadow from {narrow} to {wide}"
        );
        assert!(
            wide.y > 2.0 * wide.x && rotated.x > 2.0 * rotated.y && rotated.x > 0.0,
            "rotating the beam should rotate the shadow spread from {wide} to {rotated}"
        );
    } else {
        let spread = measure(Vector::Y, 3.0);
        assert!(
            spread.x > 0.0 && spread.y > 0.0,
            "isotropic sampling should broaden both axes, got {spread}"
        );
    }
}

#[test]
fn shadow_filter_compares_each_tap_on_the_receiver_plane() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 16,
            height: 16,
            depth_or_array_layers: 6,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(r#"
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
@fragment fn fragment(@builtin(position) p: vec4<f32>) -> @builtin(frag_depth) f32 {
    let xy = (p.xy / 16.0 - 0.5) * vec2<f32>(2.0, -2.0);
    // Stands in for the shadow pass's constant depth bias, which frag_depth bypasses.
    return select(0.45 + 0.2 * xy.x + 0.1 * xy.y + 1.0e-6, 0.1, p.x >= 4.0 && p.x < 8.0 && p.y >= 4.0 && p.y < 8.0);
}
"#.into()) });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            targets: &[],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    array_layer_count: Some(1),
                    ..Default::default()
                }),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    let mut frame = browser::BoatShadowUniforms::zeroed();
    frame.matrices[0] = rapier2d_f64::glamx::Mat4::IDENTITY.to_cols_array_2d();
    frame.active[0] = 1.0;
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&frame),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let points = [
        [0.3, -0.3, 0.48, 0.0],
        [0.37, -0.23, 0.501, 0.0],
        [-0.25, 0.25, 0.425, 0.0],
    ];
    let rgba = probe_shadows(
        &device,
        &queue,
        encoder,
        &texture.create_view(&Default::default()),
        &uniform,
        [-0.2, -0.1, 1.0],
        &points,
    );
    assert_eq!(
        rgba[0], 255,
        "sloping receiver shadowed itself at the first fractional texel"
    );
    assert_eq!(
        rgba[4], 255,
        "sloping receiver shadowed itself at the second fractional texel"
    );
    assert_eq!(
        rgba[8], 0,
        "receiver-plane correction erased the raised caster's shadow"
    );
}

/// The scene shader's flash light at each probe's receiver, at sea-level
/// offset x, y from the camera and height z, with its mirrored ray pointing
/// straight up for w > 0 and straight down otherwise.
fn probe_lightning_glow(source: [f32; 4], probes: &[[f32; 4]]) -> Vec<[f32; 2]> {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("lightning glow probes"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{}\n{}",
                browser::production_scene_shader_source(),
                r#"
@group(1) @binding(0) var<storage, read> lightning_probes: array<vec4<f32>>;
@vertex fn lightning_probe_vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
@fragment fn lightning_probe_fragment(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let probe = lightning_probes[u32(p.x)];
    var receiver: CelestialReceiverLight;
    receiver.position_m = probe.xy;
    receiver.height_m = probe.z;
    return vec4<f32>(lightning_glow(receiver, vec3<f32>(0.0, 0.0, sign(probe.w))), 0.0, 1.0);
}
"#
            )
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("lightning glow probes"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("lightning_probe_vertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("lightning_probe_fragment"),
            targets: &[Some(wgpu::TextureFormat::Rgba32Float.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let mut uniforms = SceneUniforms::zeroed();
    uniforms.world_size_m = [1.0e7; 2];
    uniforms.inverse_world_size_m = [1.0e-7; 2];
    uniforms.lightning_sources[0] = source;
    let scene = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&uniforms),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(probes),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let bind_groups: Vec<_> = [scene, input]
        .iter()
        .enumerate()
        .map(|(group, buffer)| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(group as u32),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        })
        .collect();
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: probes.len() as u32,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &output.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        for (group, bind_group) in bind_groups.iter().enumerate() {
            pass.set_bind_group(group as u32, bind_group, &[]);
        }
        pass.draw(0..3, 0..1);
    }
    let texels = read_texture(&device, &queue, encoder, &output).unwrap();
    bytemuck::cast_slice::<u8, [f32; 4]>(&texels)
        .iter()
        .map(|texel| [texel[0], texel[1]])
        .collect()
}

/// The light on level sea at `offset_m` from a flash at 6 km, whose light
/// diffuses through its cloud and leaves the base at `base_m` as a diffuse
/// glow of D / (D² + r²)^(3/2) at a depth D, summed over the whole base.
fn diffused_base_light(intensity: f64, base_m: f64, offset_m: f64) -> f64 {
    let depth_m = 6_000.0 - base_m;
    let (rings, spokes) = (600, 128);
    let mut light = 0.0;
    for ring in 0..rings {
        let zenith = (f64::from(ring) + 0.5) / f64::from(rings) * std::f64::consts::FRAC_PI_2;
        let radius_m = base_m * zenith.tan();
        // The cosine-weighted share of the sky each step covers.
        let share = 2.0 * zenith.sin() * zenith.cos() * std::f64::consts::FRAC_PI_2
            / f64::from(rings * spokes);
        for spoke in 0..spokes {
            let azimuth = (f64::from(spoke) + 0.5) / f64::from(spokes) * std::f64::consts::TAU;
            let from_centre = offset_m * offset_m
                + radius_m * radius_m
                + 2.0 * offset_m * radius_m * azimuth.cos();
            light += share * intensity * depth_m / (depth_m * depth_m + from_centre).powf(1.5);
        }
    }
    light
}

#[test]
fn flash_glow_sends_half_the_flash_down_from_a_diffusely_glowing_base() {
    let intensity = 1000.0;
    // At any distance the sea takes about what the diffusely glowing base
    // sends it, from the median base and the highest.
    for (base_m, tolerance) in [(264.0, 0.08), (691.0, 0.16)] {
        let offsets = [0.0, 2_000.0, 5_000.0, 9_000.0, 12_000.0, 15_000.0];
        let light = probe_lightning_glow(
            [0.0, 0.0, base_m, intensity],
            &offsets.map(|offset_m| [offset_m, 0.0, 0.0, -1.0]),
        );
        let shares: Vec<_> = offsets
            .into_iter()
            .zip(light)
            .map(|(offset_m, light)| {
                f64::from(light[0])
                    / diffused_base_light(intensity.into(), base_m.into(), offset_m.into())
            })
            .collect();
        assert!(
            shares.iter().all(|share| (share - 1.0).abs() < tolerance),
            "{shares:?} of the diffused light at {offsets:?} m under a base at {base_m} m"
        );
    }
    // Level sea under a disc takes the flash's light in its solid angle, half
    // of all the light for an endless one.
    let radii: Vec<f32> = (0..=4000).map(|i| 25.0 * i as f32).collect();
    let probes: Vec<_> = radii.iter().map(|&r| [0.0, r, 0.0, -1.0]).collect();
    let light = probe_lightning_glow([0.0, 0.0, 2_000.0, intensity], &probes);
    let downward: f32 = light
        .windows(2)
        .zip(radii.windows(2))
        .map(|(e, r)| std::f32::consts::PI * (e[0][0] * r[0] + e[1][0] * r[1]) * (r[1] - r[0]))
        .sum();
    let below = std::f32::consts::TAU * intensity * (1.0 - 6_000.0 / 6_000.0_f32.hypot(100_000.0));
    assert!(
        (downward / below - 1.0).abs() < 0.01,
        "{downward} of {below}"
    );
    // Just beneath the base, inside the cloud and under fog, the glow fills
    // the view, so a level surface takes the light the mirrored view of it
    // carries, also far from the flash.
    for (base_m, height_m) in [
        (2_000.0, 1_999.0),
        (2_000.0, 2_000.0),
        (2_000.0, 2_300.0),
        (0.0, 0.0),
    ] {
        let glows = probe_lightning_glow(
            [0.0, 0.0, base_m, intensity],
            &[0.0, 9_000.0].map(|offset_m| [offset_m, 0.0, height_m, 1.0]),
        );
        for glow in glows {
            assert!(
                glow[0] > 0.0 && (glow[1] / glow[0] - 1.0).abs() < 0.01,
                "{height_m} m under a base at {base_m} m: {glow:?}"
            );
        }
    }
}
