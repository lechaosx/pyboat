//! Draws the gulls and their shadows.

use std::mem;

use bytemuck::{Pod, Zeroable};
use rapier2d_f64::glamx::{Vec2, Vec3};

use crate::birds::Gull;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct BirdVertex {
    /// Offset from the view centre, then height above mean sea level.
    position_m: [f32; 3],
    normal: [f32; 3],
    albedo: [f32; 3],
    /// Fades to 0 over the pixel at a silhouette, for smooth edges.
    cover: f32,
}

impl BirdVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32];

    pub(crate) fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

// Linear albedos of an adult herring gull.
const MANTLE: Vec3 = Vec3::new(0.300, 0.305, 0.315);
const WHITE: Vec3 = Vec3::new(0.78, 0.78, 0.76);
const BLACK: Vec3 = Vec3::new(0.035, 0.033, 0.032);
const BILL: Vec3 = Vec3::new(0.70, 0.42, 0.06);

/// A gull's upper side in its own frame, x forward, y left and z up, from
/// strips of sections that run from one silhouette to the other.
struct Mesh {
    vertices: Vec<BirdVertex>,
    origin_m: Vec3,
    axes: [Vec3; 3],
    scale: f32,
    pixel_m: f32,
}

impl Mesh {
    /// Joins sections, each a row of points and albedos from the strip's left
    /// silhouette to its right as seen looking along the strip from above.
    fn strip<const N: usize>(&mut self, sections: &[[(Vec3, Vec3); N]]) {
        let world =
            |point: Vec3| self.axes[0] * point.x + self.axes[1] * point.y + self.axes[2] * point.z;
        let placed: Vec<[Vec3; N]> = sections
            .iter()
            .map(|section| section.map(|(point, _)| self.origin_m + self.scale * world(point)))
            .collect();
        let columns = N + 2;
        let mut rows = Vec::with_capacity((sections.len() + 1) * columns);
        for (row, section) in sections.iter().enumerate() {
            let (before, after) = (row.saturating_sub(1), (row + 1).min(sections.len() - 1));
            let width = (placed[row][N - 1] - placed[row][0]).truncate();
            // A part thinner than a pixel covers only its share of one.
            let cover = (width.length() / self.pixel_m).min(1.0);
            let vertex = |column: usize, outward_m: f32, cover: f32| {
                let along = placed[after][column] - placed[before][column];
                let across =
                    placed[row][(column + 1).min(N - 1)] - placed[row][column.saturating_sub(1)];
                let normal = along.cross(across).normalize_or(self.axes[2]);
                let normal = if normal.dot(self.axes[2]) < 0.0 {
                    -normal
                } else {
                    normal
                };
                let outward = width.normalize_or_zero() * outward_m;
                BirdVertex {
                    position_m: (placed[row][column] + outward.extend(0.0)).to_array(),
                    normal: normal.to_array(),
                    albedo: section[column].1.to_array(),
                    cover,
                }
            };
            let half_m = 0.5 * self.pixel_m;
            rows.push(vertex(0, -half_m, 0.0));
            rows.push(vertex(0, half_m * cover, cover));
            rows.extend((1..N - 1).map(|column| vertex(column, 0.0, cover)));
            rows.push(vertex(N - 1, -half_m * cover, cover));
            rows.push(vertex(N - 1, half_m, 0.0));
        }
        if let [.., before, last] = placed.as_slice() {
            let onward = (last[N / 2] - before[N / 2]).truncate().normalize_or_zero();
            for column in 0..columns {
                let mut vertex = rows[(sections.len() - 1) * columns + column];
                vertex.position_m[0] += onward.x * self.pixel_m;
                vertex.position_m[1] += onward.y * self.pixel_m;
                vertex.cover = 0.0;
                rows.push(vertex);
            }
        }
        for (first, pair) in rows.windows(columns + 2).enumerate() {
            if first % columns != columns - 1 {
                let [a, b, c, d] = [pair[0], pair[1], pair[columns], pair[columns + 1]];
                self.vertices.extend([a, b, c, b, d, c]);
            }
        }
    }
}

