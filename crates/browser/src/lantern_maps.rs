use rapier2d_f64::glamx::{Mat4, Vec2, Vec3};

use crate::{
    boat_sprites::{SpriteBatch, Vertex},
    lantern::{LANTERN_REACH_M, LanternSource, lantern_projection},
};

const COLUMNS: u32 = 16;
const CELLS: u32 = 16;
pub(crate) const SHADOW_TEXELS: u32 = 96;

/// Compromise: every lit boat keeps its lantern's full light and shadows, so a
/// full match of them may now and then miss a frame.
pub(crate) struct LanternMaps {
    atlas: wgpu::TextureView,
    sampler: wgpu::Sampler,
    sources: wgpu::Buffer,
    cells: wgpu::Buffer,
    projections: wgpu::Buffer,
    input: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    capacity: usize,
    occupied: bool,
}

impl LanternMaps {
    pub(crate) const ENTRIES: [wgpu::BindGroupLayoutEntry; 4] = [
        storage_layout_entry(17),
        wgpu::BindGroupLayoutEntry {
            binding: 18,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        storage_layout_entry(19),
        wgpu::BindGroupLayoutEntry {
            binding: 20,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            count: None,
        },
    ];

    pub fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let sources = buffer(
            device,
            "Lantern sources",
            (32 + size_of::<LanternSource>()) as u64,
            wgpu::BufferUsages::STORAGE,
        );
        let cells = buffer(
            device,
            "Lantern light lists",
            cell_bytes(1),
            wgpu::BufferUsages::STORAGE,
        );
        let projections = buffer(
            device,
            "Lantern face projections",
            6 * 256,
            wgpu::BufferUsages::UNIFORM,
        );
        let input = projection_input(device, layout, &projections);
        Self {
            atlas: depth_atlas(device, 1, 1),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Lantern shadow comparison"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare: Some(wgpu::CompareFunction::LessEqual),
                ..Default::default()
            }),
            sources,
            cells,
            projections,
            input,
            layout: layout.clone(),
            capacity: 1,
            occupied: false,
        }
    }

    pub fn scene_entries(&self) -> [wgpu::BindGroupEntry<'_>; 4] {
        [
            wgpu::BindGroupEntry {
                binding: 17,
                resource: self.sources.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 18,
                resource: wgpu::BindingResource::TextureView(&self.atlas),
            },
            wgpu::BindGroupEntry {
                binding: 19,
                resource: self.cells.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 20,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
        ]
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        vertex_buffer: &wgpu::Buffer,
        index_buffer: &wgpu::Buffer,
        vertices: &[Vertex],
        batches: &[SpriteBatch],
        images: &[wgpu::BindGroup],
        lights: &[LanternSource],
        view_size: Vec2,
    ) -> bool {
        if lights.is_empty() {
            if self.occupied {
                queue.write_buffer(&self.sources, 0, bytemuck::bytes_of(&0_u32));
                self.occupied = false;
            }
            return false;
        }
        let count = lights.len();
        let columns = (count as u32 * 6).clamp(1, COLUMNS);
        let shadows = !crate::night_trial::on();
        let resized = count > self.capacity || shadows && self.atlas.texture().width() == 1;
        if resized {
            self.capacity = count.next_power_of_two();
            let face_count = self.capacity as u32 * 6;
            if shadows {
                self.atlas.texture().destroy();
                self.atlas = depth_atlas(
                    device,
                    columns * SHADOW_TEXELS,
                    face_count.div_ceil(columns) * SHADOW_TEXELS,
                );
            }
            self.sources = buffer(
                device,
                "Lantern sources",
                (32 + self.capacity * size_of::<LanternSource>()) as u64,
                wgpu::BufferUsages::STORAGE,
            );
            self.cells = buffer(
                device,
                "Lantern light lists",
                cell_bytes(self.capacity),
                wgpu::BufferUsages::STORAGE,
            );
            self.projections = buffer(
                device,
                "Lantern face projections",
                (self.capacity * 6 * 256) as u64,
                wgpu::BufferUsages::UNIFORM,
            );
            self.input = projection_input(device, &self.layout, &self.projections);
        }
        self.occupied = true;
        let (source_bytes, cell_indices) = light_lists(lights, view_size);
        queue.write_buffer(&self.sources, 0, &source_bytes);
        queue.write_buffer(&self.cells, 0, bytemuck::cast_slice(&cell_indices));
        if !shadows {
            return resized;
        }

        let columns = self.atlas.texture().width() / SHADOW_TEXELS;
        let matrices: Vec<_> = lights.iter().flat_map(face_projections).collect();
        queue.write_buffer(&self.projections, 0, &projection_rows(&matrices));
        let bounds: Vec<_> = batches
            .iter()
            .map(|batch| {
                vertices[batch.vertices.start as usize..batch.vertices.end as usize]
                    .iter()
                    .fold(
                        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                        |(low, high), v| {
                            let p = Vec3::from_array(v.position);
                            (low.min(p), high.max(p))
                        },
                    )
            })
            .collect();

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Lantern shadow atlas"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.atlas,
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
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
        pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        for (light_index, light) in lights.iter().enumerate() {
            let position = source_position(light);
            let nearby: Vec<_> = batches
                .iter()
                .zip(&bounds)
                .filter(|(_, (low, high))| {
                    (position - position.clamp(*low, *high)).length_squared()
                        <= LANTERN_REACH_M.powi(2)
                })
                .collect();
            let first_face = light_index * 6;
            for (offset, &matrix) in matrices[first_face..first_face + 6].iter().enumerate() {
                let face = first_face + offset;
                let x = face as u32 % columns * SHADOW_TEXELS;
                let y = face as u32 / columns * SHADOW_TEXELS;
                pass.set_viewport(
                    x as f32,
                    y as f32,
                    SHADOW_TEXELS as f32,
                    SHADOW_TEXELS as f32,
                    0.0,
                    1.0,
                );
                pass.set_scissor_rect(x, y, SHADOW_TEXELS, SHADOW_TEXELS);
                pass.set_bind_group(0, &self.input, &[face as u32 * 256]);
                for &(batch, &(low, high)) in &nearby {
                    if intersects(matrix, low, high) {
                        pass.set_bind_group(1, &images[batch.image], &[]);
                        batch.draw(&mut pass);
                    }
                }
            }
        }
        resized
    }
}

