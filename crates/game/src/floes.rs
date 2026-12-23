//! The floes sea ice breaks into.
//!
//! Cracks split the ice again and again: bricks a kilometre across, shaken out
//! of line by noise, are each cut in two across their longer side, and most
//! pieces are cut again. A piece stops being cut with the same chance at every
//! size, so the number of floes larger than a size falls as its power -1.6,
//! near the -1.7 to -2.5 of the Beaufort Sea in summer (Rothrock and Thorndike
//! 1984, J. Geophys. Res. 89), and cracks end on older cracks, as fractures
//! do.
//!
//! The pattern never changes. As the water warms, more of its cracks open and
//! widen, and floes shrink and round off until none are left.
//!
//! Compromise: floes neither drift nor turn, and the same ones form every year.
//!
//! `crates/browser/src/shader/components/sea-ice.wgsl` mirrors this module.

use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

use crate::{
    LATTICE_KEY_MULTIPLIERS, field_wrapped_x_m, hash32, noise_key, terrain_simplex_noise_2d,
};

const FLOE_WARP_NOISE_FIELD: u32 = 24;
const FLOE_CRACK_NOISE_FIELD: u32 = 26;

const BRICK_SIZE_M: f32 = 1024.0;
const SMALLEST_FLOE_M: f32 = 2.5;
/// The chance that a floe is never cut, at each size below `LARGEST_FLOE_M`.
const WHOLE_FLOE_SHARE: f32 = 0.13;
const LARGEST_FLOE_M: f32 = 240.0;
/// How far a crack opens over one unit of openness, per size of the piece it
/// cut.
const CRACK_WIDENING: f32 = 0.22;
/// Up to eight corners are cut once more, which adds one.
const MOST_CORNERS: usize = 9;

/// The openness from which every floe has melted.
pub(crate) const OPEN_WATER: f32 = 2.0;

/// A piece of ice between cracks around the point asked about, its origin.
struct Piece {
    corners: [Vector; MOST_CORNERS],
    /// Of the crack from each corner to the next: the openness at which it
    /// opens and how far it then widens per unit.
    opens: [f32; MOST_CORNERS],
    widens_m: [f32; MOST_CORNERS],
    count: usize,
}

