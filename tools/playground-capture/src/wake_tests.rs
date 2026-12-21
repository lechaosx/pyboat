use super::*;
use browser::{WakeField, WakeFieldFrame, WakeVertex};

const TEXEL_M: f32 = 0.02;
const TEXELS: [u32; 2] = [2048, 256];

/// The mean width of water the field shows covered across a straight
/// ribbon spanning it, from `vertex` at both edges and along its length.
fn covered_width_m(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    field: &mut WakeField,
    vertex: WakeVertex,
) -> f32 {
    let half_height_m = 0.5 * TEXELS[1] as f32 * TEXEL_M;
    let length_m = TEXELS[0] as f32 * TEXEL_M;
    let corner = |x: f32, lateral_m: f32| WakeVertex {
        clip: [x, lateral_m / half_height_m],
        lateral_m,
        along_m: 0.5 * (x + 1.0) * length_m,
        ..vertex
    };
    let reach_m = 0.95 * half_height_m;
    let [a, b, c, d] = [
        corner(-1.0, reach_m),
        corner(-1.0, -reach_m),
        corner(1.0, reach_m),
        corner(1.0, -reach_m),
    ];
    let frame = WakeFieldFrame {
        vertices: vec![a, b, c, b, d, c],
        texels: TEXELS,
        mapping: [0.0; 4],
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    field.encode(device, queue, &mut encoder, &frame);
    let texels = read_texture(device, queue, encoder, field.texture()).unwrap();
    let covered: f32 = texels.iter().map(|&texel| f32::from(texel) / 255.0).sum();
    covered * TEXEL_M / TEXELS[0] as f32
}

// The field's holes and fading edges rearrange the white water a ribbon
// describes without changing its amount: across a straight ribbon the
// covered width is each band's width times its white share. The bands lie
// apart, so the union of their covers is their sum.
#[test]
fn foam_across_a_straight_ribbon_keeps_its_closed_form_amount() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let mut field = WakeField::new(&device);
    for (band_cover, strip_cover) in [(1.0, 0.8), (0.6, 0.3), (0.25, 0.1), (0.05, 0.02)] {
        let (inner_m, width_m, strip_half_m) = (0.75, 0.33, 0.3);
        let vertex = WakeVertex {
            band: [inner_m, width_m, band_cover],
            strip: [strip_half_m, strip_cover],
            texel_m: TEXEL_M,
            ..Default::default()
        };
        let expected_m = 2.0 * width_m * band_cover + 2.0 * strip_half_m * strip_cover;
        let covered_m = covered_width_m(&device, &queue, &mut field, vertex);
        assert!(
            (covered_m - expected_m).abs() < 0.05 * expected_m + 0.004,
            "shares {band_cover}, {strip_cover}: {covered_m} m covered against {expected_m} m"
        );
    }
}
