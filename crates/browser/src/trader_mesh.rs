//! The trader's coaster at anchor: sails furled, cargo on the hatch.

use game::salvage::Goods;
use rapier2d_f64::glamx::{Vec2 as Vector, Vec3};

use crate::{
    BoatSpriteVertex,
    cargo_mesh::{CANVAS, DARK, Mesh, OAK, cargo_mesh},
};

/// The rail amidships above the keel, and the keel below the water.
pub(crate) const SHEER_ABOVE_KEEL_M: f32 = 1.9;
pub(crate) const DRAFT_M: f32 = 0.9;

const DECK_BELOW_SHEER_M: f32 = 0.35;
/// From stern to stem: how far forward, half the beam, and the rail's rise.
const STATIONS_M: [[f32; 3]; 10] = [
    [-5.0, 1.1, 0.18],
    [-4.5, 1.36, 0.14],
    [-3.0, 1.62, 0.05],
    [-1.0, 1.7, 0.0],
    [1.0, 1.68, 0.0],
    [2.5, 1.45, 0.06],
    [3.5, 1.05, 0.13],
    [4.3, 0.58, 0.2],
    [4.8, 0.2, 0.25],
    [5.0, 0.03, 0.27],
];

/// The furled sail along the boom: how far forward, and half its width.
const FURLED_SAIL_M: [[f32; 2]; 13] = [
    [-4.5, 0.06],
    [-3.95, 0.14],
    [-3.4, 0.09],
    [-2.85, 0.18],
    [-2.3, 0.11],
    [-1.75, 0.2],
    [-1.2, 0.12],
    [-0.65, 0.21],
    [-0.1, 0.12],
    [0.45, 0.21],
    [1.0, 0.12],
    [1.5, 0.19],
    [2.0, 0.1],
];

/// Triangles about the middle of the hull, forward along x, whose `height_m`
/// counts from the rail amidships.
pub(crate) fn trader_mesh() -> Vec<BoatSpriteVertex> {
    let mut mesh = Mesh::dry();
    mesh.hull();
    mesh.fittings();
    let mut vertices = mesh.vertices;
    let hatch_m = -DECK_BELOW_SHEER_M + 0.3;
    for (goods, x, y, z, angle_rad) in [
        (Goods::Crate, -1.1, 0.42, 0.0, 0.05_f32),
        (Goods::Crate, -1.05, -0.35, 0.0, -0.1),
        (Goods::Crate, -1.0, 0.05, 0.45, 0.3),
        (Goods::Barrel, -0.1, 0.5, 0.0, 1.5),
        (Goods::Barrel, 0.45, 0.45, 0.0, 1.62),
        (Goods::Barrel, 0.0, -0.45, 0.0, 1.57),
        (Goods::Crate, 0.75, -0.4, 0.0, 0.15),
    ] {
        let along = Vector::from_angle(angle_rad);
        vertices.extend(cargo_mesh(goods, 0.0, 0.0).into_iter().map(|mut vertex| {
            vertex.position_m = along.rotate(vertex.position_m) + Vector::new(x, y);
            vertex.height_m += hatch_m + z;
            vertex
        }));
    }
    vertices
}

