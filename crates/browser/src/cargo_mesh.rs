//! Crates and barrels, afloat and stowed, oars and broken planks, in the boats' own
//! timber.

use game::prize::Goods;
use rapier2d_f64::glamx::{Vec2 as Vector, Vec3};

use crate::BoatSpriteVertex;

/// The smooth middle of the rigging image's spar and its dark timber edge.
pub(crate) const OAK: [f32; 4] = [150.0, 852.0, 500.0, 876.0];
pub(crate) const DARK: [f32; 4] = [291.0, 585.0, 305.0, 594.0];
/// How far above the water line spray and swash keep the wood wet.
const WET_ABOVE_WATER_M: f32 = 0.07;
/// Wet wood reflects about half as much light as dry wood.
const WET_SHADE: f32 = 0.55;

/// Triangles about the middle of the piece's bottom, lying along x, whose
/// `height_m` counts from there. What floats is wet up to `wet_m`,
/// and a barrel turned by `roll_rad`.
pub(crate) fn cargo_mesh(goods: Goods, wet_m: f32, roll_rad: f32) -> Vec<BoatSpriteVertex> {
    let mut mesh = Mesh {
        vertices: Vec::new(),
        wet_m,
    };
    let [length_m, width_m, height_m] = goods.size_m().map(|size_m| size_m as f32);
    match goods {
        Goods::Crate => mesh.crate_box(length_m, width_m, height_m),
        Goods::Barrel => mesh.barrel(length_m, width_m / 2.0, roll_rad),
    }
    mesh.vertices
}

/// The dark gap between a stowed piece and what lies around it. Compromise: no
/// light is shaded inside a boat, so this stands in for the shade there.
pub(crate) fn gap_mesh(goods: Goods) -> Vec<BoatSpriteVertex> {
    const GAP_M: f32 = 0.1;
    let [length_m, width_m, _] = goods.size_m().map(|size_m| size_m as f32);
    let half = Vector::new(length_m, width_m) / 2.0 + GAP_M;
    let mut mesh = Mesh::dry();
    mesh.face(
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y)| Vec3::new(x * half.x, y * half.y, 0.01)),
        DARK,
        0.2,
    );
    mesh.vertices
}

/// An oar along x from its rowlock at the origin, blade outboard.
pub(crate) fn oar_mesh() -> Vec<BoatSpriteVertex> {
    let mut mesh = Mesh::dry();
    mesh.board(Vec3::new(-0.5, -0.02, 0.0), Vec3::new(1.4, 0.02, 0.04), 1.0);
    mesh.board(
        Vec3::new(1.4, -0.07, 0.0),
        Vec3::new(1.95, 0.07, 0.03),
        1.15,
    );
    mesh.vertices
}

/// A bite out of the rail with planks splintered inwards. The rail runs along x and
/// inboard is y.
pub(crate) fn hole_mesh(damage: f32) -> Vec<BoatSpriteVertex> {
    /// Just over the rail and the deck beside it.
    const HEIGHT_M: f32 = 0.03;
    const OUTBOARD_M: f32 = -0.06;
    const DEPTHS: [f32; 7] = [0.03, 0.55, 0.4, 1.0, 0.7, 0.85, 0.05];
    let half_m = 0.25 + 0.4 * damage;
    let deep_m = 0.2 + 0.25 * damage;
    let step_m = 2.0 * half_m / (DEPTHS.len() - 1) as f32;
    let edge = |index: usize, share: f32| {
        Vec3::new(
            step_m * index as f32 - half_m,
            share * deep_m * DEPTHS[index],
            HEIGHT_M,
        )
    };
    let outboard = |index: usize| Vec3::new(edge(index, 0.0).x, OUTBOARD_M, HEIGHT_M);
    let mut mesh = Mesh::dry();
    for index in 1..DEPTHS.len() {
        mesh.face(
            [
                outboard(index - 1),
                outboard(index),
                edge(index, 1.0),
                edge(index - 1, 1.0),
            ],
            DARK,
            0.15,
        );
        // Fresh wood shows where the planks broke.
        let (root, tip) = (edge(index, 1.15), edge(index, 0.25));
        let half_width = Vec3::new(0.02, 0.0, 0.0);
        let up = Vec3::new(0.05, 0.0, 0.02);
        mesh.face(
            [root - half_width, root + half_width, tip + up, tip + up],
            OAK,
            1.7,
        );
    }
    mesh.vertices
}

pub(crate) struct Mesh {
    pub(crate) vertices: Vec<BoatSpriteVertex>,
    wet_m: f32,
}

impl Mesh {
    pub(crate) fn dry() -> Self {
        Self {
            vertices: Vec::new(),
            wet_m: 0.0,
        }
    }

    /// A quad whose first edge follows the grain, split where it is wet.
    fn quad(&mut self, corners: [Vec3; 4], image: [f32; 4], shade: f32) {
        let [a, b, c, d] = corners;
        let wet_m = self.wet_m + WET_ABOVE_WATER_M;
        if (a.z - d.z).abs() > 1e-4 && (a.z - wet_m) * (d.z - wet_m) < 0.0 {
            let t = (wet_m - a.z) / (d.z - a.z);
            let (left, right) = (a.lerp(d, t), b.lerp(c, t));
            self.face([a, b, right, left], image, shade);
            self.face([left, right, c, d], image, shade);
        } else {
            self.face(corners, image, shade);
        }
    }

