//! The `surf` trial of web/src/trials.ts: waves that break on sandy beaches, run
//! up the sand and leave it dark. This prepares what surf-trial-waves.wgsl draws
//! them from.
//!
//! Compromises: the surf is only drawn, so boats don't feel it; rock and reef
//! have none yet; and the light on the seabed doesn't follow it.

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};

use bytemuck::{Pod, Zeroable};
use half::f16;
use rapier2d_f64::{glamx::Vec2 as Vector, prelude::Vector as PhysicsVector};
use simulation::{TICKS_PER_SECOND, WorldGeometry};

/// Between two waves of the numbered train. Chosen: 6 to 12 s is common on open
/// coasts. Compromise: it stays the same in every weather, because a change
/// would move all the waves on their way.
const PERIOD_S: f64 = 7.0;
/// Surf's dense foam thins by e in this time. Chosen from a drone video of a
/// beach where its lace lasts 10 to 20 s.
const FOAM_S: f32 = 4.5;
/// Finer detail would not show, as the foam's flecks are added in the scene.
const FINEST_TEXEL_M: f32 = 0.05;
/// As `WAKE_FOAM_SHADOW_REACH_M` in wake.wgsl, which the scene looks beyond the
/// view.
const FOAM_SHADOW_REACH_M: f32 = 0.12;
/// Views this tall have the whole surf and none. Chosen: from there on a wave
/// is a few pixels wide.
const FADES_AT_M: [f32; 2] = [150.0, 220.0];
/// How far beyond the view water comes from and runs to.
const BEYOND_VIEW_M: f64 = 20.0;
/// Of the points where the sea's height is taken.
const SEA_SPACING_M: f64 = 128.0;
/// Flecks repeat every this many metres. Keep synchronized with
/// surf-trial-foam.wgsl and surf-trial-waves.wgsl, whose lattices fit it.
const FOAM_PATTERN_M: f64 = 2048.0;
/// As `FOAM_LATTICE_CELLS` in surf-trial-foam.wgsl.
const LATTICE_CELLS: f64 = 1024.0;

static ON: AtomicBool = AtomicBool::new(false);

/// Call before anything is built: pipelines keep the choice they were built with.
pub fn start_surf_trial() {
    ON.store(true, Ordering::Relaxed);
}

pub fn surf_trial_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// `source` as this page builds it.
pub fn surf_trial_shader(source: Cow<'_, str>) -> Cow<'_, str> {
    if surf_trial_on() {
        source
            .replace(
                "override SURF_TRIAL: bool = false;",
                "override SURF_TRIAL: bool = true;",
            )
            .into()
    } else {
        source
    }
}

/// The sea about one point, taken now and then.
struct Sea {
    taken_s: f64,
    /// How much it counts: nothing on land, where no waves stand.
    weight: f32,
    height_m: f32,
    length_m: f32,
}

/// What is known of a world's shores.
struct Shores {
    world_geometry: WorldGeometry,
    match_seed: u64,
    arrivals: game::SurfArrivals,
    /// Whether the latest view holds cells that are not worked out.
    lacking: bool,
    seas: BTreeMap<[i64; 2], Sea>,
}

thread_local! {
    /// Kept outside the renderer, as the page prepares it while the browser
    /// still builds that.
    static SHORES: RefCell<Option<Shores>> = const { RefCell::new(None) };
}

fn with_shores<T>(geometry: WorldGeometry, seed: u64, read: impl FnOnce(&mut Shores) -> T) -> T {
    SHORES.with_borrow_mut(|shores| {
        if shores
            .as_ref()
            .is_none_or(|shores| (shores.world_geometry, shores.match_seed) != (geometry, seed))
        {
            *shores = Some(Shores {
                world_geometry: geometry,
                match_seed: seed,
                arrivals: game::SurfArrivals::new(geometry, seed),
                lacking: true,
                seas: BTreeMap::new(),
            });
        }
        read(shores.as_mut().expect("made above"))
    })
}

/// Works out when waves reach the shores about a view, for as long as `more`
/// allows or until everything is there. Tells whether anything is left. Of a
/// view too tall for surf it takes the middle, so that a view that narrows finds
/// its surf there.
pub fn prepare_surf_trial(
    world_geometry: WorldGeometry,
    match_seed: u64,
    time_s: f64,
    camera_m: Vector,
    view_size_m: [f32; 2],
    mut more: impl FnMut() -> bool,
) -> bool {
    let share = (FADES_AT_M[1] / view_size_m[1]).min(1.0);
    let view_size_m = view_size_m.map(|size| share * size);
    let tide_m = game::procedural_water_height_m(world_geometry, match_seed, time_s, camera_m);
    with_shores(world_geometry, match_seed, |shores| {
        loop {
            let unfinished = shores.arrivals.step(camera_m, view_size_m, tide_m);
            if !unfinished || !more() {
                return unfinished;
            }
        }
    })
}

/// How long a page may spend on `prepare_surf_trial` in a frame: more while the
/// view itself lacks surf, as after a jump.
pub fn surf_trial_slice_ms() -> f64 {
    let lacking = SHORES.with_borrow(|shores| shores.as_ref().is_none_or(|shores| shores.lacking));
    if lacking { 4.0 } else { 0.5 }
}

/// What surf-trial-waves.wgsl reads, as `SurfFrame` there has it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct Frame {
    /// The first cell's centre from the view centre, cells per metre, and the
    /// share of their height that waves have.
    cells: [f32; 4],
    /// The field's corner from the view centre, its texels' size and the
    /// farthest a wave runs up a shore.
    field: [f32; 4],
    /// Time since the latest numbered wave set out, the time between two, the
    /// time in which foam thins by e, and the tide.
    clock: [f32; 4],
    /// Of the latest wave to set out.
    number: [i32; 4],
    /// `foam_water` of the view centre.
    water: [f32; 4],
    /// `lattice`s of the waves' variation along their crests.
    broad: [f32; 4],
    lobes: [f32; 4],
    patches: [f32; 4],
    tongues: [f32; 4],
}

