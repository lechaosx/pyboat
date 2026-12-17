use super::{Finish, Material, Mesh, Vec3, Vector};
use game::brig;

const HELM_X_M: f32 = -16.2;
const HELM_AXIS_Z_M: f32 = 1.05;

pub(super) fn hull(mesh: &mut Mesh, length_m: f32, deck_above_keel_m: f32) {
    let m_per_texel = length_m / 2080.0;
    let deck_point = |x: f32, y: f32| {
        (
            Vector::new(x - 1087.0, 362.0 - y) * m_per_texel,
            0.0,
            Vector::new(x / 2172.0, y / 724.0),
        )
    };
    mesh.quad(
        Material::Deck,
        [
            deck_point(0.0, 0.0),
            deck_point(0.0, 724.0),
            deck_point(2172.0, 724.0),
            deck_point(2172.0, 0.0),
        ],
        1.0,
    );

    // Half-breadths in the painting at the opaque edge. The physics outline
    // samples this silhouette more coarsely for convex collision queries.
    let half_breadths = [
        (47.0, 108.0),
        (58.0, 134.0),
        (75.0, 153.0),
        (105.0, 173.5),
        (155.0, 193.0),
        (220.0, 208.5),
        (300.0, 222.0),
        (410.0, 234.5),
        (540.0, 243.5),
        (680.0, 249.5),
        (820.0, 251.5),
        (960.0, 251.0),
        (1100.0, 247.5),
        (1240.0, 239.5),
        (1380.0, 225.0),
        (1510.0, 202.5),
        (1635.0, 171.5),
        (1760.0, 133.0),
        (1880.0, 92.0),
        (1985.0, 55.0),
        (2070.0, 26.0),
        (2127.0, 0.0),
    ];
    let hull: [Vector; 43] = std::array::from_fn(|index| {
        let (x, y) = half_breadths[if index < 22 { index } else { 42 - index }];
        let side = if index < 22 { 1.0 } else { -1.0 };
        Vector::new(x - 1087.0, side * y) * m_per_texel
    });
    let bilge =
        |point: Vector| (point * Vector::new(0.995, 0.82)).extend(-0.54 * deck_above_keel_m);
    let keel = |point: Vector| {
        Vector::new(point.x.min(0.0) + point.x.max(0.0) * 0.68, point.y * 0.045)
            .extend(-deck_above_keel_m)
    };
    for (index, &a) in hull.iter().enumerate() {
        let b = hull[(index + 1) % hull.len()];
        mesh.finish_quad(
            [a.extend(0.0), b.extend(0.0), bilge(b), bilge(a)],
            Finish::Oak,
            0.67,
        );
        mesh.finish_quad([bilge(a), bilge(b), keel(b), keel(a)], Finish::Oak, 0.53);
    }
    for (index, &a) in hull[..21].iter().enumerate() {
        let b = hull[index + 1];
        mesh.finish_quad(
            [
                keel(a),
                keel(b),
                keel(b * Vector::new(1.0, -1.0)),
                keel(a * Vector::new(1.0, -1.0)),
            ],
            Finish::Oak,
            0.53,
        );
    }
    bulwarks(mesh, &hull);
}

fn bulwarks(mesh: &mut Mesh, hull: &[Vector; 43]) {
    let rim: [(Vector, Vector); 43] = std::array::from_fn(|index| {
        let point = hull[index];
        let before = (point - hull[(index + hull.len() - 1) % hull.len()]).normalize();
        let after = (hull[(index + 1) % hull.len()] - point).normalize();
        let inward = -(before.perp() + after.perp()).normalize();
        let inset = inward / inward.dot(-after.perp()).max(0.20);
        (point + inset * 0.10, point + inset * 0.30)
    });
    for (index, &(a, inside_a)) in rim.iter().enumerate() {
        let (b, inside_b) = rim[(index + 1) % rim.len()];
        let top = 0.72;
        mesh.finish_quad(
            [a.extend(0.0), b.extend(0.0), b.extend(top), a.extend(top)],
            Finish::Teal,
            0.83,
        );
        mesh.finish_quad(
            [
                inside_b.extend(0.0),
                inside_a.extend(0.0),
                inside_a.extend(top),
                inside_b.extend(top),
            ],
            Finish::Teal,
            0.91,
        );
        mesh.finish_quad(
            [
                a.extend(top),
                b.extend(top),
                inside_b.extend(top),
                inside_a.extend(top),
            ],
            Finish::Oak,
            1.04,
        );
    }
}

