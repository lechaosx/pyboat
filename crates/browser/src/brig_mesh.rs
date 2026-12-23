use std::f32::consts::{FRAC_PI_2, PI};

use game::{Waterplane, brig};
use rapier2d_f64::glamx::{Rot2 as Rotation, Vec2 as Vector, Vec3};
use rapier2d_f64::prelude::Vector as PhysicsVector;

use super::{AFLOAT, SpriteBatch, Vertex};
use crate::{
    BOAT_IMAGES, ClothPose, DrawnBoatPose, PlaygroundBoat, Windsock,
    boat_asset::{drawn_hull_pose, rope},
    playground_boat::BRIG_WINDSOCK_STATION_M,
    tilted_by_deck, windsock_mesh_with_cloth,
};

pub(crate) const IMAGES: [&[u8]; 3] = [
    include_bytes!("../assets/brig-hull-painted.png"),
    include_bytes!("../assets/brig-sail-painted.png"),
    include_bytes!("../assets/brig-rudder-painted.png"),
];

#[path = "brig_deck.rs"]
mod deck;

#[derive(Clone, Copy)]
enum Finish {
    Oak,
    Bronze,
    Dark,
    Teal,
}

impl Finish {
    fn uv(self, u: f32, v: f32) -> Vector {
        let [lo, hi] = match self {
            Self::Oak => [[145.0, 853.0], [436.0, 873.0]],
            Self::Bronze => [[222.0, 252.0], [238.0, 265.0]],
            Self::Dark => [[291.0, 585.0], [305.0, 594.0]],
            Self::Teal => [[144.0, 263.0], [160.0, 271.0]],
        };
        let lo = Vector::from_array(lo);
        (lo + (Vector::from_array(hi) - lo) * Vector::new(u, v)) / Vector::new(1024.0, 1536.0)
    }
}

const CANVAS: [Vector; 2] = [
    Vector::new(11.0 / 1024.0, 29.0 / 662.0),
    Vector::new(1013.0 / 1024.0, 633.0 / 662.0),
];
const SOCK_HEIGHT_M: f32 = 3.0;
const BOWSPRIT_TIP_M: Vector = Vector::new(brig::BOWSPRIT_TIP_XZ_M[0] as f32, 0.0);
const BOWSPRIT_HEIGHT_M: f32 = brig::BOWSPRIT_TIP_XZ_M[1] as f32;
const FOREMAST_HEIGHT_M: f32 = brig::FOREMAST_HEIGHT_M as f32;
const YARD_TRUSS_M: f32 = 0.85;
const SAIL_DROP_M: f32 = 5.85;

#[derive(Clone, Copy)]
enum Material {
    Deck,
    Rig,
    Sail,
    Rudder,
}

struct Mesh {
    parts: [Vec<Vertex>; 4],
    pose: DrawnBoatPose,
    heading: Rotation,
    offset_m: Vector,
}

impl Mesh {
    fn vertex(
        &mut self,
        material: Material,
        position_m: Vector,
        height_m: f32,
        uv: Vector,
        shade: f32,
        coverage: f32,
    ) {
        let (point, height_m) = tilted_by_deck(
            self.heading.transform_vector(position_m),
            height_m,
            self.pose.deck_slope,
        );
        let point = self.offset_m + point;
        self.parts[material as usize].push(Vertex {
            position: [point.x, point.y, self.pose.sheer_m + height_m],
            color: [uv.x, uv.y, -shade],
            coverage_or_projected_sheer_m: coverage,
            foundering: AFLOAT,
        });
    }

    fn quad(&mut self, material: Material, points: [(Vector, f32, Vector); 4], shade: f32) {
        for index in [0, 1, 2, 0, 2, 3] {
            let (point, height, uv) = points[index];
            self.vertex(material, point, height, uv, shade, 1.0);
        }
    }

    fn finish_quad(&mut self, points: [Vec3; 4], finish: Finish, shade: f32) {
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        self.quad(
            Material::Rig,
            std::array::from_fn(|index| {
                let point = points[index];
                let [u, v] = corners[index];
                (point.truncate(), point.z, finish.uv(u, v))
            }),
            shade,
        );
    }

