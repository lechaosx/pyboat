/// Boats enter the eye's local luminance by the share of samples they cover.
#[test]
fn luminance_coverage_matches_msaa_color_coverage() {
    use bytemuck::Zeroable;
    use wgpu::util::DeviceExt;
    let (_, device, queue) =
        pollster::block_on(super::hardware_device(wgpu::Features::empty())).unwrap();
    let size = (2, 2);
    let vision = browser::VisionPass::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    let targets = vision.targets(&device, size, size);
    let field = browser::AdaptingField::new(
        &device,
        &super::uniform_layout(&device, "coverage scene"),
        browser::VISION_COLOR_FORMAT,
    );
    let mut scene = super::SceneUniforms::zeroed();
    scene.camera_and_view_m = [0., 0., 15., 15.];
    scene.css_view_height_px = 2.;
    scene.exposure_and_output[1] = 1.;
    let uniform = |contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage: wgpu::BufferUsages::UNIFORM,
        })
    };
    let state = vision.state_bind_group(&device, &uniform(bytemuck::bytes_of(&scene)), &field.view);
    let texture = |format, size: (u32, u32), samples| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let formats = [
        browser::VISION_COLOR_FORMAT,
        browser::VISION_LUMINANCE_FORMAT,
    ];
    let [resolved_color, resolved_luminance] =
        formats.map(|format| texture(format, size, 1).create_view(&Default::default()));
    let [msaa_color, msaa_luminance] =
        formats.map(|format| texture(format, size, 4).create_view(&Default::default()));
    let window = uniform(bytemuck::cast_slice(&[1f32, 1., 0., 0., 0., 0., 2., 2.]));
    let boats = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &browser::boat_picture_layout(&device),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&resolved_color),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: window.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&resolved_luminance),
            },
        ],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("coverage seed"),
        source: wgpu::ShaderSource::Wgsl(r#"
      override SAMPLES: u32;
      @vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{let uv=vec2<f32>(f32((i<<1u)&2u),f32(i&2u));return vec4<f32>(uv*vec2<f32>(2.,-2.)+vec2<f32>(-1.,1.),0.,1.);}
      struct Out{@location(0) color:vec4<f32>,@location(1) auxiliary:vec4<f32>,@builtin(sample_mask) mask:u32};
      @fragment fn fragment()->Out{return Out(vec4<f32>(0.,0.,0.,1.),vec4<f32>(2000.,0.,0.,1.),SAMPLES);}
    "#.into()),
    });
    let mip = texture(browser::VISION_LUMINANCE_FORMAT, (1, 1), 1);
    let output = super::capture_texture(&device, size.0, size.1);
    let luminance = [0u32, 1, 15].map(|samples| {
        let seed = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                targets: &formats.map(|format| Some(format.into())),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[("SAMPLES", f64::from(samples))],
                    ..Default::default()
                },
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: 4,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        field.encode_uniform(&mut encoder, 1.0, [1.0; 3]);
        let attachment = |view, resolve_target, r| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r,
                        ..wgpu::Color::TRANSPARENT
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = |color_attachments: &[_]| {
            encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments,
                    ..Default::default()
                })
                .forget_lifetime()
        };
        drop(pass(&[
            attachment(&targets.color_view, None, 0.),
            attachment(&targets.luminance_view, None, 1000.),
        ]));
        let mut boat_pass = pass(&[
            attachment(&msaa_color, Some(&resolved_color), 0.),
            attachment(&msaa_luminance, Some(&resolved_luminance), 0.),
        ]);
        boat_pass.set_pipeline(&seed);
        boat_pass.draw(0..3, 0..1);
        drop(boat_pass);
        let output_view = super::vision_output_view(&output);
        vision.encode(
            &mut encoder,
            &state,
            &targets,
            Some(&boats),
            None,
            &output_view,
            true,
            None,
        );
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.blurred_luminance,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            mip.as_image_copy(),
            mip.size(),
        );
        let bytes = super::read_texture(&device, &queue, encoder, &mip).unwrap();
        let bits = u16::from_le_bytes([bytes[0], bytes[1]]);
        (1. + f32::from(bits & 1023) / 1024.) * 2f32.powi(i32::from(bits >> 10) - 15)
    });
    assert_eq!(
        luminance,
        [1000., 1250., 2000.],
        "world 1000, boat 2000 cd/m² at coverage 0, 1/4, 1"
    );
}