    pub(crate) fn face(
        &mut self,
        corners: [Vec3; 4],
        [left, top, right, bottom]: [f32; 4],
        shade: f32,
    ) {
        let middle_m = corners.iter().map(|corner| corner.z).sum::<f32>() / 4.0;
        let shade = if self.wet_m > 0.0 && middle_m < self.wet_m + WET_ABOVE_WATER_M {
            shade * WET_SHADE
        } else {
            shade
        };
        let uv = [[left, top], [right, top], [right, bottom], [left, bottom]];
        self.vertices
            .extend([0, 1, 2, 0, 2, 3].map(|index| BoatSpriteVertex {
                image: 1,
                position_m: Vector::new(corners[index].x, corners[index].y),
                height_m: corners[index].z,
                sail: false,
                uv: [uv[index][0] / 1024.0, uv[index][1] / 1536.0],
                shade,
                opacity: 1.0,
            }));
    }

    /// A box between two corners, without its bottom.
    pub(crate) fn board(&mut self, low: Vec3, high: Vec3, shade: f32) {
        let at = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        let (l, h) = (low, high);
        self.quad(
            [
                at(l.x, l.y, h.z),
                at(h.x, l.y, h.z),
                at(h.x, h.y, h.z),
                at(l.x, h.y, h.z),
            ],
            OAK,
            shade,
        );
        for (a, b) in [
            ((l.x, l.y), (h.x, l.y)),
            ((h.x, l.y), (h.x, h.y)),
            ((h.x, h.y), (l.x, h.y)),
            ((l.x, h.y), (l.x, l.y)),
        ] {
            self.quad(
                [
                    at(a.0, a.1, h.z),
                    at(b.0, b.1, h.z),
                    at(b.0, b.1, l.z),
                    at(a.0, a.1, l.z),
                ],
                OAK,
                shade * 0.8,
            );
        }
    }

    /// Boards with gaps on a dark inside, under two battens.
    fn crate_box(&mut self, length_m: f32, width_m: f32, height_m: f32) {
        const BOARDS: usize = 4;
        const GAP_M: f32 = 0.02;
        const BATTEN_M: f32 = 0.025;
        let half = Vector::new(length_m, width_m) / 2.0;
        let lid_m = height_m - BATTEN_M;
        self.quad(
            [
                Vec3::new(-half.x, -half.y, lid_m - 0.03),
                Vec3::new(half.x, -half.y, lid_m - 0.03),
                Vec3::new(half.x, half.y, lid_m - 0.03),
                Vec3::new(-half.x, half.y, lid_m - 0.03),
            ],
            DARK,
            0.4,
        );
        let pitch_m = (width_m + GAP_M) / BOARDS as f32;
        for board in 0..BOARDS {
            let y = -half.y + board as f32 * pitch_m;
            self.board(
                Vec3::new(-half.x, y, 0.0),
                Vec3::new(half.x, y + pitch_m - GAP_M, lid_m),
                [1.3, 1.15, 1.4, 1.2][board],
            );
        }
        for x in [-half.x, half.x - 0.09] {
            self.board(
                Vec3::new(x, -half.y - 0.01, 0.0),
                Vec3::new(x + 0.09, half.y + 0.01, height_m),
                0.7,
            );
        }
    }

    /// Staves that bulge between iron hoops, on its side.
    fn barrel(&mut self, length_m: f32, radius_m: f32, roll_rad: f32) {
        const STAVES: usize = 12;
        // Stations along the barrel, and whether a hoop begins there.
        const STATIONS: [(f32, bool); 9] = [
            (-1.0, true),
            (-0.86, false),
            (-0.5, true),
            (-0.38, false),
            (0.0, false),
            (0.38, true),
            (0.5, false),
            (0.86, true),
            (1.0, false),
        ];
        let point = |along: f32, stave: usize| {
            let angle = std::f32::consts::TAU * stave as f32 / STAVES as f32 + roll_rad;
            let r = radius_m * (1.0 - 0.18 * along * along);
            Vec3::new(
                along * length_m / 2.0,
                r * angle.cos(),
                radius_m + r * angle.sin(),
            )
        };
        for pair in STATIONS.windows(2) {
            let [(from, hoop), (to, _)] = [pair[0], pair[1]];
            for stave in 0..STAVES {
                let (image, shade) = if hoop {
                    (DARK, 0.9)
                } else {
                    (OAK, [0.62, 0.55, 0.68][stave % 3])
                };
                self.quad(
                    [
                        point(from, stave),
                        point(to, stave),
                        point(to, stave + 1),
                        point(from, stave + 1),
                    ],
                    image,
                    shade,
                );
            }
        }
        for along in [-0.97, 0.97] {
            let middle = Vec3::new(along * length_m / 2.0, 0.0, radius_m);
            for stave in 0..STAVES {
                let (a, b) = (point(along, stave), point(along, stave + 1));
                self.face([middle, a, b, middle], OAK, 0.5);
            }
        }
    }
}