/// The place in the foam's pattern of a point of the water, then the pattern's
/// metres in one of the world's: it is stretched to repeat a whole number of
/// times around the world, so its flecks join there.
fn foam_water(world_geometry: WorldGeometry, water_m: PhysicsVector) -> [f32; 4] {
    let around = world_geometry.width_m() / FOAM_PATTERN_M;
    let stretch = around.round().max(1.0) / around;
    let place = water_m * stretch;
    let place = place - FOAM_PATTERN_M * (place / FOAM_PATTERN_M).round();
    [place.x as f32, place.y as f32, stretch as f32, 0.0]
}

/// The place of a point of the world on a noise lattice of cells about
/// `cell_m` wide, then its cells per metre: whole repeats go around the world.
fn lattice(world_geometry: WorldGeometry, place_m: PhysicsVector, cell_m: f64) -> [f32; 4] {
    let repeats = world_geometry.width_m() / (LATTICE_CELLS * cell_m);
    let per_m = repeats.round().max(1.0) * LATTICE_CELLS / world_geometry.width_m();
    let [x, y] = [place_m.x, place_m.y].map(|m| (m * per_m).rem_euclid(LATTICE_CELLS) as f32);
    [x, y, per_m as f32, 0.0]
}

impl Shores {
    /// Takes the seas about a stretch of cells that are not known yet, and the
    /// oldest anew.
    fn take_seas(&mut self, corner_m: PhysicsVector, size_m: PhysicsVector, time_s: f64) {
        const LASTS_S: f64 = 2.0;
        let spacing_m = self.sea_spacing_m();
        let [xs, ys] = [(corner_m.x, size_m.x), (corner_m.y, size_m.y)].map(|(at, size)| {
            (at / spacing_m).floor() as i64 - 1..=((at + size) / spacing_m).ceil() as i64 + 1
        });
        self.seas.retain(|&[column, row], sea| {
            xs.contains(&column) && ys.contains(&row) && (time_s - sea.taken_s).abs() < 60.0
        });
        for row in ys {
            for column in xs.clone() {
                if !self.seas.contains_key(&[column, row]) {
                    let sea = self.sea(column, row, time_s);
                    self.seas.insert([column, row], sea);
                }
            }
        }
        let oldest = self
            .seas
            .iter()
            .min_by(|(_, a), (_, b)| a.taken_s.total_cmp(&b.taken_s))
            .map(|(&at, sea)| (at, sea.taken_s));
        if let Some(([column, row], taken_s)) = oldest
            && time_s - taken_s > LASTS_S
        {
            let sea = self.sea(column, row, time_s);
            self.seas.insert([column, row], sea);
        }
    }

    fn sea_spacing_m(&self) -> f64 {
        let width_m = self.world_geometry.width_m();
        width_m / (width_m / SEA_SPACING_M).round()
    }

