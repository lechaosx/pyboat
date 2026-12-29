use game::{OPEN_WATER_GRID_NODES, OPEN_WATER_SECTORS, OpenWaterGrid};
use simulation::WorldGeometry;

use crate::field_grids::open_water_reach_m;
#[cfg(any(target_arch = "wasm32", test))]
use crate::{camera::spawn_camera_view, view_width_m};
#[cfg(any(target_arch = "wasm32", test))]
use rapier2d_f64::glamx::Vec2 as Vector;

/// The open water about the view, bound in the shaders that evaluate the sea
/// directly and in the one that bakes the ground, whose shores follow their
/// exposure; the others read it from the environment grid.
pub const OPEN_WATER_LAYOUT_ENTRY: wgpu::BindGroupLayoutEntry = wgpu::BindGroupLayoutEntry {
    binding: 33,
    visibility: wgpu::ShaderStages::FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
    ty: wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Uint,
        view_dimension: wgpu::TextureViewDimension::D2Array,
        multisampled: false,
    },
    count: None,
};

pub fn open_water_entry(view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: OPEN_WATER_LAYOUT_ENTRY.binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

/// The open water that a view's shaders read.
pub fn open_water_grid(
    world_geometry: WorldGeometry,
    match_seed: u64,
    camera_m: [f32; 2],
    view_size_m: [f32; 2],
) -> OpenWaterGrid {
    OpenWaterGrid::new(
        world_geometry,
        match_seed,
        camera_m.map(f64::from),
        open_water_reach_m(view_size_m),
    )
}

/// The most a frame works out ahead of a flight, of a millisecond or two each on
/// a desktop.
#[cfg(any(target_arch = "wasm32", test))]
const FLIGHT_TILES: usize = 2;

/// Works out open water for views to come, a camera and a height each, so that
/// none has to work out much at once. A page has a single thread, so this takes
/// its time from the frame, but not from a simulation step.
#[cfg(any(target_arch = "wasm32", test))]
fn work_ahead(
    (world_geometry, match_seed): (WorldGeometry, u64),
    aspect_ratio: f32,
    views: impl Iterator<Item = (Vector, f32)>,
    most_tiles: usize,
) {
    views
        .flat_map(|(camera_m, height_m)| {
            let view_size_m = [view_width_m(aspect_ratio, height_m), height_m];
            let grid =
                open_water_grid(world_geometry, match_seed, camera_m.to_array(), view_size_m);
            std::iter::from_fn(move || grid.work_ahead().then_some(()))
        })
        .take(most_tiles)
        .for_each(drop);
}

/// For the rest of a flight to a new boat, from its start, target and progress.
#[cfg(any(target_arch = "wasm32", test))]
pub fn work_ahead_of_flight(
    world: (WorldGeometry, u64),
    (start_m, target_m, progress): (Vector, Vector, f32),
    view_height_m: f32,
    aspect_ratio: f32,
) {
    let views = (0..=60)
        .map(|step| progress + step as f32 / 60.0)
        .take_while(|&progress| progress <= 1.0)
        .map(|progress| {
            spawn_camera_view(
                world.0,
                start_m,
                target_m,
                view_height_m,
                aspect_ratio,
                progress,
            )
        });
    work_ahead(world, aspect_ratio, views, FLIGHT_TILES);
}

/// While nobody sails: a flight can begin at any moment, and the first tenth of
/// a long one already needs most of its wide views.
#[cfg(any(target_arch = "wasm32", test))]
pub fn work_ahead_of_take_off(
    world: (WorldGeometry, u64),
    camera_m: Vector,
    view_height_m: f32,
    aspect_ratio: f32,
) {
    // Views need the most tiles just before their nodes stand farther apart, which
    // four steps a doubling meet closely enough on a screen of any shape.
    let views = (0..=40).map(|step| (camera_m, view_height_m * 2.0_f32.powf(step as f32 / 4.0)));
    work_ahead(world, aspect_ratio, views, FLIGHT_TILES);
}

/// While the player sails, for the sea about to come into view.
#[cfg(any(target_arch = "wasm32", test))]
pub fn work_ahead_of_boat(
    world: (WorldGeometry, u64),
    camera_m: Vector,
    view_height_m: f32,
    aspect_ratio: f32,
) {
    const AHEAD_M: f32 = 160.0;
    let view = (camera_m, view_height_m + AHEAD_M);
    work_ahead(world, aspect_ratio, std::iter::once(view), 1);
}

/// Columns, rows and layers: the sectors, then their means.
pub const OPEN_WATER_TEXTURE_SIZE: [u32; 3] = [
    OPEN_WATER_GRID_NODES as u32,
    OPEN_WATER_GRID_NODES as u32,
    OPEN_WATER_SECTORS as u32 + 1,
];

/// The texture of the grid shown.
pub struct OpenWaterTexture {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    shown: Option<OpenWaterGrid>,
}

impl OpenWaterTexture {
    pub fn new(device: &wgpu::Device) -> Self {
        let [width, height, depth_or_array_layers] = OPEN_WATER_TEXTURE_SIZE;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Open water"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg16Uint,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self {
            texture,
            view,
            shown: None,
        }
    }

    pub fn show(&mut self, queue: &wgpu::Queue, grid: OpenWaterGrid) {
        if self.shown == Some(grid) {
            return;
        }
        let size = self.texture.size();
        queue.write_texture(
            self.texture.as_image_copy(),
            bytemuck::cast_slice(&grid.shares()),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: Some(size.height),
            },
            size,
        );
        self.shown = Some(grid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay_view_height_m;

    /// A sailing player's frame finds its open water worked out, and so does the
    /// boat's step.
    #[test]
    fn a_sailing_view_finds_its_open_water_worked_out() {
        let world = (WorldGeometry::default(), 0x5a11);
        let camera_m = |frame: i32| Vector::new(8.0 / 60.0 * frame as f32, 2_000.0);
        let view_size_m = [view_width_m(16.0 / 9.0, 15.0), 15.0];
        for frame in 0..20_000 {
            let camera_m = camera_m(frame);
            work_ahead_of_boat(world, camera_m, 15.0, 16.0 / 9.0);
            let grid = open_water_grid(world.0, world.1, camera_m.to_array(), view_size_m);
            // The first view of all has nothing to come from.
            assert!(
                !grid.work_ahead() || frame < 10,
                "frame {frame} lacks a tile"
            );
        }
    }

    /// A page that had the menu open for a second works out little open water in
    /// any frame of a flight, on a wide screen and on an upright phone.
    #[test]
    fn flights_to_a_boat_work_out_little_open_water_at_once() {
        for aspect_ratio in [16.0 / 9.0, 9.0 / 19.5] {
            let view_height_m = gameplay_view_height_m(aspect_ratio, 15.0);
            for number in 14..20_u64 {
                let world = (WorldGeometry::default(), 0xf11e + number);
                let start_m = Vector::new(9_370.0 * number as f32, 2_000.0);
                let target_m = start_m + 10_000.0 * Vector::from_angle(number as f32);
                for _ in 0..60 {
                    work_ahead_of_take_off(world, start_m, view_height_m, aspect_ratio);
                }
                for frame in 1..=120 {
                    let progress = frame as f32 / 120.0;
                    let flight = (start_m, target_m, progress);
                    work_ahead_of_flight(world, flight, view_height_m, aspect_ratio);
                    let (camera_m, height_m) = spawn_camera_view(
                        world.0,
                        start_m,
                        target_m,
                        view_height_m,
                        aspect_ratio,
                        progress,
                    );
                    let view_size_m = [view_width_m(aspect_ratio, height_m), height_m];
                    let grid = open_water_grid(world.0, world.1, camera_m.to_array(), view_size_m);
                    let tiles = std::iter::from_fn(|| grid.work_ahead().then_some(())).count();
                    assert!(
                        tiles <= 1,
                        "flight {number} at {aspect_ratio}: frame {frame} lacks {tiles} tiles"
                    );
                }
            }
        }
    }
}