fn smoothstep(low: f32, high: f32, value: f32) -> f32 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The gull's triangles, its farthest parts first, for pixels `pixel_m` wide
/// at sea level.
pub(crate) fn gull_vertices(gull: &Gull, pixel_m: f32) -> Vec<BirdVertex> {
    let (sin, cos) = gull.heading_rad.sin_cos();
    let left = Vec3::new(-sin, cos, 0.0);
    let (bank_sin, bank_cos) = gull.bank_rad.sin_cos();
    let mut mesh = Mesh {
        vertices: Vec::with_capacity(2500),
        origin_m: gull.position_m.extend(gull.height_m),
        axes: [
            Vec3::new(cos, sin, 0.0),
            left * bank_cos - Vec3::Z * bank_sin,
            Vec3::Z * bank_cos + left * bank_sin,
        ],
        scale: gull.scale,
        pixel_m,
    };
    let turning = gull.bank_rad.abs();
    tail(
        &mut mesh,
        0.25 + 0.75 * smoothstep(0.15, 0.7, turning) + 0.25 * gull.beat,
    );
    for side in [1.0, -1.0] {
        wing(&mut mesh, gull, side);
    }
    body(&mut mesh, gull.gaze_rad);
    mesh.vertices
}

fn wing(mesh: &mut Mesh, gull: &Gull, side: f32) {
    const STATIONS: usize = 14;
    const CHORDS: [f32; 6] = [0.0, 0.08, 0.35, 0.65, 0.88, 1.0];
    // The stroke: the arm swings, and on the way up the wrist folds, drawing
    // the hand back and letting it hang.
    let (sin, cos) = gull.beat_phase_rad.sin_cos();
    let fold = gull.beat * smoothstep(-0.2, 1.0, -sin);
    // The wing on the inside of a turn is drawn in a little.
    let inside = (side * gull.bank_rad).clamp(-0.6, 0.6);
    let tuck = (0.8 * gull.tuck + 0.25 * inside.max(0.0)).min(1.0);
    let arm_lift = 0.12 + gull.beat * (0.10 + 0.60 * cos);
    let hand_lift = arm_lift - 0.20 - 0.75 * fold + 0.25 * gull.beat * sin.max(0.0);
    let arm_sweep = -0.30 - 0.35 * tuck - 0.25 * fold;
    let hand_sweep = 0.38 + 0.50 * tuck + 0.55 * fold;
    let mut quarter_m = Vec3::new(0.055, 0.02, 0.012);
    let sections: Vec<_> = (0..STATIONS)
        .map(|station| {
            let u = station as f32 / (STATIONS - 1) as f32;
            let hand = smoothstep(0.34, 0.60, u);
            let sweep = arm_sweep + (hand_sweep - arm_sweep) * hand;
            let lift = arm_lift + (hand_lift - arm_lift) * hand;
            if station > 0 {
                quarter_m += 0.74 / (STATIONS - 1) as f32
                    * Vec3::new(
                        -sweep.sin(),
                        sweep.cos() * lift.cos(),
                        sweep.cos() * lift.sin(),
                    );
            }
            // The chord narrows gently to the wrist and beyond it to a
            // rounded point.
            let chord_m = (0.235 - 0.05 * u - 0.085 * smoothstep(0.5, 1.0, u))
                * (1.0 - ((u - 0.80).max(0.0) / 0.20).powi(3))
                    .max(0.0)
                    .powf(0.65);
            CHORDS.map(|v| {
                let camber = 0.10 * chord_m * (1.0 - (2.0 * v - 0.7).powi(2));
                let mut point = quarter_m + Vec3::new(chord_m * (0.28 - v), 0.0, camber);
                point.y *= side;
                (point, wing_albedo(u, v))
            })
        })
        .collect();
    mesh.strip(&sections);
}

fn wing_albedo(u: f32, v: f32) -> Vec3 {
    // The black reaches farther in along the outermost primaries, which
    // lead, and the longest ends in a white spot.
    let black = smoothstep(0.0, 0.06, u - (0.69 + 0.13 * v));
    let mirror = smoothstep(0.035, 0.01, (u - 0.955).abs()) * smoothstep(0.7, 0.4, v);
    let edge = smoothstep(0.80, 0.95, v) * smoothstep(0.80, 0.68, u);
    // Flight feathers lie a shade darker than the coverts over them.
    let flight = smoothstep(0.35, 0.65, v + 0.35 * smoothstep(0.4, 0.8, u));
    (MANTLE * (1.06 - 0.16 * flight))
        .lerp(WHITE, 0.9 * edge)
        .lerp(BLACK, black)
        .lerp(WHITE, 0.7 * mirror)
}

fn tail(mesh: &mut Mesh, spread: f32) {
    let sections: Vec<_> = [0.0, 0.35, 0.7, 0.92, 1.0]
        .into_iter()
        .map(|t: f32| {
            let half_m = 0.030 + (0.022 + 0.055 * spread) * t;
            let end = if t > 0.95 { 0.90 } else { 1.0 };
            [-1.0, -0.5, 0.0, 0.5, 1.0].map(|v: f32| {
                let back_m = -0.12 - 0.17 * t + 0.02 * v * v * t;
                (
                    Vec3::new(back_m, -v * half_m * end, 0.004 - 0.004 * v * v),
                    WHITE * (0.96 - 0.06 * t),
                )
            })
        })
        .collect();
    mesh.strip(&sections);
}