    fn sea(&self, column: i64, row: i64, time_s: f64) -> Sea {
        let place_m = PhysicsVector::new(column as f64, row as f64) * self.sea_spacing_m();
        let place_m = PhysicsVector::from(self.world_geometry.wrap_position_m(place_m.into()));
        let ticks = time_s * TICKS_PER_SECOND as f64;
        let sample = game::procedural_world_environment_interpolated(
            self.world_geometry,
            self.match_seed,
            ticks.floor() as u64,
            ticks.fract() as f32,
            place_m.as_vec2(),
        );
        let sea = sample.wave_forcing.wind_sea();
        let swell = sample.wave_forcing.swell;
        let [wind_m2, swell_m2] =
            [sea.significant_height_m(), swell.significant_height_m].map(|m| m * m);
        let length_m = std::f64::consts::TAU
            * (wind_m2 / sea.peak_wavenumber_per_m + swell_m2 / swell.peak_wavenumber_per_m)
            / (wind_m2 + swell_m2).max(1.0e-9);
        let depth_m = sample.wave_forcing.water_depth_m;
        Sea {
            taken_s: time_s,
            weight: (depth_m / 3.0).clamp(0.0, 1.0),
            height_m: (wind_m2 + swell_m2).sqrt() as f32
                * (1.0 - sample.surface_climate.polar_ice_closure),
            length_m: length_m as f32,
        }
    }

    /// The height and length of the waves that reach a shore: those of the
    /// water about it.
    fn waves_m(&self, place_m: PhysicsVector) -> [f32; 2] {
        let at = place_m / self.sea_spacing_m();
        let (mut total, mut height_m, mut length_m) = (1.0e-6, 0.0, 0.0);
        for row in at.y.floor() as i64 - 1..=at.y.floor() as i64 + 2 {
            for column in at.x.floor() as i64 - 1..=at.x.floor() as i64 + 2 {
                let Some(sea) = self.seas.get(&[column, row]) else {
                    continue;
                };
                let away = (PhysicsVector::new(column as f64, row as f64) - at).length_squared();
                let near = (1.0 - away as f32 / 4.0).max(0.0);
                let weight = near * near * sea.weight;
                total += weight;
                height_m += weight * sea.height_m;
                length_m += weight * sea.length_m;
            }
        }
        [height_m / total, length_m / total]
    }
}

/// The farthest a wave runs up any shore. Keep synchronized with `surf_climb`
/// in surf-trial-waves.wgsl.
fn farthest_run_up_m(height_m: f32, length_m: f32) -> f32 {
    let scale_m = (height_m * length_m).sqrt();
    (1..=16)
        .map(|step| 0.01 * step as f32)
        .map(|slope| {
            let run_up_m = 1.3
                * 1.1
                * scale_m
                * (0.35 * slope + 0.5 * f32::sqrt(0.563 * slope * slope + 0.004));
            let speed_m_s = (2.0 * 9.81 * run_up_m).sqrt();
            0.5 * speed_m_s * (speed_m_s / (9.81 * slope)).min(0.5 * PERIOD_S as f32)
        })
        .fold(0.0, f32::max)
}

/// The cells about a view, which the graphics card holds.
struct Cells {
    /// The first, counted from the world's origin.
    first: [i64; 2],
    count: [usize; 2],
    taken_s: f64,
    /// Whether any wave breaks among them, and how far one can run.
    shows: bool,
    run_up_m: f32,
    lacking: bool,
    texels: [Vec<[f16; 4]>; 2],
}

