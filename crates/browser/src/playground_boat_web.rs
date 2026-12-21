use crate::lantern_maps::{
    SHADOW_TEXELS, cell_bytes, face_projections, light_lists, projection_rows,
};
use crate::{ClothMotion, PlaygroundBoat};
use crate::{boat_sprites::brig_mesh, playground_boat::configuration};
use rapier2d_f64::glamx::Vec2;
use simulation::WorldGeometry;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct PlaygroundBoatDriver {
    boat: PlaygroundBoat,
    cloth: ClothMotion,
    vertices: Vec<u8>,
    batches: Vec<u32>,
    lantern_sources: Vec<u8>,
    lantern_cells: Vec<u32>,
    lantern_projections: Vec<u8>,
    wake_tracks: crate::wake::WakeTracks,
    wake: crate::wake::WakeFieldFrame,
}

#[wasm_bindgen]
impl PlaygroundBoatDriver {
    #[wasm_bindgen(constructor)]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        width: f64,
        height: f64,
        seed: u64,
        tick: u64,
        x: f64,
        y: f64,
        heading_offset_deg: f64,
        settings: &str,
    ) -> Result<Self, JsValue> {
        let geometry = WorldGeometry::new(width, height)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        let (shape, settings) = configuration(settings).map_err(JsValue::from_str)?;
        let mut boat = PlaygroundBoat::spawn_rig(
            geometry,
            seed,
            tick,
            rapier2d_f64::prelude::Vector::new(x, y),
            heading_offset_deg,
            shape,
        )
        .ok_or_else(|| {
            JsValue::from_str("No safe water nearby; pan toward the sea and try again")
        })?;
        boat.set_settings(settings).map_err(JsValue::from_str)?;
        let cloth = ClothMotion::new(&boat.scene());
        Ok(Self {
            boat,
            cloth,
            vertices: Vec::new(),
            batches: Vec::new(),
            lantern_sources: Vec::new(),
            lantern_cells: Vec::new(),
            lantern_projections: Vec::new(),
            wake_tracks: Default::default(),
            wake: crate::wake::WakeFieldFrame {
                vertices: Vec::new(),
                texels: [1, 1],
                mapping: [0.0; 4],
            },
        })
    }
    pub fn rebase(&mut self, width: f64, height: f64, seed: u64, tick: u64) -> Result<(), JsValue> {
        let geometry = WorldGeometry::new(width, height)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        self.boat.rebase(geometry, seed, tick);
        Ok(())
    }
    pub fn length_m(&self) -> f64 {
        self.boat.controller.parameters().hull.length_m
    }
    pub fn set_controller(&mut self, id: &str) -> Result<(), JsValue> {
        let (shape, settings) = configuration(id).map_err(JsValue::from_str)?;
        if shape != self.boat.controller.parameters().hull.shape {
            return Err(JsValue::from_str("Respawn to change the boat."));
        }
        self.boat.set_settings(settings).map_err(JsValue::from_str)
    }
    pub fn step(&mut self, forward: f32, turn: f32, world_x: f32, world_y: f32) {
        self.boat
            .set_player_input([forward, turn, world_x, world_y]);
        self.boat.step();
        self.cloth
            .advance(&self.boat.scene(), simulation::DT_SECONDS);
    }
    pub fn sound_motion(&self) -> Vec<f64> {
        let m = self.boat.motion();
        vec![
            m.position_m.x,
            m.position_m.y,
            m.velocity_m_s.x,
            m.velocity_m_s.y,
            m.angle_rad,
            m.angular_velocity_rad_s,
            m.sail_angle_rad,
            m.sail_angular_velocity_rad_s,
            m.rudder_angle_rad,
        ]
    }
    pub fn state(&self) -> Vec<f64> {
        let m = self.boat.motion();
        let mut values = vec![
            m.position_m.x,
            m.position_m.y,
            m.angle_rad,
            m.velocity_m_s.length(),
            m.angular_velocity_rad_s,
            self.boat.intent().forward,
            self.boat.intent().turn,
            m.sail_angle_rad,
            m.rudder_angle_rad,
            self.boat.tick() as f64,
            self.boat.environment().water_depth_m,
            self.boat.sail_canvas(),
        ];
        if let Some(rig) = self.boat.brig() {
            values.extend(rig.angles());
        }
        values
    }
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_mesh(
        &mut self,
        camera_x: f32,
        camera_y: f32,
        output_width: u32,
        output_height: u32,
        scene_height: u32,
        view_height: f32,
        camera_height_m: f32,
        time_seconds: f64,
    ) {
        let mut lights = Vec::new();
        let camera = rapier2d_f64::prelude::Vector::new(f64::from(camera_x), f64::from(camera_y));
        let footprint = crate::visual_pixel_footprint_m(view_height, scene_height);
        let (vertices, batches) = if self.boat.brig().is_some() {
            brig_mesh::vertices(
                &self.boat,
                camera,
                footprint,
                time_seconds,
                self.cloth.pose(),
            )
        } else {
            crate::boat_sprites::sprite_vertices(
                &[self.boat.scene_near_camera(camera)],
                &[self.cloth.pose()],
                self.boat.geometry,
                self.boat.seed,
                Vec2::new(camera_x, camera_y),
                (output_width, output_height),
                view_height,
                camera_height_m,
                footprint,
                time_seconds,
                Some(&mut lights),
            )
        };
        let width = crate::view_width_m(output_width as f32 / output_height as f32, view_height);
        let (geometry, seed) = (self.boat.geometry, self.boat.seed);
        self.wake_tracks.update(
            geometry,
            time_seconds,
            &["playground-boat".to_owned()],
            &[crate::wake::WakeBoat::of_scene(
                &self.boat.scene_near_camera(camera),
                geometry,
                seed,
                time_seconds,
            )],
            |boat| crate::wake::water_motion(geometry, seed, time_seconds, boat),
        );
        self.wake = self
            .wake_tracks
            .field(geometry, camera, [width, view_height], footprint);
        if let Some(light) = lights.first() {
            (self.lantern_sources, self.lantern_cells) =
                light_lists(&lights, Vec2::new(width, view_height));
            self.lantern_projections = projection_rows(&face_projections(light));
        } else {
            self.lantern_sources.clear();
            self.lantern_cells.clear();
            self.lantern_projections.clear();
        }
        self.vertices.clear();
        self.batches.clear();
        for batch in batches {
            let start = (self.vertices.len() / size_of::<crate::boat_sprites::Vertex>()) as u32;
            let source = &vertices[batch.vertices.start as usize..batch.vertices.end as usize];
            if batch.sail {
                for &index in crate::boat_asset::SAIL_INDICES.iter() {
                    self.vertices
                        .extend_from_slice(bytemuck::bytes_of(&source[usize::from(index)]));
                }
            } else if batch.quads {
                for quad in source.as_chunks::<4>().0 {
                    for index in crate::boat_asset::QUAD_INDICES {
                        self.vertices
                            .extend_from_slice(bytemuck::bytes_of(&quad[index]));
                    }
                }
            } else {
                self.vertices
                    .extend_from_slice(bytemuck::cast_slice(source));
            }
            let end = (self.vertices.len() / size_of::<crate::boat_sprites::Vertex>()) as u32;
            self.batches
                .extend([batch.image as u32, u32::from(batch.sail), start, end]);
        }
    }
    pub fn vertices(&self) -> Vec<u8> {
        self.vertices.clone()
    }
    pub fn shadow_frame(&self, camera_x: f32, camera_y: f32, time_seconds: f64) -> Vec<f32> {
        let camera = Vec2::new(camera_x, camera_y);
        let conditions = game::world_celestial_conditions(self.boat.geometry, time_seconds, camera);
        let directions = game::celestial_directions_at_height(
            self.boat.geometry,
            game::celestial_orbit(conditions),
            conditions,
            0.0,
        );
        let positions: Vec<_> = self
            .vertices
            .as_chunks::<28>()
            .0
            .iter()
            .map(|v| {
                std::array::from_fn(|i| f32::from_ne_bytes(v[i * 4..i * 4 + 4].try_into().unwrap()))
            })
            .collect();
        let mut frame = crate::boat_shadow_uniforms(
            &positions,
            [directions.0, directions.1],
            [
                self.boat.geometry.width_m() as f32,
                self.boat.geometry.height_m() as f32,
            ],
        );
        frame.wake = self.wake.mapping;
        bytemuck::cast_slice(bytemuck::bytes_of(&frame)).to_vec()
    }
    /// The wake pass's ribbons, as `WakeVertex` bytes.
    pub fn wake_vertices(&self) -> Vec<u8> {
        bytemuck::cast_slice(&self.wake.vertices).to_vec()
    }
    pub fn wake_texels(&self) -> Vec<u32> {
        self.wake.texels.to_vec()
    }
    pub fn batches(&self) -> Vec<u32> {
        self.batches.clone()
    }
    pub fn lantern_sources(&self) -> Vec<u8> {
        self.lantern_sources.clone()
    }
    pub fn lantern_cells(&self) -> Vec<u32> {
        self.lantern_cells.clone()
    }
    pub fn lantern_projections(&self) -> Vec<u8> {
        self.lantern_projections.clone()
    }
}