#[test]
fn visible_luminance_range_and_odd_pooling_phase() {
    use wgpu::util::DeviceExt;
    let (_, device, queue) =
        pollster::block_on(super::hardware_device(wgpu::Features::empty())).unwrap();
    let vision = browser::VisionPass::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    let uniform_layout = super::uniform_layout(&device, "range uniforms");
    let field = browser::AdaptingField::new(&device, &uniform_layout, browser::VISION_COLOR_FORMAT);
    let options = super::default_options();
    let cache = super::capture_terrain_cache_frame(&options, &mut browser::TerrainCache::default())
        .unwrap();
    let sizes = browser::baked_surface_sizes((8, 3), options.bake_memory_bytes);
    let bake = super::capture_baked_surface_frame(
        &options,
        1.,
        &mut browser::BakedSurface::new(sizes),
        false,
    )
    .unwrap();
    let uniforms = super::scene_uniforms(&options, &cache, &bake).unwrap();
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&uniforms),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let state = vision.state_bind_group(&device, &uniform, &field.view);
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&[9u32, 0, 0, 0]),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let mut shader = browser::production_scene_shader_source().to_owned();
    shader.push_str(r#"
      @group(1) @binding(0) var<uniform> probe:vec4<u32>;
      @vertex fn probe_vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{let uv=vec2<f32>(f32((i<<1u)&2u),f32(i&2u));return vec4<f32>(uv*vec2<f32>(2.,-2.)+vec2<f32>(-1.,1.),0.,1.);}
      struct ProbeOut{@location(0) color:vec4<f32>,@location(1) auxiliary:vec4<f32>};
      @fragment fn probe_fragment(@builtin(position) p:vec4<f32>)->ProbeOut {
        let values=array<f32,8>(0.,0.0000465,1.,32768.,65504.,100000000.,1600000000.,0.01);
        let index=u32(p.x)+u32(p.y)*probe.y;
        var y=values[index%8u];
        if probe.x<probe.y*probe.z {y=select(0.,1000.,index==probe.x);}
        let red=select(0.,4096.,index==probe.x);
        return ProbeOut(vec4<f32>(red,0.,0.,1.),vision_auxiliary(vec3<f32>(y/(117300./PI)),1.));
      }
    "#);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("actual physical Y packing"),
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("probe_vertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("probe_fragment"),
            targets: &[
                Some(wgpu::TextureFormat::Rgba16Float.into()),
                Some(wgpu::TextureFormat::Rg16Float.into()),
            ],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let param_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: params.as_entire_binding(),
        }],
    });
    let empty = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[],
    });
    let readback = |format| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let luminance_readback = readback(browser::VISION_LUMINANCE_FORMAT);
    let color_readback = readback(browser::VISION_COLOR_FORMAT);
    let decode = |b: &[u8]| {
        let f = |i| {
            let bits = u16::from_le_bytes([b[i], b[i + 1]]);
            let exp = (bits >> 10) & 31;
            assert_ne!(exp, 31, "half overflow");
            let m = bits & 1023;
            if exp == 0 {
                f32::from(m) * 2f32.powi(-24)
            } else {
                (1. + f32::from(m) / 1024.) * 2f32.powi(i32::from(exp) - 15)
            }
        };
        f(0) + 32768. * f(2)
    };
    let expected = [
        0.,
        0.0000465,
        1.,
        32768.,
        65504.,
        100000000.,
        1600000000.,
        0.01,
    ];
    for size in [(8u32, 1u32), (9, 3), (45, 1)] {
        let targets = vision.targets(&device, size, size);
        let output = super::capture_texture(&device, size.0, size.1);
        let output_view = super::vision_output_view(&output);
        let count = size.0 * size.1;
        for phase in 0u32..=count {
            queue.write_buffer(&params, 0, bytemuck::bytes_of(&[phase, size.0, size.1, 0]));
            let mut encoder = device.create_command_encoder(&Default::default());
            field.encode_uniform(&mut encoder, 1.0, [1.0; 3]);
            let a = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[a(&targets.color_view), a(&targets.luminance_view)],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &empty, &[]);
                pass.set_bind_group(1, &param_bind, &[]);
                pass.draw(0..3, 0..1);
            }
            if phase == count && size == (8, 1) {
                let bytes =
                    super::read_texture(&device, &queue, encoder, &targets.luminance).unwrap();
                for (i, b) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    let actual = decode(b);
                    let error = (actual - expected[i]).abs();
                    assert!(
                        error <= expected[i] * 0.001 + 6e-8,
                        "Y{} maps to {actual}",
                        expected[i]
                    );
                }
                continue;
            }
            vision.encode(
                &mut encoder,
                &state,
                &targets,
                None,
                None,
                &output_view,
                true,
                None,
            );
            for (source, destination) in [
                (&targets.blurred_luminance, &luminance_readback),
                (&targets.blurred_color, &color_readback),
            ] {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: source,
                        mip_level: size.0.max(size.1).ilog2() - 1,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    destination.as_image_copy(),
                    destination.size(),
                );
            }
            let luminance =
                super::read_texture(&device, &queue, encoder, &luminance_readback).unwrap();
            let actual = decode(&luminance);
            let target = if phase < count {
                1000. / count as f32
            } else {
                (0..count).map(|i| expected[i as usize % 8]).sum::<f32>() / count as f32
            };
            assert!(
                (actual - target).abs() <= target * 0.003 + 6e-8,
                "size {size:?}, phase {phase}: pooled {actual}, expected {target}"
            );
            if phase < count {
                let encoder = device.create_command_encoder(&Default::default());
                let color = super::read_texture(&device, &queue, encoder, &color_readback).unwrap();
                let actual = decode(&color);
                let target = 4096. / count as f32;
                assert!(
                    (actual - target).abs() <= target * 0.003,
                    "size {size:?}, phase {phase}: pooled HDR sample {actual}, expected {target}"
                );
            }
        }
    }
}