impl Cells {
    fn take(shores: &Shores, first: [i64; 2], count: [usize; 2], time_s: f64, tide_m: f32) -> Self {
        // Cells about these are needed for their slope and how sandy they are.
        const AROUND: usize = 4;
        let wide = count.map(|count| count + 2 * AROUND);
        let cell_m = shores.arrivals.cell_m();
        let cells: Vec<_> = (0..wide[0] * wide[1])
            .map(|index| {
                let [column, row] =
                    [index % wide[0], index / wide[0]].map(|at| at as i64 - AROUND as i64);
                shores
                    .arrivals
                    .cell(first[0] + column, first[1] + row, tide_m)
            })
            .collect();
        // Surf ends gradually within the last sand before rock, and before cells
        // that are not worked out: by the mean over a square about each cell,
        // along rows and then along columns.
        const ACROSS: usize = 2 * AROUND + 1;
        let shares: Vec<f32> = cells
            .iter()
            .map(|cell| match cell {
                Some(cell) if cell.arrival_s.is_finite() => {
                    ((cell.sand - 0.4) / 0.3).clamp(0.0, 1.0)
                }
                _ => -1.0,
            })
            .collect();
        let along: Vec<f32> = shares
            .chunks(wide[0])
            .flat_map(|row| row.windows(ACROSS))
            .map(|near| near.iter().sum())
            .collect();
        let sand: Vec<f32> = (0..count[0] * count[1])
            .map(|index| {
                let near = (0..ACROSS).map(|row| along[index + row * count[0]]);
                near.sum::<f32>() / (ACROSS * ACROSS) as f32
            })
            .collect();
        let mut texels = [Vec::new(), Vec::new()];
        let (mut shows, mut run_up_m) = (false, 0.0f32);
        for row in 0..count[1] {
            for column in 0..count[0] {
                let at = |dx: isize, dy: isize| {
                    let column = (column + AROUND).wrapping_add_signed(dx);
                    cells[(row + AROUND).wrapping_add_signed(dy) * wide[0] + column]
                };
                let bed_m = |[dx, dy]: [isize; 2]| at(dx, dy).map_or(100.0, |cell| cell.bed_m);
                let here_m = bed_m([0, 0]);
                let here_s = at(0, 0).map_or(0.0, |cell| cell.arrival_s);
                let here_s = if here_s.is_finite() { here_s } else { 0.0 };
                let arrival_s = |[dx, dy]: [isize; 2]| {
                    at(dx, dy)
                        .map(|cell| cell.arrival_s)
                        .filter(|arrival_s| arrival_s.is_finite())
                        .unwrap_or(here_s)
                };
                // Over three rows and columns, as single cells are uneven.
                let rise = |field: &dyn Fn([isize; 2]) -> f32| {
                    let across = |along: isize| field([1, along]) - field([-1, along]);
                    let up = |along: isize| field([along, 1]) - field([along, -1]);
                    Vector::new(across(-1) + across(0) + across(1), up(-1) + up(0) + up(1))
                        / (6.0 * cell_m as f32)
                };
                let (ground, later_s) = (rise(&bed_m), rise(&arrival_s));
                let sandy = (1.5 * sand[row * count[0] + column] - 0.5).max(0.0);
                // The map lets waves cross land, and where the ground falls away
                // before them they would run out from a lee shore. It can also
                // break a front, later on one side than any wave could be.
                // Compromise: waves die down behind a sand bar too.
                let climb = ground.dot(later_s.normalize_or_zero());
                let onshore = ((climb + 0.015) / 0.012).clamp(0.0, 1.0);
                let whole = ((1.0 - later_s.length()) / 0.4).clamp(0.0, 1.0);
                let sandy = sandy * onshore * whole;
                let place_m = cell_m
                    * PhysicsVector::new(
                        (first[0] + column as i64) as f64 + 0.5,
                        (first[1] + row as i64) as f64 + 0.5,
                    );
                let [height_m, length_m] = if sandy > 0.0 {
                    shores.waves_m(place_m)
                } else {
                    [0.0, 1.0]
                };
                let height_m = sandy * height_m;
                if height_m > 0.01 && (-3.0..7.5).contains(&(tide_m - here_m)) {
                    shows = true;
                    run_up_m = run_up_m.max(farthest_run_up_m(height_m, length_m));
                }
                texels[0]
                    .push([here_s.floor(), here_s.fract(), here_m, height_m].map(f16::from_f32));
                texels[1].push([ground.x, ground.y, length_m, 0.0].map(f16::from_f32));
            }
        }
        Self {
            first,
            count,
            taken_s: time_s,
            shows,
            run_up_m,
            lacking: cells.iter().any(Option::is_none),
            texels,
        }
    }
}

/// What the scene and the drawing of a view's surf need.
pub(crate) struct SurfView {
    frame: Frame,
    texels: [u32; 2],
    /// `surf_trial` and the two fields after it in boat-shadows.wgsl.
    pub scene: [[f32; 4]; 3],
}

const CELLS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Of the texture that the wake and the surf share.
pub(crate) const FIELD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// As `SURF_COARSE` in surf-trial-waves.wgsl.
const COARSE: u32 = 4;