#[wasm_bindgen]
pub fn playground_lantern_layout() -> Vec<u32> {
    vec![
        SHADOW_TEXELS,
        (32 + size_of::<crate::lantern::LanternSource>()) as u32,
        cell_bytes(1) as u32,
    ]
}

#[wasm_bindgen]
pub fn playground_boat_shader_source() -> String {
    include_str!(concat!(env!("OUT_DIR"), "/boat-sprite.wgsl")).to_owned()
}

#[wasm_bindgen]
pub fn playground_boat_shadow_shader_source() -> String {
    include_str!("shader/boat-shadow.wgsl").to_owned()
}

#[wasm_bindgen]
pub fn playground_boat_shadow_coverage_shader_source() -> String {
    include_str!(concat!(env!("OUT_DIR"), "/boat-shadow-coverage.wgsl")).to_owned()
}

#[wasm_bindgen]
pub fn playground_wake_field_shader_source() -> String {
    include_str!("shader/wake-field.wgsl").to_owned()
}

#[wasm_bindgen]
pub fn playground_boat_composite_shader_source() -> String {
    include_str!(concat!(env!("OUT_DIR"), "/boat-composite.wgsl")).to_owned()
}

#[wasm_bindgen]
pub fn playground_boat_image_count() -> u32 {
    (crate::BOAT_IMAGES.len() + brig_mesh::IMAGES.len()) as u32
}