fn body(mesh: &mut Mesh, gaze_rad: f32) {
    // Along the body from the bill's tip: distance ahead, half width, and
    // the height of the back.
    const SECTIONS: [(f32, f32, f32); 14] = [
        (0.300, 0.002, 0.000),
        (0.283, 0.006, 0.006),
        (0.258, 0.009, 0.010),
        (0.250, 0.026, 0.020),
        (0.232, 0.042, 0.030),
        (0.205, 0.049, 0.034),
        (0.175, 0.049, 0.032),
        (0.140, 0.056, 0.030),
        (0.090, 0.066, 0.030),
        (0.030, 0.064, 0.030),
        (-0.040, 0.058, 0.028),
        (-0.100, 0.046, 0.024),
        (-0.160, 0.034, 0.020),
        (-0.200, 0.022, 0.010),
    ];
    const NECK_M: f32 = 0.13;
    let (sin, cos) = gaze_rad.sin_cos();
    let sections: Vec<_> = SECTIONS
        .into_iter()
        .map(|(x, half_m, back_m)| {
            [-1.0, -0.75, -0.35, 0.0, 0.35, 0.75, 1.0].map(|v: f32| {
                let mut point = Vec3::new(x, -v * half_m, back_m * (1.0 - 0.6 * v * v));
                if x > NECK_M {
                    let ahead = Vec2::new(x - NECK_M, point.y);
                    point.x = NECK_M + ahead.x * cos - ahead.y * sin;
                    point.y = ahead.x * sin + ahead.y * cos;
                }
                let mantle = smoothstep(0.11, 0.07, x) * smoothstep(-0.13, -0.09, x);
                let albedo = if x > 0.255 {
                    BILL
                } else {
                    WHITE.lerp(MANTLE, mantle)
                };
                (point, albedo)
            })
        })
        .collect();
    mesh.strip(&sections);
}

/// Draws birds, and their shadows into the Sun's coverage map.
pub(crate) struct BirdPass {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    count: u32,
    /// Whether the view shows a bird, not only shadows.
    pub seen: bool,
    capacity: usize,
}

impl BirdPass {
    /// `shader` is the boat sprites', whose light and output birds share.
    pub fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        scene_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        vision: bool,
    ) -> Self {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Bird pipeline layout"),
            bind_group_layouts: &[Some(scene_layout)],
            immediate_size: 0,
        });
        let targets = [
            Some(format),
            vision.then_some(wgpu::TextureFormat::Rg16Float),
        ]
        .map(|format| {
            format.map(|format| wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Birds"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vertex_bird"),
                buffers: &[Some(BirdVertex::layout())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(if vision {
                    "fragment_bird_vision"
                } else {
                    "fragment_bird"
                }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            vertices: vertex_buffer(device, 1),
            count: 0,
            seen: false,
            capacity: 1,
        }
    }

    /// Takes the gulls that a view of `view_m` shows, or whose shadows under
    /// `sun` it shows.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        gulls: &[Gull],
        sun: [f32; 3],
        view_m: Vec2,
        pixel_m: f32,
    ) {
        // Room for the wings, perspective and the beams' way under water.
        let reach_m = 0.5 * view_m + Vec2::splat(3.0);
        let shown = |at_m: Vec2| at_m.abs().cmple(reach_m).all();
        let slope = Vec2::new(sun[0], sun[1]) / sun[2].max(0.01);
        let vertices: Vec<_> = gulls
            .iter()
            .filter(|gull| shown(gull.position_m) || shown(gull.position_m - slope * gull.height_m))
            .flat_map(|gull| gull_vertices(gull, pixel_m))
            .collect();
        self.count = vertices.len() as u32;
        self.seen = gulls.iter().any(|gull| shown(gull.position_m));
        if vertices.len() > self.capacity {
            self.capacity = vertices.len().next_power_of_two();
            self.vertices = vertex_buffer(device, self.capacity);
        }
        if !vertices.is_empty() {
            queue.write_buffer(&self.vertices, 0, bytemuck::cast_slice(&vertices));
        }
    }

    /// The birds' vertices, for the passes that draw them.
    pub fn vertices(&self) -> (&wgpu::Buffer, u32) {
        (&self.vertices, self.count)
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, scene: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, scene, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..self.count, 0..1);
    }
}

fn vertex_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Bird vertices"),
        size: (capacity * mem::size_of::<BirdVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