#[test]
fn reduced_acuity_keeps_a_small_light_centered_as_it_moves() {
    use bytemuck::Zeroable;
    use wgpu::util::DeviceExt;

    let (_, device, queue) =
        pollster::block_on(super::hardware_device(wgpu::Features::empty())).unwrap();
    let size = (128, 128);
    let vision = browser::VisionPass::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    let targets = vision.targets(&device, size, size);
    let field = browser::AdaptingField::new(
        &device,
        &super::uniform_layout(&device, "eye probe"),
        browser::VISION_COLOR_FORMAT,
    );
    let mut scene = super::SceneUniforms::zeroed();
    scene.camera_and_view_m = [0., 0., 15., 15.];
    scene.css_view_height_px = 128.;
    scene.exposure_and_output[1] = 1.;
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&scene),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let state = vision.state_bind_group(&device, &buffer, &field.view);
    let output = super::capture_texture(&device, size.0, size.1);
    let output_view = super::vision_output_view(&output);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("small light seed"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                let p = vec2<f32>(f32(i & 1u) * 4. - 1., f32(i >> 1u) * 4. - 1.);
                return vec4<f32>(p, 0., 1.);
            }
            struct Seed {
                @location(0) color: vec4<f32>,
                @location(1) auxiliary: vec4<f32>,
            };
            @fragment fn fragment() -> Seed {
                return Seed(vec4<f32>(1.), vec4<f32>(0.00014, 0., 0., 1.));
            }
        "#
            .into(),
        ),
    });
    let seed = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
            targets: &[
                Some(browser::VISION_COLOR_FORMAT.into()),
                Some(browser::VISION_LUMINANCE_FORMAT.into()),
            ],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let attachment = |view, r| {
        Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r,
                    g: 0.,
                    b: 0.,
                    a: 1.,
                }),
                store: wgpu::StoreOp::Store,
            },
        })
    };
    for x in 60..64 {
        let mut encoder = device.create_command_encoder(&Default::default());
        field.encode_uniform(&mut encoder, 1., [1.; 3]);
        {
            // Uniform physical luminance isolates the blur's spatial response.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[
                    attachment(&targets.color_view, 0.),
                    attachment(&targets.luminance_view, 0.00014),
                ],
                ..Default::default()
            });
            pass.set_pipeline(&seed);
            pass.set_scissor_rect(x, 63, 1, 1);
            pass.draw(0..3, 0..1);
        }
        vision.encode(
            &mut encoder,
            &state,
            &targets,
            None,
            None,
            &output_view,
            true,
            None,
        );
        let pixels = super::read_texture(&device, &queue, encoder, &output).unwrap();
        let source = (63 * size.0 + x) as usize;
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .any(|(i, rgba)| i != source && rgba[0] > 1),
            "reduced acuity did not spread the light"
        );
        let mut weight = 0.;
        let mut moment = 0.;
        for (i, rgba) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let srgb = f64::from(rgba[0]) / 255.;
            let linear = if srgb <= 0.04045 {
                srgb / 12.92
            } else {
                ((srgb + 0.055) / 1.055).powf(2.4)
            };
            weight += linear;
            moment += linear * (i % size.0 as usize) as f64;
        }
        let center = moment / weight;
        assert!(
            (center - f64::from(x)).abs() < 0.5,
            "light at {x} blurred around {center}"
        );
    }
}