fn timber_box(mesh: &mut Mesh, centre: Vector, half: Vector, height: [f32; 2], finish: Finish) {
    let [bottom, top] = height;
    let footprint = [
        centre - half,
        centre + Vector::new(half.x, -half.y),
        centre + half,
        centre + Vector::new(-half.x, half.y),
    ];
    for (index, &a) in footprint.iter().enumerate() {
        let b = footprint[(index + 1) % footprint.len()];
        mesh.finish_quad(
            [
                a.extend(bottom),
                b.extend(bottom),
                b.extend(top),
                a.extend(top),
            ],
            finish,
            0.82,
        );
    }
    mesh.finish_quad(footprint.map(|point| point.extend(top)), finish, 1.0);
}

fn hatch(mesh: &mut Mesh, centre: Vector, columns: i32, rows: i32) {
    let pitch = 0.35;
    let rib = 0.045;
    let well = 0.08;
    let top = 0.34;
    let opening = Vector::new(columns as f32, rows as f32) * pitch * 0.5;
    let corners = |half: Vector| {
        [
            centre - half,
            centre + Vector::new(half.x, -half.y),
            centre + half,
            centre + Vector::new(-half.x, half.y),
        ]
    };
    let outer = corners(opening + Vector::splat(0.16));
    let inner = corners(opening);
    for i in 0..4 {
        let j = (i + 1) % 4;
        mesh.finish_quad(
            [
                outer[i].extend(0.0),
                outer[j].extend(0.0),
                outer[j].extend(top),
                outer[i].extend(top),
            ],
            Finish::Oak,
            0.82,
        );
        mesh.finish_quad(
            [outer[i], outer[j], inner[j], inner[i]].map(|point| point.extend(top)),
            Finish::Oak,
            1.0,
        );
    }
    mesh.finish_quad(inner.map(|point| point.extend(well)), Finish::Dark, 0.62);

    let origin = centre - opening;
    let plank = |mesh: &mut Mesh, low: Vector, high: Vector| {
        mesh.finish_quad(
            [
                low,
                Vector::new(high.x, low.y),
                high,
                Vector::new(low.x, high.y),
            ]
            .map(|point| point.extend(top)),
            Finish::Oak,
            0.92,
        );
    };
    // The through-running battens and short crosspieces share edges at the joints.
    for column in 0..=columns {
        let x = origin.x + column as f32 * pitch;
        let left = origin.x.max(x - rib);
        let right = (centre.x + opening.x).min(x + rib);
        plank(
            mesh,
            Vector::new(left, origin.y),
            Vector::new(right, centre.y + opening.y),
        );
    }
    for column in 0..columns {
        let x = origin.x + column as f32 * pitch + rib;
        let right = x + pitch - 2.0 * rib;
        for row in 0..=rows {
            let y = origin.y + row as f32 * pitch;
            plank(
                mesh,
                Vector::new(x, origin.y.max(y - rib)),
                Vector::new(right, (centre.y + opening.y).min(y + rib)),
            );
            if row == rows {
                continue;
            }
            let low = y + rib;
            let high = y + pitch - rib;
            let hole = [
                Vector::new(x, low),
                Vector::new(right, low),
                Vector::new(right, high),
                Vector::new(x, high),
            ];
            for i in 0..4 {
                let a = hole[i];
                let b = hole[(i + 1) % 4];
                mesh.finish_quad(
                    [a.extend(well), b.extend(well), b.extend(top), a.extend(top)],
                    Finish::Oak,
                    0.74,
                );
            }
        }
    }
}