/// The openness, from 0 for closed ice to `OPEN_WATER`, up to which ice covers
/// `position_m`.
pub(crate) fn floe_openness(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> f32 {
    let warped = position_m + warp_m(world_geometry, match_seed, position_m);
    let key = noise_key(match_seed, FLOE_CRACK_NOISE_FIELD, 0);
    let columns = (world_geometry.width_m() as f32 / BRICK_SIZE_M)
        .floor()
        .max(1.0);
    let width_m = world_geometry.width_m() as f32 / columns;
    let row = (warped.y / BRICK_SIZE_M).floor();
    let row_hash =
        |row: f32| hash32(key ^ (row as i32 as u32).wrapping_mul(LATTICE_KEY_MULTIPLIERS[1]));
    let across = field_wrapped_x_m(world_geometry, warped.x)
        .rem_euclid(world_geometry.width_m() as f32)
        / width_m
        - unit(hash32(row_hash(row)));
    let column = across.floor();
    let column_hash = |column: f32| {
        let wrapped = (column as i32).rem_euclid(columns as i32) as u32;
        hash32(row_hash(row) ^ wrapped.wrapping_mul(LATTICE_KEY_MULTIPLIERS[0]))
    };
    let point = Vector::new((across - column) * width_m, warped.y - row * BRICK_SIZE_M);

    let mut piece = Piece {
        corners: [-point; MOST_CORNERS],
        opens: [0.0; MOST_CORNERS],
        widens_m: [0.3 * CRACK_WIDENING * BRICK_SIZE_M; MOST_CORNERS],
        count: 4,
    };
    piece.corners[1].x += width_m;
    piece.corners[2] += Vector::new(width_m, BRICK_SIZE_M);
    piece.corners[3].y += BRICK_SIZE_M;
    for (index, hash) in [
        row_hash(row),
        column_hash(column + 1.0),
        row_hash(row + 1.0),
        column_hash(column),
    ]
    .into_iter()
    .enumerate()
    {
        piece.opens[index] = crack_opens(hash, BRICK_SIZE_M);
    }
    let mut hash = hash32(column_hash(column) ^ 1);
    let (mut center, mut size_m);
    loop {
        let area_m2;
        (center, area_m2) = centroid(&piece);
        size_m = area_m2.max(1e-6).sqrt();
        if piece.count == MOST_CORNERS
            || size_m < SMALLEST_FLOE_M * (1.0 + 1.2 * unit(hash32(hash ^ 1)))
            || (size_m < LARGEST_FLOE_M && unit(hash32(hash ^ 2)) < WHOLE_FLOE_SHARE)
        {
            break;
        }
        let across_crack = crack_normal(&piece, center, unit(hash32(hash ^ 3)));
        let offset = across_crack.dot(center) + 0.45 * (unit(hash32(hash ^ 4)) - 0.5) * size_m;
        let side = if offset <= 0.0 { 1.0 } else { -1.0 };
        piece = cut(
            &piece,
            side * across_crack,
            side * offset,
            crack_opens(hash32(hash ^ 5), size_m),
            CRACK_WIDENING * size_m,
        );
        hash = hash32(hash ^ if side > 0.0 { 6 } else { 7 });
    }

    // The distance inside the floe's rounded rim.
    let rounding_m = 0.10 * size_m;
    let near: f32 = edges(&piece)
        .map(|(_, start, inward)| libm::expf(-(-inward.dot(start)).max(0.0) / rounding_m))
        .sum();
    let inside = -rounding_m * libm::logf(near) / size_m;

    // A smooth minimum over the cracks around the floe, its worn rim and its
    // own melting. Wear takes the corners first, as they have water on two
    // sides. No point lies deeper than 0.364 inside, as in the middle of a
    // regular pentagon, so all ice melts below `OPEN_WATER`.
    const CRACK_BLEND: f32 = 0.06;
    let wears = 0.15 + 0.35 * unit(hash32(hash ^ 11)) + inside / 0.12;
    let melts = 0.35 + 0.65 * unit(hash32(hash ^ 8)) + inside / 0.37;
    // Now and then a small floe drifts out into a lead, so its sides fray.
    let strays = 0.5 * unit(hash32(hash ^ 12)).powi(3);
    let mut weight = libm::expf(-wears / CRACK_BLEND) + libm::expf(-melts / CRACK_BLEND);
    for (index, start, inward) in edges(&piece) {
        // A widening lead swallows small floes whole, from the rim inwards,
        // instead of cutting through them.
        let relative_size = (CRACK_WIDENING * size_m / piece.widens_m[index]).min(1.0);
        let sliced = relative_size * relative_size;
        let distance_m = (-inward.dot(start)).max(0.0);
        let center_m = inward.dot(center - start);
        let opens = piece.opens[index]
            + (center_m + sliced * (distance_m - center_m)) / piece.widens_m[index]
            + (1.0 - sliced) * (inside / 1.2 + strays);
        weight += libm::expf(-opens / CRACK_BLEND);
    }
    -CRACK_BLEND * libm::logf(weight)
}

/// Each edge's index, start and inward direction.
fn edges(piece: &Piece) -> impl Iterator<Item = (usize, Vector, Vector)> + '_ {
    (0..piece.count).filter_map(|index| {
        let start = piece.corners[index];
        let edge = piece.corners[(index + 1) % piece.count] - start;
        let length_m = edge.length();
        (length_m >= 1e-3).then(|| (index, start, edge.perp() / length_m))
    })
}

fn unit(hash: u32) -> f32 {
    (hash >> 8) as f32 / 16_777_216.0
}