#[test]
fn scaled_linear_vision_preserves_dc_and_hdr_mixtures() {
    use wgpu::util::DeviceExt;
    let (_, device, queue) =
        pollster::block_on(super::hardware_device(wgpu::Features::empty())).unwrap();
    let scene_size = (7, 5);
    let output_size = (19, 13);
    let vision = browser::VisionPass::new(&device, wgpu::TextureFormat::Rgba16Float);
    let targets = vision.targets(&device, scene_size, output_size);
    let layout = super::uniform_layout(&device, "linear vision fixture");
    let field = browser::AdaptingField::new(&device, &layout, browser::VISION_COLOR_FORMAT);
    let options = super::default_options();
    let cache = super::capture_terrain_cache_frame(&options, &mut browser::TerrainCache::default())
        .unwrap();
    let sizes = browser::baked_surface_sizes(scene_size, options.bake_memory_bytes);
    let bake = super::capture_baked_surface_frame(
        &options,
        1.,
        &mut browser::BakedSurface::new(sizes),
        false,
    )
    .unwrap();
    let mut uniforms = super::scene_uniforms(&options, &cache, &bake).unwrap();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&uniforms),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let state = vision.state_bind_group(&device, &buffer, &field.view);
    let mut source = browser::production_scene_shader_source().to_owned();
    source.push_str(r#"
      @vertex fn linear_probe_vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{let uv=vec2<f32>(f32((i<<1u)&2u),f32(i&2u));return vec4<f32>(uv*vec2<f32>(2.,-2.)+vec2<f32>(-1.,1.),0.,1.);}
      struct LinearProbeOut{@location(0) color:vec4<f32>,@location(1) auxiliary:vec4<f32>};
      @fragment fn linear_probe_fragment(@builtin(position) p:vec4<f32>)->LinearProbeOut {
        var physical=vec3<f32>(0.1,0.2,0.3);
        if scene.exposure_and_output.w>0.0 && p.x>3.0 {physical=vec3<f32>(1600.,320.,16.);}
        let adaptation=field_adaptation(p.xy);
        return LinearProbeOut(vec4<f32>(tone_map_scene_color(physical,adaptation,p.xy),1.),vision_auxiliary(physical,1.));
      }
    "#);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let seed = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("linear_probe_vertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("linear_probe_fragment"),
            targets: &[
                Some(browser::VISION_COLOR_FORMAT.into()),
                Some(browser::VISION_LUMINANCE_FORMAT.into()),
            ],
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[("VISION_INTERMEDIATE", 1.)],
                ..Default::default()
            },
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let seed_state = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &seed.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&field.view),
            },
        ],
    });
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: output_size.0,
            height: output_size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let output_view = output.create_view(&Default::default());
    let half = |bytes: &[u8]| {
        let b = u16::from_le_bytes([bytes[0], bytes[1]]);
        let exponent = (b >> 10) & 31;
        let mantissa = b & 1023;
        let value = if exponent == 0 {
            f32::from(mantissa) * 2f32.powi(-24)
        } else if exponent == 31 {
            f32::INFINITY
        } else {
            (1. + f32::from(mantissa) / 1024.) * 2f32.powi(i32::from(exponent) - 15)
        };
        if b & 32768 != 0 { -value } else { value }
    };
    // A floating-point canvas takes the shader's extended sRGB encoding.
    uniforms.exposure_and_output[2] = 1.;
    let decode = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    for mixed in [false, true] {
        let mut reference = None;
        let mut linear_reference = None;
        for peak in [1., 4., 16.] {
            uniforms.exposure_and_output[1] = peak;
            uniforms.exposure_and_output[3] = f32::from(mixed);
            queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&uniforms));
            let mut encoder = device.create_command_encoder(&Default::default());
            field.encode_uniform(&mut encoder, 1., [1.; 3]);
            let a = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[a(&targets.color_view), a(&targets.luminance_view)],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&seed);
                pass.set_bind_group(0, &seed_state, &[]);
                pass.draw(0..3, 0..1);
            }
            let linear = super::read_texture(&device, &queue, encoder, &targets.color).unwrap();
            assert!(
                linear
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|channel| half(channel).is_finite())
            );
            if let Some(previous) = &linear_reference {
                assert_eq!(&linear, previous, "linear stimulus depends on output peak");
            } else {
                linear_reference = Some(linear);
            }
            let mut encoder = device.create_command_encoder(&Default::default());
            vision.encode(
                &mut encoder,
                &state,
                &targets,
                None,
                None,
                &output_view,
                true,
                None,
            );
            let bytes = super::read_texture(&device, &queue, encoder, &output).unwrap();
            let pixels: Vec<[f32; 3]> = bytes
                .as_chunks::<8>()
                .0
                .iter()
                .map(|b| [half(&b[0..2]), half(&b[2..4]), half(&b[4..6])].map(decode))
                .collect();
            assert!(
                pixels
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && *v >= 0. && *v <= peak),
                "mixed={mixed},peak={peak}"
            );
            if !mixed {
                // display.wgsl's daylight_gain under a zenith Sun.
                let gain = 1.544;
                for pixel in &pixels {
                    for (actual, linear) in pixel.iter().zip([0.1, 0.2, 0.3]) {
                        let expected = gain * linear;
                        // The rods, not quite saturated by day, brighten this
                        // blue by about 1%.
                        assert!((actual / expected - 1.0).abs() < 0.015, "DC {pixel:?}");
                    }
                }
            }
            if let Some(previous) = &reference {
                let previous: &Vec<[f32; 3]> = previous;
                for (a, b) in previous.iter().zip(&pixels) {
                    // The shoulder begins at 0.52 under a zenith Sun.
                    if a.iter().all(|v| *v < 0.51) {
                        assert_eq!(a, b, "mixed={mixed},peak={peak}: below shoulder");
                    }
                }
            }
            if peak == 1. {
                reference = Some(pixels);
            }
        }
    }
}