    fn spar(&mut self, start: Vec3, end: Vec3, radii: [f32; 2], finish: Finish) {
        const SIDES: usize = 12;
        let along = (end - start).normalize();
        let reference = if along.z.abs() < 0.9 {
            Vec3::Z
        } else {
            Vec3::X
        };
        let across = along.cross(reference).normalize();
        let up = along.cross(across);
        let ring: [Vec3; SIDES] = std::array::from_fn(|index| {
            let (sine, cosine) = (index as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
            cosine * across + sine * up
        });
        for index in 0..SIDES {
            let [a, b] = [ring[index], ring[(index + 1) % SIDES]];
            let [a0, b0] = [start + a * radii[0], start + b * radii[0]];
            let [a1, b1] = [end + a * radii[1], end + b * radii[1]];
            self.finish_quad([a0, a1, b1, b0], finish, 0.92);
            for triangle in [[start, a0, b0], [end, b1, a1]] {
                for (vertex, [u, v]) in
                    triangle
                        .into_iter()
                        .zip([[0.5, 0.0], [0.0, 1.0], [1.0, 1.0]])
                {
                    self.vertex(
                        Material::Rig,
                        vertex.truncate(),
                        vertex.z,
                        finish.uv(u, v),
                        0.96,
                        1.0,
                    );
                }
            }
        }
    }

    fn finish(self) -> (Vec<Vertex>, Vec<SpriteBatch>) {
        let mut vertices = Vec::new();
        let mut batches = Vec::new();
        let deck = BOAT_IMAGES.len();
        let images = [deck, 1, deck + 1, deck + 2];
        for (part, image) in self.parts.into_iter().zip(images) {
            let start = vertices.len() as u32;
            vertices.extend(part);
            batches.push(SpriteBatch {
                image,
                sail: false,
                quads: false,
                vertices: start..vertices.len() as u32,
            });
        }
        (vertices, batches)
    }
}

#[derive(Clone, Copy)]
struct Stay {
    foot: Vector,
    head: Vector,
    heights_m: [f32; 2],
}

fn standing_stays(mount: Vector, mast_top: f32, hull: &[Vector; 15], fore: bool) -> Vec<Stay> {
    let mut stays = Vec::new();
    for side in [-1.0, 1.0] {
        for station in [mount.x - 7.5, mount.x - 8.2] {
            stays.push(Stay {
                foot: Vector::new(station, side * half_beam_at(hull, station) * 0.89),
                head: mount,
                heights_m: [0.66, mast_top],
            });
        }
    }
    if fore {
        stays.push(Stay {
            foot: BOWSPRIT_TIP_M,
            head: mount,
            heights_m: [BOWSPRIT_HEIGHT_M, mast_top],
        });
    }
    stays
}

fn half_beam_at(hull: &[Vector; 15], station_m: f32) -> f32 {
    hull[..8]
        .windows(2)
        .find_map(|pair| {
            let (fore, aft) = (pair[0], pair[1]);
            (station_m >= aft.x && station_m <= fore.x).then(|| {
                let fraction = (station_m - aft.x) / (fore.x - aft.x);
                -aft.lerp(fore, fraction).y
            })
        })
        .unwrap()
}

fn sail_camber(side: f32, depth: f32, fill: f32, flutter: f32) -> f32 {
    // Backed cloth flattens towards the mast and its aft stays.
    let fill = fill.min(0.0) + 0.5 * fill.max(0.0);
    -YARD_TRUSS_M
        + fill * (0.75 * depth + 1.65 * (PI * depth).sin()) * (1.0 - 0.60 * side * side)
        + flutter * depth
}

fn sail_bands(span_m: f32, index: usize) -> [(f32, f32); 2] {
    let lower_height = 11.0 + index as f32 * 2.0;
    [(span_m, lower_height), (span_m * 0.7, lower_height + 8.0)]
}

fn canvas_uv(u: f32, v: f32) -> Vector {
    let [low, high] = CANVAS;
    low + (high - low) * Vector::new(u, v)
}

fn sail_point(
    sail: &brig::ForeAndAftSail,
    along: Vector,
    canvas: f32,
    u: f32,
    v: f32,
    billow_m: f32,
) -> (Vector, f32) {
    let [foot, head] = sail
        .luff_xz_m
        .map(|point| Vector::from_array(point.map(|m| m as f32)));
    let luff = foot.lerp(head, v);
    let [lower, upper] = sail.chord_m.map(|width| width as f32);
    let chord = lower + v * (upper - lower);
    let eased = u * canvas;
    let billow = billow_m * (PI * u).sin() * chord * canvas / lower;
    let point = Vector::new(luff.x, 0.0) + along * (chord * eased) - along.perp() * billow;
    let height = luff.y + sail.leech_rise_m as f32 * v * eased;
    (point, height)
}

fn fore_and_aft_canvas(
    mesh: &mut Mesh,
    rig: &brig::BrigRig,
    wind: Vector,
    time_seconds: f64,
    cloth: ClothPose,
) {
    for (index, sail) in brig::FORE_AND_AFT_SAILS.iter().enumerate() {
        let canvas = rig.sail_canvas(index + brig::YARDS.len()) as f32;
        let along = Rotation::new(rig.fore_and_aft_angles_rad[index] as f32) * -Vector::X;
        if index == 1 {
            for v in [0.0, 1.0] {
                let (start, high) = sail_point(sail, along, 1.0, 0.0, v, 0.0);
                let (end, low) = sail_point(sail, along, 1.0, 1.0, v, 0.0);
                mesh.spar(
                    start.extend(high),
                    end.extend(low),
                    [0.16, 0.085],
                    Finish::Oak,
                );
                mesh.spar(
                    start.extend(high),
                    (start + along * 0.35).extend(high),
                    [0.17, 0.145],
                    Finish::Bronze,
                );
            }
        }
        if canvas < 1.0 {
            let [foot, head] = sail
                .luff_xz_m
                .map(|[x, z]| (Vector::new(x as f32, 0.0), z as f32));
            let thickness = Vector::Y * (0.12 * (1.0 - canvas));
            mesh.quad(
                Material::Sail,
                [
                    (foot.0 - thickness, foot.1, canvas_uv(0.04, 0.96)),
                    (head.0 - thickness, head.1, canvas_uv(0.04, 0.04)),
                    (head.0 + thickness, head.1, canvas_uv(0.08, 0.04)),
                    (foot.0 + thickness, foot.1, canvas_uv(0.08, 0.96)),
                ],
                0.83,
            );
        }
        if canvas == 0.0 {
            continue;
        }
        let normal_wind = -wind.dot(along.perp());
        let fill = normal_wind / (1.0 + normal_wind * normal_wind).sqrt();
        let vertex = |u: f32, v: f32| {
            let phase = time_seconds * 4.0 + f64::from(8.0 * v - 5.0 * u);
            let flutter = 0.04 * cloth.flutter_response * phase.sin() as f32;
            let (point, height) = sail_point(sail, along, canvas, u, v, 0.28 * fill + flutter);
            (point, height, canvas_uv(u, 1.0 - v))
        };
        for panel in 0..8 {
            let (a, b) = (panel as f32 / 8.0, (panel + 1) as f32 / 8.0);
            for row in 0..4 {
                let (c, d) = (row as f32 / 4.0, (row + 1) as f32 / 4.0);
                mesh.quad(
                    Material::Sail,
                    [vertex(a, c), vertex(b, c), vertex(b, d), vertex(a, d)],
                    0.96,
                );
            }
        }
    }
}

pub(crate) fn vertices(
    boat: &PlaygroundBoat,
    camera: PhysicsVector,
    footprint_m: f32,
    time_seconds: f64,
    cloth: ClothPose,
) -> (Vec<Vertex>, Vec<SpriteBatch>) {
    let scene = boat.scene_near_camera(camera);
    let motion = boat.motion();
    let offset = PhysicsVector::from(
        boat.geometry
            .minimum_image_displacement_m((motion.position_m - camera).into()),
    );
    let parameters = boat.controller.parameters();
    let deck_above_keel_m = parameters.draft_m as f32 + 2.6;
    let pose = drawn_hull_pose(
        boat.geometry,
        boat.seed,
        time_seconds,
        (camera + offset).as_vec2(),
        Waterplane::of_hull(parameters.hull, motion.angle_rad),
        scene.sea.as_ref(),
        footprint_m,
        parameters.draft_m as f32,
        deck_above_keel_m,
    );
    let heading = Rotation::new(motion.angle_rad as f32);
    let mut mesh = Mesh {
        parts: std::array::from_fn(|_| Vec::new()),
        pose,
        heading,
        offset_m: offset.as_vec2(),
    };
    let hull = simulation::hull_outline_m(parameters.hull).map(|point| point.as_vec2());
    let half_length = parameters.hull.length_m as f32 * 0.5;
    deck::hull(
        &mut mesh,
        parameters.hull.length_m as f32,
        deck_above_keel_m,
    );
    deck::fittings(&mut mesh);
    deck::wheel(&mut mesh, motion.rudder_angle_rad);

    let apparent_wind = heading
        .inverse()
        .transform_vector(scene.apparent_wind_velocity_m_s);
    rudder(
        &mut mesh,
        parameters,
        motion.rudder_angle_rad as f32,
        deck_above_keel_m,
    );

    let foot = Vector::new(half_length - 4.7, 0.0);
    let bowsprit_heel = foot.extend(0.69);
    let bowsprit_tip = BOWSPRIT_TIP_M.extend(BOWSPRIT_HEIGHT_M);
    mesh.spar(bowsprit_heel, bowsprit_tip, [0.28, 0.12], Finish::Oak);
    mesh.spar(
        bowsprit_tip.lerp(bowsprit_heel, 0.035),
        bowsprit_tip,
        [0.147, 0.125],
        Finish::Bronze,
    );

    let mut stays = Vec::new();
    let rig = boat.brig().unwrap();
    for (index, (yard, angle)) in brig::YARDS.iter().zip(rig.angles_rad).enumerate() {
        let canvas = rig.sail_canvas(index) as f32;
        let mount = Vector::new(yard.station_m as f32, 0.0);
        let along = Rotation::new(angle as f32 + FRAC_PI_2).transform_vector(Vector::X);
        let normal = along.perp();
        let across_wind = apparent_wind.dot(normal);
        let fill = across_wind / (across_wind * across_wind + 1.0).sqrt();
        let mast_top = FOREMAST_HEIGHT_M + index as f32 * 2.0;
        mesh.spar(
            mount.extend(0.0),
            mount.extend(0.31),
            [0.63, 0.56],
            Finish::Oak,
        );
        mesh.spar(
            mount.extend(0.25),
            mount.extend(0.49),
            [0.51; 2],
            Finish::Bronze,
        );
        mesh.spar(
            mount.extend(0.3),
            mount.extend(mast_top * 0.69),
            [0.44, 0.27],
            Finish::Oak,
        );
        mesh.spar(
            mount.extend(mast_top * 0.66),
            mount.extend(mast_top),
            [0.25, 0.13],
            Finish::Oak,
        );
        mesh.spar(
            mount.extend(mast_top - 0.16),
            mount.extend(mast_top + 0.08),
            [0.20, 0.17],
            Finish::Bronze,
        );
        for stay in standing_stays(mount, mast_top, &hull, index == 0) {
            if stay.foot != BOWSPRIT_TIP_M {
                deck::shroud_fitting(&mut mesh, stay.foot, stay.heights_m[0]);
            }
            rope(
                &mut stays,
                stay.foot,
                stay.head,
                stay.heights_m,
                0.0,
                apparent_wind,
                time_seconds,
                0.045,
                footprint_m,
            );
        }
        for (width, height) in sail_bands(yard.span_m as f32, index) {
            let yard_center = mount - normal * YARD_TRUSS_M;
            mesh.spar(
                mount.extend(height),
                yard_center.extend(height),
                [0.19, 0.16],
                Finish::Dark,
            );
            let arm = along * (width / 2.0 + 0.36);
            for tip in [yard_center - arm, yard_center + arm] {
                mesh.spar(
                    yard_center.extend(height),
                    tip.extend(height),
                    [0.22, 0.075],
                    Finish::Oak,
                );
            }
            if canvas < 1.0 {
                let half_bunt = normal * (0.11 * (1.0 - canvas));
                let end = along * (width * 0.5);
                mesh.quad(
                    Material::Sail,
                    [
                        (
                            yard_center - end - half_bunt,
                            height + 0.04,
                            canvas_uv(0.0, 0.05),
                        ),
                        (
                            yard_center + end - half_bunt,
                            height + 0.04,
                            canvas_uv(1.0, 0.05),
                        ),
                        (
                            yard_center + end + half_bunt,
                            height + 0.04,
                            canvas_uv(1.0, 0.12),
                        ),
                        (
                            yard_center - end + half_bunt,
                            height + 0.04,
                            canvas_uv(0.0, 0.12),
                        ),
                    ],
                    0.82,
                );
            }
            if canvas == 0.0 {
                continue;
            }
            let cloth_point = |u: f32, v: f32| {
                let v = v * canvas;
                let side = 2.0 * u - 1.0;
                let across = along * (side * width * 0.5 * (1.0 - 0.15 * v));
                let wave = (time_seconds * 4.0 + f64::from(8.0 * u - 5.0 * v)).sin() as f32;
                let flutter = 0.13 * (1.0 - fill.abs()) * cloth.flutter_response * wave;
                let point = mount + across + normal * sail_camber(side, v, fill, flutter);
                (point, height - SAIL_DROP_M * v, canvas_uv(u, v / canvas))
            };
            for panel in 0..8 {
                let (a, b) = (panel as f32 / 8.0, (panel + 1) as f32 / 8.0);
                for row in 0..4 {
                    let (c, d) = (row as f32 / 4.0, (row + 1) as f32 / 4.0);
                    mesh.quad(
                        Material::Sail,
                        [
                            cloth_point(a, c),
                            cloth_point(b, c),
                            cloth_point(b, d),
                            cloth_point(a, d),
                        ],
                        0.96,
                    );
                }
            }
        }
    }
    fore_and_aft_canvas(&mut mesh, rig, apparent_wind, time_seconds, cloth);

    let sock_foot = Vector::new(BRIG_WINDSOCK_STATION_M, 0.0);
    let sock_mount = sock_foot.extend(0.69).lerp(bowsprit_heel, 0.03);
    mesh.spar(
        sock_mount,
        sock_foot.extend(SOCK_HEIGHT_M),
        [0.12, 0.075],
        Finish::Oak,
    );
    mesh.spar(
        sock_foot.extend(SOCK_HEIGHT_M - 0.22),
        sock_foot.extend(SOCK_HEIGHT_M + 0.08),
        [0.12, 0.09],
        Finish::Bronze,
    );
    let sock = windsock_mesh_with_cloth(
        Windsock {
            anchor_m: Vector::ZERO,
            apparent_wind_velocity_m_s: apparent_wind,
        },
        time_seconds,
        ClothPose {
            sock_angle_rad: cloth.sock_angle_rad - motion.angle_rad as f32,
            ..cloth
        },
    );
    let rope_triangles = stays
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|quad| crate::boat_asset::QUAD_INDICES.map(|index| quad[index]));
    for sprite in rope_triangles.chain(sock.into_iter().map(|mut vertex| {
        vertex.position_m = sock_foot + vertex.position_m * 2.0;
        vertex.height_m = SOCK_HEIGHT_M;
        vertex
    })) {
        mesh.vertex(
            Material::Rig,
            sprite.position_m,
            sprite.height_m,
            Vector::from_array(sprite.uv),
            sprite.shade,
            sprite.opacity,
        );
    }
    mesh.finish()
}