impl Mesh {
    fn hull(&mut self) {
        const RAIL_M: f32 = 0.13;
        const WALE_M: f32 = 0.2;
        const PLANKS: usize = 14;
        let at = |[x, half_beam_m, rise_m]: [f32; 3], share: f32, inset_m: f32, z: f32| {
            Vec3::new(x, share * (half_beam_m - inset_m).max(0.0), rise_m + z)
        };
        for pair in STATIONS_M.windows(2) {
            let (aft, fore) = (pair[0], pair[1]);
            for side in [-1.0, 1.0] {
                // From the wale down past the water line the hull is painted dark.
                let mut strake = |inset: [f32; 2], z: [f32; 2], image: [f32; 4], shade: f32| {
                    self.face(
                        [
                            at(aft, side, inset[0], z[0]),
                            at(fore, side, inset[0], z[0]),
                            at(fore, side, inset[1], z[1]),
                            at(aft, side, inset[1], z[1]),
                        ],
                        image,
                        shade,
                    );
                };
                strake([0.0, 0.25], [-WALE_M, -1.7], DARK, 0.8);
                strake([0.0, 0.0], [0.0, -WALE_M], OAK, 0.6);
                strake([RAIL_M, RAIL_M], [0.0, -DECK_BELOW_SHEER_M], OAK, 0.45);
                strake([0.0, RAIL_M], [0.0, 0.0], OAK, 1.1);
            }
            for plank in 0..PLANKS {
                let [from, to] =
                    [plank, plank + 1].map(|edge| 2.0 * edge as f32 / PLANKS as f32 - 1.0);
                let deck_m = -DECK_BELOW_SHEER_M;
                self.face(
                    [
                        at(aft, from, RAIL_M, deck_m),
                        at(fore, from, RAIL_M, deck_m),
                        at(fore, to, RAIL_M, deck_m),
                        at(aft, to, RAIL_M, deck_m),
                    ],
                    OAK,
                    [0.84, 0.74, 0.8][plank % 3],
                );
            }
        }
        // The transom.
        let [stern, ..] = STATIONS_M;
        self.face(
            [
                at(stern, 1.0, 0.0, 0.0),
                at(stern, -1.0, 0.0, 0.0),
                at(stern, -1.0, 0.25, -1.7),
                at(stern, 1.0, 0.25, -1.7),
            ],
            OAK,
            0.5,
        );
        self.board(
            Vec3::new(stern[0], -stern[1], stern[2] - DECK_BELOW_SHEER_M),
            Vec3::new(stern[0] + RAIL_M, stern[1], stern[2]),
            1.1,
        );
    }

    fn fittings(&mut self) {
        let deck_m = -DECK_BELOW_SHEER_M;
        // The hatch, of boards laid across.
        const BOARDS: usize = 9;
        for board in 0..BOARDS {
            let x = -1.6 + 3.1 * board as f32 / BOARDS as f32;
            self.board(
                Vec3::new(x, -0.95, deck_m),
                Vec3::new(x + 0.32, 0.95, deck_m + 0.3),
                [0.6, 0.52, 0.56][board % 3],
            );
        }
        // The cabin with its companionway.
        self.board(
            Vec3::new(-4.1, -0.95, deck_m),
            Vec3::new(-2.3, 0.95, deck_m + 0.75),
            1.05,
        );
        let roof_m = deck_m + 0.76;
        self.face(
            [
                Vec3::new(-2.9, -0.35, roof_m),
                Vec3::new(-2.3, -0.35, roof_m),
                Vec3::new(-2.3, 0.35, roof_m),
                Vec3::new(-2.9, 0.35, roof_m),
            ],
            DARK,
            0.4,
        );
        // Fenders over both sides.
        for x in [-3.0, -1.5, 0.0, 1.5] {
            for (inner, outer) in [(1.55, 1.85), (-1.85, -1.55)] {
                self.board(
                    Vec3::new(x - 0.13, inner, -0.8),
                    Vec3::new(x + 0.13, outer, -0.12),
                    0.45,
                );
            }
        }
        // Bowsprit, mast, and the boom under its furled sail.
        self.board(Vec3::new(4.4, -0.07, 0.2), Vec3::new(6.4, 0.07, 0.34), 0.9);
        self.board(Vec3::new(2.1, -0.1, deck_m), Vec3::new(2.3, 0.1, 8.5), 0.9);
        self.board(Vec3::new(-4.7, -0.06, 1.5), Vec3::new(2.1, 0.06, 1.62), 0.8);
        // The sail, lashed where the roll is thin.
        const FOOT_M: f32 = 1.62;
        for (section, pair) in FURLED_SAIL_M.windows(2).enumerate() {
            let [aft, fore] = [pair[0], pair[1]];
            let at = |[x, half_m]: [f32; 2], across: f32, up: f32| {
                Vec3::new(x, across * half_m, FOOT_M + up * half_m)
            };
            for [from, to] in [
                [[-1.0, 0.0], [-0.8, 1.0]],
                [[-0.8, 1.0], [0.0, 1.5]],
                [[0.0, 1.5], [0.8, 1.0]],
                [[0.8, 1.0], [1.0, 0.0]],
            ] {
                self.face(
                    [
                        at(aft, from[0], from[1]),
                        at(fore, from[0], from[1]),
                        at(fore, to[0], to[1]),
                        at(aft, to[0], to[1]),
                    ],
                    CANVAS,
                    [0.9, 0.82][section % 2],
                );
            }
        }
    }
}