#[test]
fn sdr_output_resolves_levels_between_codes_and_keeps_black_and_white() {
    use bytemuck::Zeroable;
    use wgpu::util::DeviceExt;

    let (_, device, queue) =
        pollster::block_on(super::hardware_device(wgpu::Features::empty())).unwrap();
    let size = (64, 64);
    let vision = browser::VisionPass::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    let targets = vision.targets(&device, size, size);
    let field = browser::AdaptingField::new(
        &device,
        &super::uniform_layout(&device, "sdr levels"),
        browser::VISION_COLOR_FORMAT,
    );
    let mut scene = super::SceneUniforms::zeroed();
    scene.css_view_height_px = 64.;
    scene.exposure_and_output[1] = 1.;
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&scene),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let state = vision.state_bind_group(&device, &buffer, &field.view);
    let output = super::capture_texture(&device, size.0, size.1);
    let output_view = super::vision_output_view(&output);
    let clear = |view, r, g, b| {
        Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1. }),
                store: wgpu::StoreOp::Store,
            },
        })
    };
    let srgb_code = |linear: f64| {
        255. * if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1. / 2.4) - 0.055
        }
    };
    // Uniform display-linear stimuli exact in half float: black, two levels
    // between 8-bit codes, and light far above the shoulder.
    for stimulus in [0., 13. / 16384., 175. / 2048., 1000.] {
        let mut encoder = device.create_command_encoder(&Default::default());
        // In light as dim as the screen, daylight_gain leaves the stimuli alone.
        field.encode_uniform(&mut encoder, 1. / 256., [1.; 3]);
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[
                clear(&targets.color_view, stimulus, stimulus, stimulus),
                // Daylight luminance keeps night grain negligible.
                clear(&targets.luminance_view, 10000., 0., 0.),
            ],
            ..Default::default()
        }));
        vision.encode(
            &mut encoder,
            &state,
            &targets,
            None,
            None,
            &output_view,
            true,
            None,
        );
        let pixels = super::read_texture(&device, &queue, encoder, &output).unwrap();
        let codes: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        let expected = srgb_code(stimulus.min(1.));
        if stimulus == 0. || stimulus >= 1. {
            assert!(
                codes
                    .iter()
                    .all(|&code| f64::from(code) == expected.round()),
                "stimulus {stimulus} must stay exactly code {expected}"
            );
        } else {
            // The bound admits the GPU's conversion of the shader's output to
            // 8 bits: a half-float export rounded toward zero can lose up to
            // about 0.125 of a code at bright levels. RADV measured up to 0.06
            // low near code 82.
            let mean = codes.iter().map(|&code| f64::from(code)).sum::<f64>() / codes.len() as f64;
            assert!(
                (mean - expected).abs() < 0.15,
                "stimulus {stimulus}: mean code {mean}, expected {expected}"
            );
        }
    }
}