/// How much of the surf about a view shows.
struct Growth {
    share: f64,
    time_s: f64,
    camera_m: PhysicsVector,
}

impl Growth {
    /// Surf shows as if it had been running. Only where the page starts, wakes or
    /// jumps while some of it is `lacking`, not worked out yet, it waits for the
    /// last of that and then grows, as if a swell arrived.
    fn grow(
        &mut self,
        world_geometry: WorldGeometry,
        time_s: f64,
        camera_m: PhysicsVector,
        lacking: bool,
    ) -> f64 {
        const GROWS_S: f64 = 2.0;
        // Nobody sails this far between two frames.
        const JUMP_M: f64 = 5.0;
        let elapsed_s = time_s - self.time_s;
        let moved_m = (camera_m - self.camera_m).into();
        let moved_m = PhysicsVector::from(world_geometry.minimum_image_displacement_m(moved_m));
        self.share = if !(0.0..1.0).contains(&elapsed_s) {
            f64::from(u8::from(!lacking))
        } else if lacking && moved_m.length() > JUMP_M {
            0.0
        } else if lacking {
            self.share
        } else {
            (self.share + elapsed_s / GROWS_S).min(1.0)
        };
        self.time_s = time_s;
        self.camera_m = camera_m;
        self.share
    }
}

/// Draws the surf of a view.
pub(crate) struct SurfTrial {
    layout: wgpu::BindGroupLayout,
    find: wgpu::ComputePipeline,
    draw: wgpu::ComputePipeline,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    cells: Option<Cells>,
    growth: Growth,
    cells_texture: wgpu::Texture,
    coarse: wgpu::Texture,
    /// What the two passes read and write, for the field they were made for.
    inputs: Option<(wgpu::Texture, [wgpu::BindGroup; 2])>,
}

