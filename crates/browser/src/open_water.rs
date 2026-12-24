use simulation::WorldGeometry;

/// The open-water map's binding in the shaders that evaluate the sea directly
/// and in the one that bakes the ground, whose shores follow their exposure;
/// the others read it from the environment grid.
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

/// The texture's columns, rows and layers, and its texels: the map's sectors,
/// then a layer with their means.
pub fn open_water_texels(map: &game::OpenWaterMap) -> ([usize; 3], Vec<[u16; 2]>) {
    let [columns, rows, sectors] = map.size();
    let cells = columns * rows;
    let mut sums = vec![[0_u32; 2]; cells];
    for sector in map.shares().chunks(cells) {
        for (sum, shares) in sums.iter_mut().zip(sector) {
            sum[0] += u32::from(shares[0]);
            sum[1] += u32::from(shares[1]);
        }
    }
    let mut texels = map.shares().to_vec();
    texels.extend(
        sums.iter()
            .map(|sum| sum.map(|sum| (sum / sectors as u32) as u16)),
    );
    ([columns, rows, sectors + 1], texels)
}

/// The world's `open_water_texels` as a texture.
pub fn open_water_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world_geometry: WorldGeometry,
    match_seed: u64,
) -> wgpu::TextureView {
    let map = game::open_water_map(world_geometry, match_seed);
    let (size, texels) = open_water_texels(&map);
    let [width, height, depth_or_array_layers] = size.map(|count| count as u32);
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Open water map"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rg16Uint,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * width),
            rows_per_image: Some(height),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}