pub(crate) fn cell_bytes(lights: usize) -> u64 {
    (size_of::<u32>() * CELLS.pow(2) as usize * (2 + lights)) as u64
}

fn source_position(light: &LanternSource) -> Vec3 {
    Vec3::from_slice(&light.position_and_intensity[..3])
}

pub(crate) fn light_lists(lights: &[LanternSource], view_size: Vec2) -> (Vec<u8>, Vec<u32>) {
    let half_view = view_size * 0.5 + Vec2::splat(1.0);
    let reach_m = if crate::night_trial::on() {
        crate::night_trial::NIGHT_TRIAL_REACH_M
    } else {
        LANTERN_REACH_M
    };
    let cell_size = 2.0 * half_view / CELLS as f32;
    let mut sources = Vec::with_capacity(32 + size_of_val(lights));
    sources.extend_from_slice(bytemuck::bytes_of(&[
        lights.len() as u32,
        0,
        SHADOW_TEXELS,
        CELLS,
    ]));
    sources.extend_from_slice(bytemuck::bytes_of(&[
        half_view.x,
        half_view.y,
        cell_size.x.recip(),
        cell_size.y.recip(),
    ]));
    sources.extend_from_slice(bytemuck::cast_slice(lights));
    let positions: Vec<_> = lights
        .iter()
        .map(|light| source_position(light).truncate())
        .collect();
    let num_cells = CELLS.pow(2) as usize;
    let mut indices = vec![0_u32; 2 * num_cells];
    for cell in 0..num_cells {
        let xy = Vec2::new((cell as u32 % CELLS) as f32, (cell as u32 / CELLS) as f32);
        let low = xy * cell_size - half_view;
        let high = low + cell_size;
        let start = indices.len();
        for (index, &p) in positions.iter().enumerate() {
            if (p - p.clamp(low, high)).length_squared() < reach_m.powi(2) {
                indices.push(index as u32);
            }
        }
        indices[cell * 2] = start as u32;
        indices[cell * 2 + 1] = indices.len() as u32;
    }
    (sources, indices)
}

pub(crate) fn face_projections(light: &LanternSource) -> [Mat4; 6] {
    let position = source_position(light);
    std::array::from_fn(|face| lantern_projection(position, face))
}

pub(crate) fn projection_rows(matrices: &[Mat4]) -> Vec<u8> {
    let mut rows = vec![0_u8; matrices.len() * 256];
    for (row, matrix) in rows.as_chunks_mut::<256>().0.iter_mut().zip(matrices) {
        row[..64].copy_from_slice(bytemuck::bytes_of(&matrix.to_cols_array_2d()));
    }
    rows
}

fn intersects(matrix: Mat4, lower: Vec3, upper: Vec3) -> bool {
    let center = ((lower + upper) * 0.5).extend(1.0);
    let extent = (upper - lower) * 0.5;
    let rows = matrix.transpose();
    [
        rows.w_axis + rows.x_axis,
        rows.w_axis - rows.x_axis,
        rows.w_axis + rows.y_axis,
        rows.w_axis - rows.y_axis,
        rows.z_axis,
        rows.w_axis - rows.z_axis,
    ]
    .into_iter()
    .all(|plane| plane.dot(center) + plane.truncate().abs().dot(extent) >= 0.0)
}

const fn storage_layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn buffer(
    device: &wgpu::Device,
    label: &'static str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn projection_input(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Lantern projections"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(64),
            }),
        }],
    })
}

fn depth_atlas(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Lantern shadow atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