impl SurfTrial {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Surf shader"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    "const EVALUATE_ALL_BRANCHES = false;\n",
                    include_str!("shader/components/surf-trial-foam.wgsl"),
                    include_str!("shader/surf-trial-waves.wgsl")
                )
                .into(),
            ),
        });
        let texture = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Surf layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1, wgpu::TextureViewDimension::D2Array),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture(3, wgpu::TextureViewDimension::D2),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: FIELD_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Surf pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry_point| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            find: pipeline("surf_find"),
            draw: pipeline("surf_draw"),
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Surf sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Surf frame"),
                size: size_of::<Frame>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            cells: None,
            growth: Growth {
                share: 0.0,
                time_s: f64::NEG_INFINITY,
                camera_m: PhysicsVector::ZERO,
            },
            cells_texture: cells_texture(device, [1, 1]),
            coarse: coarse_texture(device, [1, 1]),
            inputs: None,
        }
    }

    /// What this frame's surf is drawn from, unless none shows in the view.
    #[allow(clippy::too_many_arguments)]
    pub fn view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world_geometry: WorldGeometry,
        match_seed: u64,
        time_s: f64,
        camera_m: Vector,
        view_size_m: [f32; 2],
        scene_footprint_m: f32,
    ) -> Option<SurfView> {
        /// The tide and the sea change little in this time.
        const CELLS_LAST_S: f64 = 1.0;
        /// While some cells are not worked out yet.
        const LACKING_CELLS_LAST_S: f64 = 0.25;
        let [all, none] = FADES_AT_M;
        if view_size_m[1] >= none {
            return None;
        }
        let tide_m = game::procedural_water_height_m(world_geometry, match_seed, time_s, camera_m);
        let camera_m = camera_m.as_dvec2();
        let (cells, cell_m) = with_shores(world_geometry, match_seed, |shores| {
            let cell_m = shores.arrivals.cell_m();
            // The spline reads two cells beyond the last place.
            let half_m =
                view_size_m.map(|size| 0.5 * f64::from(size) + BEYOND_VIEW_M + 2.0 * cell_m);
            let first = [camera_m.x - half_m[0], camera_m.y - half_m[1]]
                .map(|m| (m / cell_m).floor() as i64);
            let count = half_m.map(|half_m| (2.0 * half_m / cell_m).ceil() as usize + 1);
            let kept = self.cells.take().filter(|cells| {
                let last_s = if cells.lacking {
                    LACKING_CELLS_LAST_S
                } else {
                    CELLS_LAST_S
                };
                (cells.first, cells.count) == (first, count)
                    && (0.0..last_s).contains(&(time_s - cells.taken_s))
            });
            let cells = kept.unwrap_or_else(|| {
                let corner_m = cell_m * PhysicsVector::new(first[0] as f64, first[1] as f64);
                let size_m = cell_m * PhysicsVector::new(count[0] as f64, count[1] as f64);
                shores.take_seas(corner_m, size_m, time_s);
                let cells = Cells::take(shores, first, count, time_s, tide_m);
                shores.lacking = cells.lacking;
                if cells.shows {
                    self.upload(device, queue, &cells);
                }
                cells
            });
            (cells, cell_m)
        });
        let cells = self.cells.insert(cells);
        let grown = self
            .growth
            .grow(world_geometry, time_s, camera_m, cells.lacking);
        let strength = grown as f32 * ((none - view_size_m[1]) / (none - all)).min(1.0);
        if !cells.shows || strength == 0.0 {
            return None;
        }

        let texel_m = (2.0 * scene_footprint_m).max(FINEST_TEXEL_M);
        let margin_m = FOAM_SHADOW_REACH_M + texel_m;
        let texels =
            view_size_m.map(|size| ((size + 2.0 * margin_m) / texel_m).ceil().max(1.0) as u32);
        let corner_m = texels.map(|count| -0.5 * count as f32 * texel_m);
        let number = (time_s / PERIOD_S).floor();
        let water = foam_water(world_geometry, camera_m);
        let lobes = lattice(world_geometry, camera_m, 8.9);
        let first_m = [(cells.first[0], camera_m.x), (cells.first[1], camera_m.y)]
            .map(|(first, camera_m)| ((first as f64 + 0.5) * cell_m - camera_m) as f32);
        Some(SurfView {
            frame: Frame {
                cells: [first_m[0], first_m[1], (1.0 / cell_m) as f32, strength],
                field: [corner_m[0], corner_m[1], texel_m, cells.run_up_m],
                clock: [
                    (time_s - number * PERIOD_S) as f32,
                    PERIOD_S as f32,
                    FOAM_S,
                    tide_m,
                ],
                number: [number as i32, 0, 0, 0],
                water,
                broad: lattice(world_geometry, camera_m, 31.0),
                lobes,
                patches: lattice(world_geometry, camera_m, 4.8),
                tongues: lattice(world_geometry, camera_m, 5.2),
            },
            texels,
            scene: [
                [corner_m[0], corner_m[1], texel_m.recip(), 0.0],
                water,
                lobes,
            ],
        })
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, cells: &Cells) {
        let count = cells.count.map(|count| count as u32);
        let size = self.cells_texture.size();
        if [size.width, size.height] != count {
            self.cells_texture.destroy();
            self.cells_texture = cells_texture(device, count);
            self.inputs = None;
        }
        for (layer, texels) in cells.texels.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    ..self.cells_texture.as_image_copy()
                },
                bytemuck::cast_slice(texels),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(8 * count[0]),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    depth_or_array_layers: 1,
                    ..size_of_texels(count)
                },
            );
        }
    }

    /// Draws the surf beside the wake into `field`.
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &SurfView,
        field: &wgpu::Texture,
    ) {
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&view.frame));
        // One place beyond the last texel at each end.
        let coarse = view.texels.map(|count| count.div_ceil(COARSE) + 2);
        let size = self.coarse.size();
        if [size.width, size.height] != coarse {
            self.coarse.destroy();
            self.coarse = coarse_texture(device, coarse);
            self.inputs = None;
        }
        if self
            .inputs
            .as_ref()
            .is_none_or(|(made_for, _)| made_for != field)
        {
            // The first pass reads nothing where the second reads what it wrote.
            let unread = coarse_texture(device, [1, 1]);
            self.inputs = Some((
                field.clone(),
                [(&unread, &self.coarse), (&self.coarse, field)]
                    .map(|(read, written)| self.input(device, read, written)),
            ));
        }
        let (_, inputs) = self.inputs.as_ref().expect("made above");
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Surf"),
            timestamp_writes: None,
        });
        for (pipeline, input, texels) in [
            (&self.find, &inputs[0], coarse),
            (&self.draw, &inputs[1], view.texels),
        ] {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, input, &[]);
            pass.dispatch_workgroups(texels[0].div_ceil(8), texels[1].div_ceil(8), 1);
        }
    }

    fn input(
        &self,
        device: &wgpu::Device,
        read: &wgpu::Texture,
        written: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());
        let first_layer = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Surf input"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view(&self.cells_texture)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&view(read)),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&first_layer(written)),
                },
            ],
        })
    }
}