/// Over a coarser scene a boat keeps every pixel, its softness in dim light and
/// its light as it moves.
#[test]
fn boats_look_the_same_over_a_coarser_scene() {
    use bytemuck::Zeroable;
    use wgpu::util::DeviceExt;
    const BOAT: u32 = 64;
    let (_, device, queue) =
        pollster::block_on(super::hardware_device(wgpu::Features::empty())).unwrap();
    let vision = browser::VisionPass::new(&device, wgpu::TextureFormat::Rgba8Unorm);
    let field = browser::AdaptingField::new(
        &device,
        &super::uniform_layout(&device, "boat eye"),
        browser::VISION_COLOR_FORMAT,
    );
    let uniform = |contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage: wgpu::BufferUsages::UNIFORM,
        })
    };
    let picture = |format| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: BOAT,
                height: BOAT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    };
    let color = picture(wgpu::TextureFormat::Rgba8Unorm);
    let luminance = picture(browser::VISION_LUMINANCE_FORMAT);
    for side in [256u32, 255] {
        let mut scene = super::SceneUniforms::zeroed();
        scene.camera_and_view_m = [0., 0., 15., 15.];
        scene.css_view_height_px = side as f32;
        scene.exposure_and_output[1] = 1.;
        let state =
            vision.state_bind_group(&device, &uniform(bytemuck::bytes_of(&scene)), &field.view);
        let output = super::capture_texture(&device, side, side);
        let output_view = super::vision_output_view(&output);
        let (share, origin) = (side as f32 / BOAT as f32, 96f32);
        let window = uniform(bytemuck::cast_slice(&[
            share,
            share,
            0.,
            0.,
            origin,
            origin,
            BOAT as f32,
            BOAT as f32,
        ]));
        let boats = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &browser::boat_picture_layout(&device),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &color.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: window.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &luminance.create_view(&Default::default()),
                    ),
                },
            ],
        });
        // One lit pixel of the boat, `x` pixels into its picture.
        let draw = |scene_side: u32, scene_cd_m2: f64, x: u32| {
            let targets = vision.targets(&device, (scene_side, scene_side), (side, side));
            let mut pixels = vec![0u8; (BOAT * BOAT * 4) as usize];
            let at = ((28 * BOAT + x) * 4) as usize;
            pixels[at..at + 4].fill(255);
            queue.write_texture(
                color.as_image_copy(),
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(BOAT * 4),
                    rows_per_image: Some(BOAT),
                },
                color.size(),
            );
            let mut encoder = device.create_command_encoder(&Default::default());
            field.encode_uniform(&mut encoder, 1., [1.; 3]);
            let clear = |view, r| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r,
                            ..wgpu::Color::BLACK
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[
                    clear(&targets.color_view, 0.),
                    clear(&targets.luminance_view, scene_cd_m2),
                ],
                ..Default::default()
            }));
            vision.encode(
                &mut encoder,
                &state,
                &targets,
                Some(&boats),
                None,
                &output_view,
                true,
                None,
            );
            super::read_texture(&device, &queue, encoder, &output).unwrap()
        };
        let total = |image: &[u8]| -> f64 {
            image
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| f64::from(pixel[0]) / 255.)
                .map(|code| {
                    if code <= 0.04045 {
                        code / 12.92
                    } else {
                        ((code + 0.055) / 1.055).powf(2.4)
                    }
                })
                .sum()
        };
        for scene_cd_m2 in [0.00014, 0.3, 1000.] {
            let mut totals = Vec::new();
            for x in 24..32 {
                let full = draw(side, scene_cd_m2, x);
                totals.push(total(&full));
                for scene_side in [side.div_ceil(2), side * 3 / 4] {
                    let coarse = draw(scene_side, scene_cd_m2, x);
                    let difference = full.iter().zip(&coarse).map(|(a, b)| a.abs_diff(*b)).max();
                    assert!(
                        difference <= Some(1),
                        "{side} px output, {scene_side} px scene of {scene_cd_m2} cd/m², light at {x}: {difference:?} levels apart",
                    );
                }
            }
            let [least, most] =
                [f64::min, f64::max].map(|pick| totals.iter().copied().reduce(pick));
            if side % 2 == 0 {
                assert!(
                    most.unwrap() < 1.1 * least.unwrap(),
                    "{side} px output, scene of {scene_cd_m2} cd/m²: the light changes as it moves, {totals:?}",
                );
            }
        }
        let first_column = draw(side, 1000., 0);
        let row = ((96 + 28) * side * 4) as usize;
        let [outside, inside] = [95, 96].map(|x| first_column[row + x * 4]);
        assert!(
            outside == 0 && inside > 200,
            "the picture's first column is drawn at {outside} beside and {inside} in its window",
        );
    }
}
