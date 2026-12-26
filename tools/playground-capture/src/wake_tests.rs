use super::*;
use browser::{WakeField, WakeFieldFrame, WakeVertex, foam_shares};

const TEXEL_M: f32 = 0.02;
const TEXELS: [u32; 2] = [2048, 256];

/// The mean widths of water the field shows covered by dense foam and by
/// film across a straight ribbon spanning it, from `vertex` at both edges and
/// along its length from `vertex.along_m`.
fn covered_widths_m(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    field: &mut WakeField,
    vertex: WakeVertex,
) -> [f32; 2] {
    let half_height_m = 0.5 * TEXELS[1] as f32 * TEXEL_M;
    let length_m = TEXELS[0] as f32 * TEXEL_M;
    let corner = |x: f32, lateral_m: f32| WakeVertex {
        clip: [x, lateral_m / half_height_m],
        lateral_m,
        along_m: vertex.along_m + 0.5 * (x + 1.0) * length_m,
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
    [0, 1].map(|channel| {
        let covered: f32 = texels
            .iter()
            .skip(channel)
            .step_by(2)
            .map(|&texel| f32::from(texel) / 255.0)
            .sum();
        covered * TEXEL_M / TEXELS[0] as f32
    })
}

// The field's net and profiles rearrange the white water a ribbon describes
// without changing its amount, as the eddies widen it and its dense foam
// leaves film: across a straight ribbon the width each covers is each
// patch's width times its share. The band and strip lie apart, so the union
// of their covers is their sum.
#[test]
fn foam_across_a_straight_ribbon_keeps_its_closed_form_amount() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let mut field = WakeField::new(&device);
    field.make_room(&device, TEXELS, 1);
    for (age_s, spread) in [(0.0, 1.0), (1.5, 1.0), (4.0, 1.3), (10.0, 2.0), (40.0, 3.5)] {
        let shares = foam_shares(age_s).map(|share| (share / spread) as f32);
        let spread = spread as f32;
        let (inner_m, width_m, strip_half_m) = (0.8, 0.1 * spread, 0.1 * spread);
        // The net's largest cells span the white water only a few times
        // across, so the ribbon is laid over several stretches of water.
        let stretches: Vec<f32> = (0..24).map(|index| 1000.0 * index as f32).collect();
        let mut covered_m = [0.0; 2];
        for &along_m in &stretches {
            let vertex = WakeVertex {
                along_m,
                band_m: [inner_m, width_m],
                band_shares: shares,
                strip_half_m,
                strip_shares: shares,
                spread,
                texel_m: TEXEL_M,
                ..Default::default()
            };
            let stretch_m = covered_widths_m(&device, &queue, &mut field, vertex);
            covered_m = [0, 1]
                .map(|channel| covered_m[channel] + stretch_m[channel] / stretches.len() as f32);
        }
        for (channel, name) in ["dense foam", "film"].iter().enumerate() {
            let expected_m = 2.0 * (width_m + strip_half_m) * shares[channel];
            assert!(
                (covered_m[channel] - expected_m).abs() < 0.03 * expected_m + 0.001,
                "{name} at {age_s} s: {} m covered against {expected_m} m",
                covered_m[channel]
            );
        }
    }
}
