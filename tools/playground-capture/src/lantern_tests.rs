use super::*;

#[test]
fn lantern_illumination_obeys_candela_inverse_square_and_incidence() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Lantern photometry probes"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{}\n{}",
                include_str!(
                    "../../../crates/browser/src/shader/components/lantern-photometry.wgsl"
                ),
                r#"
@vertex fn lantern_probe_vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
@fragment fn lantern_probe(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let delta = array<vec3<f32>, 6>(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 2.0),
        vec3<f32>(0.0, 0.0, 3.0), normalize(vec3<f32>(1.0, 0.0, 1.0)), vec3<f32>(0.0, 0.0, -1.0),
        vec3<f32>(0.0, 0.0, 2.0))[u32(p.x)];
    let intensity = select(1.0, 2.0, u32(p.x) == 5u);
    let lux = lantern_irradiance_lux(delta, 0.01, intensity) * max(normalize(delta).z, 0.0);
    return vec4<f32>(vec3<f32>(0.25 * lux), 1.0);
}
"#
            )
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Lantern photometry probes"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("lantern_probe_vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("lantern_probe"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8UnormSrgb.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let output = capture_texture(&device, 6, 1);
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &output.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    let image = read_texture(&device, &queue, encoder, &output).unwrap();
    for (pixel, lux) in
        image
            .as_chunks::<4>()
            .0
            .iter()
            .zip([1.0_f32, 0.25, 1.0 / 9.0, 0.5_f32.sqrt(), 0.0, 0.5])
    {
        let expected = 0.25 * lux;
        let encoded = if expected <= 0.003_130_8 {
            12.92 * expected
        } else {
            1.055 * expected.powf(1.0 / 2.4) - 0.055
        };
        assert!(
            pixel[0].abs_diff((255.0 * encoded).round() as u8) <= 1,
            "{pixel:?}: expected {lux} lux"
        );
    }
}

#[test]
fn low_lantern_shadows_cover_caps_cage_seams_and_far_receivers() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let layout = boat_lighting_tests::sprite_layout(&device);

    let blank = transparent_png();
    let mut sprites = BoatSprites::with_images(
        &device,
        &queue,
        &layout,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [&blank; 5],
        false,
    )
    .unwrap();
    let mut options = default_options();
    options.world_time_seconds = 57600.0;
    let camera = Vector::new(-10490.0, 2810.0);
    let (scene, cloth) =
        capture_boat_scene(&options, WorldGeometry::default(), camera.x, camera.y, 0.0);
    let mut encoder = device.create_command_encoder(&Default::default());
    sprites.prepare_shadows(
        &device,
        &queue,
        &mut encoder,
        std::slice::from_ref(&scene),
        &[cloth],
        WorldGeometry::default(),
        0x5eed,
        camera,
        (960, 600),
        15.0,
        8.0,
        0.01,
        57600.0,
        true,
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Lantern cube probes"),
        source: wgpu::ShaderSource::Wgsl(format!("{}\n{}", browser::production_scene_shader_source(), r#"
@vertex fn lamp_probe_vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0,-1.0),vec2<f32>(3.0,-1.0),vec2<f32>(-1.0,3.0));
    return vec4<f32>(p[i],0.0,1.0);
}
@fragment fn lamp_probe(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let delta = array<vec3<f32>, 10>(vec3<f32>(0,0,100),vec3<f32>(0,0,-100),
        vec3<f32>(100,0,0),vec3<f32>(-100,0,0),vec3<f32>(0,100,0),vec3<f32>(0,-100,0),
        vec3<f32>(100,100,0),vec3<f32>(99,100,0),vec3<f32>(100,99,0),vec3<f32>(100,-100,0))[u32(p.x)];
    boat_shadow_receiver_normal = vec3<f32>(0.0);
    return vec4<f32>(vec3<f32>(lantern_boat_visibility(delta,vec3<f32>(0.0),0u)),1.0);
}
"#).into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Lantern cube probes"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("lamp_probe_vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("lamp_probe"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8UnormSrgb.into())],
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
        entries: &[
            sprites.shadows.scene_entries()[5].clone(),
            sprites.shadows.scene_entries()[6].clone(),
            sprites.shadows.scene_entries()[8].clone(),
        ],
    });
    let output = capture_texture(&device, 10, 1);
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &output.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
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
        pass.draw(0..3, 0..1);
    }
    let image = read_texture(&device, &queue, encoder, &output).unwrap();
    let visibility: Vec<_> = image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[0])
        .collect();
    assert_eq!(
        &visibility[..2],
        &[0, 0],
        "caps failed above/below, beyond caster far depth: {visibility:?}"
    );
    assert_eq!(
        &visibility[2..6],
        &[255; 4],
        "empty face texels shadowed far receivers: {visibility:?}"
    );
    assert!(
        visibility[6..].iter().all(|&v| v > 0 && v < 255),
        "thin cage bars must partially cover the finite emitter across face seams: {visibility:?}"
    );
}