fn rudder(
    mesh: &mut Mesh,
    parameters: simulation::BoatParameters,
    angle: f32,
    deck_above_keel_m: f32,
) {
    let hinge = parameters.rudder_position_m.as_vec2();
    let fore = Rotation::new(angle) * Vector::X;
    let across = fore.perp() * 0.125;
    let m_per_texel = parameters.rudder_draw_length_m as f32 / 370.0;
    let height = |row| (1492.0 - row) * m_per_texel - deck_above_keel_m;
    let corner = |row, column, side| {
        let point = hinge + side * across + fore * ((column - 627.0) * m_per_texel);
        (
            point,
            height(row),
            Vector::new(column / 1024.0, row / 1536.0),
        )
    };

    // Cut along the opaque timber inside the paint plate, using one scale on both axes.
    let profile = [
        [76.0, 555.0, 645.0],
        [146.0, 562.0, 641.0],
        [447.0, 561.0, 642.0],
        [490.0, 549.0, 643.0],
        [504.0, 541.0, 643.0],
        [550.0, 473.0, 643.0],
        [630.0, 452.0, 643.0],
        [1066.0, 362.0, 643.0],
        [1448.0, 299.0, 642.0],
        [1475.0, 312.0, 639.0],
        [1490.0, 338.0, 626.0],
    ];
    let section =
        |[row, aft, leading]: [f32; 3], side| [corner(row, aft, side), corner(row, leading, side)];
    let position = |(point, z, _): (Vector, f32, Vector)| point.extend(z);
    for pair in profile.windows(2) {
        let [aft_port_top, fore_port_top] = section(pair[0], -1.0);
        let [aft_port_bottom, fore_port_bottom] = section(pair[1], -1.0);
        let [aft_starboard_top, fore_starboard_top] = section(pair[0], 1.0);
        let [aft_starboard_bottom, fore_starboard_bottom] = section(pair[1], 1.0);
        mesh.quad(
            Material::Rudder,
            [
                aft_port_top,
                fore_port_top,
                fore_port_bottom,
                aft_port_bottom,
            ],
            0.90,
        );
        mesh.quad(
            Material::Rudder,
            [
                fore_starboard_top,
                aft_starboard_top,
                aft_starboard_bottom,
                fore_starboard_bottom,
            ],
            0.90,
        );
        mesh.finish_quad(
            [
                aft_starboard_top,
                aft_port_top,
                aft_port_bottom,
                aft_starboard_bottom,
            ]
            .map(position),
            Finish::Oak,
            0.82,
        );
        mesh.finish_quad(
            [
                fore_port_top,
                fore_starboard_top,
                fore_starboard_bottom,
                fore_port_bottom,
            ]
            .map(position),
            Finish::Oak,
            0.78,
        );
    }
    for row in [profile[0], profile[profile.len() - 1]] {
        let [a, b] = section(row, -1.0);
        let [c, d] = section(row, 1.0);
        mesh.finish_quad([a, b, d, c].map(position), Finish::Oak, 0.93);
    }
    let head = hinge - 0.10 * fore;
    mesh.spar(
        head.extend(height(profile[0][0]) - 0.09),
        head.extend(height(profile[0][0]) + 0.12),
        [0.194, 0.164],
        Finish::Bronze,
    );
    for z in [height(474.0), height(1066.0)] {
        mesh.spar(
            (hinge + Vector::X * 0.38).extend(z),
            hinge.extend(z),
            [0.117; 2],
            Finish::Dark,
        );
        mesh.spar(
            hinge.extend(z - 0.15),
            hinge.extend(z + 0.15),
            [0.147; 2],
            Finish::Dark,
        );
    }
    mesh.spar(
        (hinge + Vector::X * 0.29).extend(-0.15),
        hinge.extend(-0.15),
        [0.12; 2],
        Finish::Dark,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_grate_has_a_recess_below_the_timber_grid() {
        let mut mesh = Mesh {
            parts: std::array::from_fn(|_| Vec::new()),
            pose: DrawnBoatPose {
                sheer_m: 0.0,
                deck_slope: Vector::ZERO,
            },
            heading: Rotation::new(0.0),
            offset_m: Vector::ZERO,
        };
        deck::fittings(&mut mesh);

        let surface = |point: Vector| {
            mesh.parts[Material::Rig as usize]
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(|triangle| {
                    let [a, b, c] = triangle.map(|vertex| Vec3::from_array(vertex.position));
                    let [a_xy, b_xy, c_xy] = [a, b, c].map(Vec3::truncate);
                    let denominator = (b_xy - a_xy).perp_dot(c_xy - a_xy);
                    if denominator.abs() < 1e-6 {
                        return None;
                    }
                    let u = (point - a_xy).perp_dot(c_xy - a_xy) / denominator;
                    let v = (b_xy - a_xy).perp_dot(point - a_xy) / denominator;
                    (u >= 0.0 && v >= 0.0 && u + v <= 1.0)
                        .then_some(a.z + u * (b.z - a.z) + v * (c.z - a.z))
                })
                .reduce(f32::max)
                .unwrap()
        };
        let rib_z = surface(Vector::new(-0.99, 0.02));
        let opening_z = surface(Vector::new(-0.82, 0.16));
        assert!(
            rib_z - opening_z > 0.12,
            "grate recess: {} m",
            rib_z - opening_z
        );
    }

    #[test]
    fn painted_deck_preserves_its_sprite_proportions() {
        let boat = PlaygroundBoat::spawn_rig(
            simulation::WorldGeometry::default(),
            7,
            3600,
            PhysicsVector::ZERO,
            90.0,
            simulation::HullShape::Brig,
        )
        .expect("test needs deep water");
        let cloth = crate::ClothMotion::new(&boat.scene()).pose();
        let (vertices, batches) = vertices(&boat, PhysicsVector::ZERO, 0.1, 0.0, cloth);
        let deck = batches
            .iter()
            .find(|batch| batch.image == BOAT_IMAGES.len())
            .unwrap();
        let reader = png::Decoder::new(std::io::Cursor::new(IMAGES[0]))
            .read_info()
            .unwrap();
        let image = reader.info();
        let texels = Vector::new(image.width as f32, image.height as f32);
        let deck = &vertices[deck.vertices.start as usize..deck.vertices.end as usize];
        let mut scales = Vec::new();
        for triangle in deck.as_chunks::<3>().0 {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let [a, b] = [triangle[a], triangle[b]];
                let distance = Vec3::from_array(a.position).distance(Vec3::from_array(b.position));
                let uv_a = Vector::new(a.color[0], a.color[1]);
                let uv_b = Vector::new(b.color[0], b.color[1]);
                scales.push(distance / ((uv_b - uv_a) * texels).length());
            }
        }
        let min = scales.iter().copied().reduce(f32::min).unwrap();
        let max = scales.iter().copied().reduce(f32::max).unwrap();
        assert!(
            max / min < 1.001,
            "deck uses {min} to {max} metres per texel"
        );
    }

    #[test]
    fn jib_and_spanker_stay_outside_other_rigging_as_canvas_gathers() {
        let hull = simulation::hull_outline_m(brig::parameters().hull).map(|point| point.as_vec2());
        let fore_yard = &brig::YARDS[0];
        let fore_bands = sail_bands(fore_yard.span_m as f32, 0);
        let main_course_bottom = sail_bands(brig::YARDS[1].span_m as f32, 1)[0].1 - SAIL_DROP_M;
        let stays: Vec<_> = brig::YARDS
            .iter()
            .enumerate()
            .flat_map(|(i, yard)| {
                standing_stays(
                    Vector::new(yard.station_m as f32, 0.0),
                    FOREMAST_HEIGHT_M + 2.0 * i as f32,
                    &hull,
                    false,
                )
            })
            .collect();
        for (i, sail) in brig::FORE_AND_AFT_SAILS.iter().enumerate() {
            for step in -44..=44 {
                let along =
                    Rotation::new(sail.trim_limit_rad as f32 * step as f32 / 44.0) * -Vector::X;
                for canvas in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    for row in 0..=16 {
                        let v = row as f32 / 16.0;
                        for column in 0..=16 {
                            let u = column as f32 / 16.0;
                            for billow in [-0.32, 0.32] {
                                let (point, z) = sail_point(sail, along, canvas, u, v, billow);
                                if i == 0 {
                                    assert!(z > SOCK_HEIGHT_M + 0.12);
                                    for (width, top) in fore_bands {
                                        let depth = (top - z) / SAIL_DROP_M;
                                        if (0.0..=1.0).contains(&depth) {
                                            let half_width = width * 0.5 * (1.0 - 0.15 * depth);
                                            // Squared radius about the mast is convex in
                                            // squared span, so it peaks at the center or edge.
                                            let reach = (-sail_camber(0.0, depth, -1.0, -0.13))
                                                .max(
                                                    half_width.hypot(sail_camber(
                                                        1.0, depth, -1.0, -0.13,
                                                    )),
                                                );
                                            assert!(
                                                point.x > fore_yard.station_m as f32 + reach + 0.12
                                            );
                                        }
                                    }
                                } else {
                                    assert!(z < main_course_bottom - 0.12);
                                }
                                for stay in &stays {
                                    let [foot_z, head_z] = stay.heights_m;
                                    let foot = stay.foot.extend(foot_z);
                                    let rope = stay.head.extend(head_z) - foot;
                                    let offset: Vec3 = point.extend(z) - foot;
                                    let t =
                                        (offset.dot(rope) / rope.length_squared()).clamp(0.0, 1.0);
                                    assert!(
                                        (offset - rope * t).length() > 0.12,
                                        "sail {i}, canvas {canvas}, brace {step}/44, sail point {u} {v}",
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn braced_sails_clear_standing_rigging_on_both_tacks() {
        let geometry = simulation::WorldGeometry::default();
        let boat = PlaygroundBoat::spawn_rig(
            geometry,
            7,
            3600,
            PhysicsVector::ZERO,
            90.0,
            simulation::HullShape::Brig,
        )
        .expect("test needs deep water");
        let cloth = crate::ClothMotion::new(&boat.scene()).pose();
        let (vertices, batches) = vertices(&boat, PhysicsVector::ZERO, 0.1, 0.0, cloth);
        assert!(!vertices.is_empty() && !batches.is_empty());
        assert!(
            batches
                .iter()
                .all(|batch| batch.image < BOAT_IMAGES.len() + IMAGES.len())
        );

        let hull = simulation::hull_outline_m(boat.controller.parameters().hull)
            .map(|point| point.as_vec2());
        let stays: Vec<_> = brig::YARDS
            .iter()
            .enumerate()
            .flat_map(|(i, yard)| {
                standing_stays(
                    Vector::new(yard.station_m as f32, 0.0),
                    FOREMAST_HEIGHT_M + 2.0 * i as f32,
                    &hull,
                    i == 0,
                )
            })
            .collect();
        for (i, yard) in brig::YARDS.iter().enumerate() {
            let mount = Vector::new(yard.station_m as f32, 0.0);
            let steps = yard.brace_limit_rad.to_degrees().ceil() as i32;
            for step in -steps..=steps {
                let angle = yard.brace_limit_rad as f32 * step as f32 / steps as f32;
                let along = Rotation::new(angle + FRAC_PI_2) * Vector::X;
                let normal = along.perp();
                for (width, top) in sail_bands(yard.span_m as f32, i) {
                    for stay in &stays {
                        for row in 0..=200 {
                            let depth = row as f32 / 200.0;
                            let z = top - SAIL_DROP_M * depth;
                            let [bottom, head] = stay.heights_m;
                            if !(bottom..=head).contains(&z) {
                                continue;
                            }
                            let point =
                                stay.foot.lerp(stay.head, (z - bottom) / (head - bottom)) - mount;
                            let side = point.dot(along) / (0.5 * width * (1.0 - 0.15 * depth));
                            if side.abs() > 1.01 {
                                continue;
                            }
                            let min = sail_camber(side, depth, -1.0, -0.13);
                            let max = sail_camber(side, depth, 1.0, 0.13);
                            let normal_distance = point.dot(normal);
                            assert!(
                                normal_distance < min - 0.12 || normal_distance > max + 0.12,
                                "stay meets mast {i} sail sweep at {:.1}° brace, {z:.2} m",
                                angle.to_degrees()
                            );
                        }
                    }
                }
            }
        }
    }
}