fn size_of_texels([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn cells_texture(device: &wgpu::Device, count: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Surf cells"),
        size: wgpu::Extent3d {
            depth_or_array_layers: 2,
            ..size_of_texels(count)
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: CELLS_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn coarse_texture(device: &wgpu::Device, texels: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Surf's places of rest"),
        size: size_of_texels(texels),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FIELD_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: u64 = 24301;
    const TIME_S: f64 = 525_637.0;

    fn cells(centre_m: Vector) -> Cells {
        let geometry = WorldGeometry::default();
        let view_m = [130.0, 130.0];
        let shore_m = Vector::new(-5614.0, -5640.0);
        let tide_m = game::procedural_water_height_m(geometry, SEED, TIME_S, shore_m);
        prepare_surf_trial(geometry, SEED, TIME_S, centre_m, view_m, || true);
        with_shores(geometry, SEED, |shores| {
            let cell_m = shores.arrivals.cell_m();
            let first =
                [centre_m.x, centre_m.y].map(|m| (f64::from(m) / cell_m).floor() as i64 - 12);
            let corner_m = cell_m * PhysicsVector::new(first[0] as f64, first[1] as f64);
            shores.take_seas(corner_m, PhysicsVector::splat(24.0 * cell_m), TIME_S);
            Cells::take(shores, first, [24, 24], TIME_S, tide_m)
        })
    }

    #[test]
    fn everybody_at_a_beach_has_the_same_waves() {
        // One looks down on the water and one on the land behind the beach.
        let sea = cells(Vector::new(-5614.0, -5660.0));
        let land = cells(Vector::new(-5614.0, -5620.0));
        assert!(sea.shows && land.shows);
        let rows = (land.first[1] - sea.first[1]) as usize;
        assert!((5..15).contains(&rows));
        for (from_sea, from_land) in sea.texels.iter().zip(&land.texels) {
            assert_eq!(from_sea[rows * 24..], from_land[..(24 - rows) * 24]);
        }
    }

    /// Tiles appear one by one as they are worked out.
    #[test]
    fn surf_grows_in_after_a_jump_to_a_shore_not_worked_out() {
        let geometry = WorldGeometry::default();
        let mut growth = Growth {
            share: 1.0,
            time_s: 0.0,
            camera_m: PhysicsVector::new(0.5 * geometry.width_m() - 0.05, 0.0),
        };
        let mut frame = |frame: u32, x: f64, lacking| {
            let camera_m = PhysicsVector::new(x - 0.5 * geometry.width_m(), 0.0);
            growth.grow(geometry, f64::from(frame) / 60.0, camera_m, lacking)
        };
        // A sailor who crosses the seam keeps the surf in view.
        assert_eq!(frame(1, 0.05, true), 1.0);
        assert_eq!(frame(2, 3_000.0, true), 0.0);
        assert_eq!(frame(3, 3_000.1, true), 0.0);
        let first = frame(4, 3_000.2, false);
        assert!(first > 0.0 && first < 0.1, "{first} at once");
        assert_eq!((5..200).fold(0.0, |_, at| frame(at, 3_000.2, false)), 1.0);
        // To a shore that is worked out surf has always been running.
        assert_eq!(frame(200, 6_000.0, false), 1.0);
    }

    #[test]
    fn noise_joins_at_the_worlds_seam() {
        let geometry = WorldGeometry::new(40_000.0, 40_000.0).unwrap();
        let here = PhysicsVector::new(-19_990.0, 321.0);
        let around = here + PhysicsVector::new(geometry.width_m(), 0.0);
        for cell_m in [4.8, 5.2, 8.9, 31.0] {
            let [a, b] = [here, around].map(|place_m| lattice(geometry, place_m, cell_m));
            let apart = (a[0] - b[0]).rem_euclid(LATTICE_CELLS as f32);
            assert!(
                apart.min(LATTICE_CELLS as f32 - apart) < 1.0e-2,
                "{a:?} {b:?}"
            );
        }
        let [a, b] = [here, around].map(|place_m| foam_water(geometry, place_m));
        let apart_m = (a[0] - b[0]).rem_euclid(FOAM_PATTERN_M as f32);
        assert!(
            apart_m.min(FOAM_PATTERN_M as f32 - apart_m) < 1.0e-2,
            "{a:?} {b:?}"
        );
    }
}