fn companionway(mesh: &mut Mesh) {
    let centre = Vector::new(-11.0, 0.0);
    let half = Vector::new(1.70, 1.16);
    let eaves = 1.17;
    let ridge = 1.56;
    let roof_half_width = 1.28;
    let roof_height = |span| ridge + (eaves - ridge) * span / roof_half_width;
    let wall_top = roof_height(half.y);
    timber_box(mesh, centre, half, [0.0, wall_top], Finish::Oak);

    let [aft, fore] = [-1.83, 1.83];
    for side in [-1.0, 1.0] {
        let roof =
            |x: f32, span: f32| (centre + Vector::new(x, span * side)).extend(roof_height(span));
        mesh.finish_quad(
            [
                roof(aft, 0.0),
                roof(fore, 0.0),
                roof(fore, roof_half_width),
                roof(aft, roof_half_width),
            ],
            Finish::Teal,
            0.84,
        );
        for x in [-half.x, half.x] {
            let gable = [
                roof(x, 0.0),
                roof(x, half.y),
                (centre + Vector::X * x).extend(wall_top),
            ];
            for (point, [u, v]) in gable.into_iter().zip([[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
                mesh.vertex(
                    Material::Rig,
                    point.truncate(),
                    point.z,
                    Finish::Oak.uv(u, v),
                    0.86,
                    1.0,
                );
            }
        }
        for x in [aft, fore] {
            mesh.spar(
                roof(x, 0.0),
                roof(x, roof_half_width),
                [0.055; 2],
                Finish::Oak,
            );
        }
        mesh.spar(
            roof(aft, roof_half_width),
            roof(fore, roof_half_width),
            [0.065; 2],
            Finish::Oak,
        );

        for x in [-0.66, 0.0, 0.66] {
            for (inset, rise, finish) in [(0.0, 0.035, Finish::Oak), (0.055, 0.042, Finish::Dark)] {
                let [left, right] = [x - 0.25 + inset, x + 0.25 - inset];
                let [upper, lower] = [0.23 + inset, 0.81 - inset];
                mesh.finish_quad(
                    [
                        roof(left, upper),
                        roof(right, upper),
                        roof(right, lower),
                        roof(left, lower),
                    ]
                    .map(|point| point + Vec3::Z * rise),
                    finish,
                    1.0,
                );
            }
        }
    }
    mesh.spar(
        Vec3::new(centre.x + aft, 0.0, ridge),
        Vec3::new(centre.x + fore, 0.0, ridge),
        [0.074; 2],
        Finish::Oak,
    );

    let sill = centre - Vector::X * half.x;
    let step_top = 0.16;
    let header_bottom = 1.01;
    timber_box(
        mesh,
        sill - Vector::X * 0.027,
        Vector::new(0.028, 0.455),
        [step_top, 1.02],
        Finish::Dark,
    );
    for y in [-0.50, 0.50] {
        timber_box(
            mesh,
            sill + Vector::new(-0.028, y),
            Vector::new(0.064, 0.05),
            [step_top, header_bottom],
            Finish::Oak,
        );
    }
    timber_box(
        mesh,
        sill - Vector::X * 0.028,
        Vector::new(0.064, 0.55),
        [header_bottom, 1.13],
        Finish::Oak,
    );
    timber_box(
        mesh,
        sill - Vector::X * 0.14,
        Vector::new(0.19, 0.56),
        [0.0, step_top],
        Finish::Oak,
    );
}

pub(super) fn fittings(mesh: &mut Mesh) {
    hatch(mesh, Vector::new(-1.0, 0.0), 8, 6);
    hatch(mesh, Vector::new(3.5, 0.0), 5, 4);
    companionway(mesh);

    let capstan = Vector::new(10.3, 0.0);
    mesh.spar(
        capstan.extend(0.0),
        capstan.extend(0.18),
        [0.48; 2],
        Finish::Dark,
    );
    mesh.spar(
        capstan.extend(0.18),
        capstan.extend(0.98),
        [0.34, 0.27],
        Finish::Oak,
    );
    mesh.spar(
        capstan.extend(0.87),
        capstan.extend(1.07),
        [0.41; 2],
        Finish::Oak,
    );
    mesh.spar(
        capstan.extend(1.07),
        capstan.extend(1.11),
        [0.14; 2],
        Finish::Bronze,
    );

    for y in [-0.60, 0.60] {
        timber_box(
            mesh,
            Vector::new(14.05, y),
            Vector::splat(0.21),
            [0.0, 0.97],
            Finish::Oak,
        );
    }
    timber_box(
        mesh,
        Vector::new(14.05, 0.0),
        Vector::new(0.19, 0.91),
        [0.66, 0.85],
        Finish::Oak,
    );
}

pub(super) fn shroud_fitting(mesh: &mut Mesh, anchor: Vector, height_m: f32) {
    timber_box(
        mesh,
        anchor,
        Vector::new(0.25, 0.14),
        [0.0, height_m - 0.13],
        Finish::Dark,
    );
    mesh.spar(
        anchor.extend(height_m - 0.21),
        anchor.extend(height_m + 0.11),
        [0.11; 2],
        Finish::Bronze,
    );
}

pub(super) fn wheel(mesh: &mut Mesh, rudder_angle_rad: f64) {
    let hub = Vec3::new(HELM_X_M, 0.0, HELM_AXIS_Z_M);
    let shaft = Vec3::X;
    let support = (hub + shaft * 0.5).truncate();
    timber_box(
        mesh,
        support,
        Vector::new(0.47, 0.47),
        [0.0, 0.15],
        Finish::Dark,
    );
    timber_box(
        mesh,
        support,
        Vector::new(0.26, 0.31),
        [0.15, 1.33],
        Finish::Oak,
    );
    mesh.spar(
        hub - shaft * 0.14,
        hub + shaft * 0.68,
        [0.13; 2],
        Finish::Dark,
    );
    mesh.spar(
        hub - shaft * 0.12,
        hub + shaft * 0.105,
        [0.19; 2],
        Finish::Bronze,
    );

    let angle = brig::wheel_angle_rad(rudder_angle_rad) as f32;
    let radius = brig::HELM_WHEEL_RADIUS_M as f32;
    let direction = |step: f32| {
        let (sine, cosine) = (angle + step * std::f32::consts::TAU).sin_cos();
        Vec3::Y * sine + Vec3::Z * cosine
    };
    // The light king spoke remains readable when the vertical wheel is seen edge on.
    for index in 0..8 {
        let dir = direction(index as f32 / 8.0);
        let grip_mount = hub + dir * (radius - 0.17);
        let finish = if index == 0 {
            Finish::Bronze
        } else {
            Finish::Oak
        };
        mesh.spar(hub + dir * 0.13, grip_mount, [0.063, 0.046], Finish::Oak);
        mesh.spar(grip_mount, hub + dir * radius, [0.077, 0.058], finish);
    }
    let near = hub - shaft * 0.050;
    let far = hub + shaft * 0.050;
    for index in 0..20 {
        let a = direction(index as f32 / 20.0);
        let b = direction((index + 1) as f32 / 20.0);
        let [outside, inside] = [radius - 0.13, radius - 0.22];
        let [ao, bo, ai, bi] = [a * outside, b * outside, a * inside, b * inside];
        let finish = if index == 0 || index == 19 {
            Finish::Bronze
        } else {
            Finish::Oak
        };
        for face in [
            [near + ao, near + bo, near + bi, near + ai],
            [far + bo, far + ao, far + ai, far + bi],
            [far + ao, far + bo, near + bo, near + ao],
            [near + ai, near + bi, far + bi, far + ai],
        ] {
            mesh.finish_quad(face, finish, 0.98);
        }
    }
}