/// Bends the cracks and frays them at every scale.
fn warp_m(world_geometry: WorldGeometry, match_seed: u64, position_m: Vector) -> Vector {
    let mut warp = Vector::ZERO;
    let mut wavelength_m = 700.0;
    let mut amplitude_m = 35.0;
    for octave in 0..6 {
        let noise = |octave| {
            terrain_simplex_noise_2d(
                world_geometry,
                noise_key(match_seed, FLOE_WARP_NOISE_FIELD, octave),
                position_m,
                wavelength_m,
            )
        };
        warp += amplitude_m * Vector::new(noise(octave), noise(octave + 8));
        wavelength_m *= 0.5;
        amplitude_m *= if octave == 0 { 0.45 } else { 0.52 };
    }
    warp
}

/// The openness at which a crack across a piece `size_m` wide opens. Long
/// cracks open first.
fn crack_opens(hash: u32, size_m: f32) -> f32 {
    let first = 0.37 - 0.25 * (size_m / BRICK_SIZE_M).min(1.0).sqrt();
    first + 0.8 * (1.0 - first) * unit(hash)
}

fn centroid(piece: &Piece) -> (Vector, f32) {
    let mut center = Vector::ZERO;
    let mut twice_area = 0.0;
    for index in 0..piece.count {
        let start = piece.corners[index];
        let end = piece.corners[(index + 1) % piece.count];
        let cross = start.perp_dot(end);
        twice_area += cross;
        center += cross * (start + end);
    }
    (center / (3.0 * twice_area), 0.5 * twice_area)
}

/// The direction across the next crack: along the piece's longer axis, turned
/// by up to about 24° either way.
fn crack_normal(piece: &Piece, center: Vector, turn: f32) -> Vector {
    let (mut difference, mut product) = (0.0, 0.0);
    for corner in &piece.corners[..piece.count] {
        let offset = *corner - center;
        difference += offset.x * offset.x - offset.y * offset.y;
        product += 2.0 * offset.x * offset.y;
    }
    // Half the angle whose cosine and sine are in proportion to these.
    let cosine = difference / Vector::new(difference, product).length().max(1e-6);
    let long = Vector::new(
        (0.5 + 0.5 * cosine).max(0.0).sqrt(),
        (0.5 - 0.5 * cosine).max(0.0).sqrt() * if product < 0.0 { -1.0 } else { 1.0 },
    );
    (long + 0.9 * (turn - 0.5) * long.perp()).normalize()
}

/// The part of `piece` where `normal` · p ≥ `offset`, bounded there by a crack
/// that opens at `opens` and widens by `widens_m`.
fn cut(piece: &Piece, normal: Vector, offset: f32, opens: f32, widens_m: f32) -> Piece {
    let mut part = Piece {
        corners: [Vector::ZERO; MOST_CORNERS],
        opens: [0.0; MOST_CORNERS],
        widens_m: [0.0; MOST_CORNERS],
        count: 0,
    };
    let mut push = |corner, opens, widens_m| {
        part.corners[part.count] = corner;
        part.opens[part.count] = opens;
        part.widens_m[part.count] = widens_m;
        part.count += 1;
    };
    for index in 0..piece.count {
        let start = piece.corners[index];
        let end = piece.corners[(index + 1) % piece.count];
        let start_side = normal.dot(start) - offset;
        let end_side = normal.dot(end) - offset;
        let crossing = start + (end - start) * (start_side / (start_side - end_side));
        if start_side >= 0.0 {
            push(start, piece.opens[index], piece.widens_m[index]);
            if end_side < 0.0 {
                push(crossing, opens, widens_m);
            }
        } else if end_side >= 0.0 {
            push(crossing, piece.opens[index], piece.widens_m[index]);
        }
    }
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_ice_outlasts_open_water() {
        let world = WorldGeometry::default();
        for seed in [10, 0x5eed] {
            for index in 0..60_000_u32 {
                let position_m = Vector::new(
                    64_000.0 * (unit(hash32(2 * index)) - 0.5),
                    64_000.0 * (unit(hash32(2 * index + 1)) - 0.5),
                );
                let openness = floe_openness(world, seed, position_m);
                assert!(
                    openness <= OPEN_WATER,
                    "seed {seed}: ice up to {openness} at {position_m}",
                );
            }
        }
    }
}