#[wasm_bindgen]
pub struct PlaygroundBoatImage {
    mips: Vec<crate::SpriteMip>,
}

#[wasm_bindgen]
impl PlaygroundBoatImage {
    #[wasm_bindgen(constructor)]
    pub fn new(index: u32) -> Result<Self, JsValue> {
        let bytes = crate::BOAT_IMAGES
            .into_iter()
            .chain(brig_mesh::IMAGES)
            .nth(index as usize)
            .ok_or_else(|| JsValue::from_str("Unknown boat image"))?;
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        let mut pixels = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| JsValue::from_str("Sprite too large"))?
        ];
        let info = reader
            .next_frame(&mut pixels)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        Ok(Self {
            mips: crate::sprite_mip_chain(info.width, info.height, &pixels[..info.buffer_size()]),
        })
    }
    pub fn levels(&self) -> u32 {
        self.mips.len() as u32
    }
    pub fn width(&self, level: u32) -> u32 {
        self.mips[level as usize].width
    }
    pub fn height(&self, level: u32) -> u32 {
        self.mips[level as usize].height
    }
    pub fn pixels(&self, level: u32) -> Vec<u8> {
        self.mips[level as usize].rgba.clone()
    }
}

#[wasm_bindgen]
pub fn controller_error(id: &str) -> Option<String> {
    configuration(id).err().map(str::to_owned)
}
