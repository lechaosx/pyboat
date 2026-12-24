use std::sync::{Arc, OnceLock, RwLock};

use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

use super::{broad_landform_elevation_m, coral_growth_at, longest_landforms_elevation_m};

/// The directions of travel the map holds, `TAU / 16` apart from east.
const OPEN_WATER_SECTORS: usize = 16;
const HEADINGS_PER_SECTOR: usize = 2;
const HEADINGS: usize = OPEN_WATER_SECTORS * HEADINGS_PER_SECTOR;
const CELL_M: f64 = 128.0;
/// Keeps larger worlds' maps from growing with their area.
const MOST_CELLS_ACROSS: f64 = 512.0;
/// Keeps the open distance a share stands for finite: about 150 km, which
/// develops any wind's sea.
const LARGEST_SHARE: f32 = 0.9999;
/// The map stores open distances F as 1 − exp(−F / L), which keeps short ones
/// fine and averages neighbouring directions by about the seas they let grow.
/// `WIND_SEA_DISTANCE_SCALE_M` in ocean-waves.wgsl mirrors it.
const WIND_SEA_DISTANCE_SCALE_M: f32 = 16_000.0;
/// Where the longest landforms alone lie deeper than this, the shorter ones
/// raise hardly any land or reef from the bed: over 12 worlds 99.99% of the seas
/// at coasts and in lagoons stay within 6 mm of those over the whole landform,
/// at 11 m within 13 cm.
const DEEP_WATER_M: f32 = -13.0;
/// How many cells apart the longest landforms are sampled.
const LONGEST_LANDFORMS_CELLS: usize = 3;
/// Behind land the swell's energy recovers as 1 − exp(−F / L). Compromise: this
/// distance is chosen. The recovery stands in for the spread of directions a
/// real swell arrives from, which fills an island's lee.
const SWELL_RECOVERY_M: f32 = 6_000.0;
/// How far the world's distances are true: open water F counts as F + F² / this
/// for the waves it lets grow. Compromise: near land a boat sails life-size
/// waves over life-size distances, but the world's seas are far too small to
/// raise Earth's, so distance stretches as it grows: 2 km counts as 12 km, and
/// 15 km, a typical reach of open water, as the 600 km over which Earth's strong
/// winds typically act in WAVEWATCH III's global fields. `open_water_m` in
/// ocean-waves.wgsl mirrors it.
const TRUE_DISTANCE_M: f64 = 400.0;
/// The broad landform between these heights carries a reef that waves break on:
/// there `coral_reef_flat` has built most of the way up to the surface.
const REEF_LANDFORM_M: [f32; 2] = [-4.6, -3.2];
/// The share of their energy waves keep across a reef: the crest alone takes
/// 86% on average (Ferrario et al. 2014, Nat. Commun. 5, 3794). Compromise: the
/// tide changes nothing, where real reefs let more through at high water.
const REEF_TRANSMISSION: f32 = 0.14;

/// How far waves came over open water to each place, by the direction they
/// travel toward, which gives lees, bays and channels their smaller seas. It
/// follows from the seed alone.
///
/// The land of `broad_landform_elevation_m`, on cells of about 128 m, is swept
/// once along each heading. From cell to cell the shares grow over the step, and
/// the part of a cell that is land stops as much of them, as a reef does most. Sweeping the distances
/// instead would let waves from the open sea through cells that are nearly land.
///
/// Compromises: waves keep their heading, so they neither bend around headlands
/// nor turn toward shallows; coves and islets under about 200 m across blur,
/// which leaves higher waves in narrow coves; and tides and sea ice stop no
/// waves.
pub struct OpenWaterMap {
    cells: [usize; 2],
    world_m: [f64; 2],
    /// By sector, row and column: the wind sea's share, over the directions
    /// within 90° of the sector's weighted by cos² as they feed its waves, then
    /// the swell's along the sector alone.
    shares: Vec<[u16; 2]>,
}

impl OpenWaterMap {
    /// Columns, rows, then sectors.
    pub fn size(&self) -> [usize; 3] {
        [self.cells[0], self.cells[1], OPEN_WATER_SECTORS]
    }

    /// The stored shares by sector, row and column, of 65535.
    pub fn shares(&self) -> &[[u16; 2]] {
        &self.shares
    }

    /// The open water a wind sea travelling toward `direction_rad` grew over.
    pub fn wind_sea_open_water_m(&self, position_m: Vector, direction_rad: f64) -> f64 {
        let share = self.share(position_m, direction_rad, 0);
        let distance_m = -f64::from(WIND_SEA_DISTANCE_SCALE_M) * libm::log(1.0 - share);
        distance_m * (1.0 + distance_m / TRUE_DISTANCE_M)
    }

    /// The share of its energy a swell travelling toward `direction_rad` keeps.
    pub fn swell_share(&self, position_m: Vector, direction_rad: f64) -> f64 {
        self.share(position_m, direction_rad, 1)
    }

    /// Linear between cells and between sectors. Past the poles, which solid ice
    /// keeps boats from, the outermost rows stand.
    fn share(&self, position_m: Vector, direction_rad: f64, kind: usize) -> f64 {
        let [columns, rows] = self.cells;
        let column = (f64::from(position_m.x) / self.world_m[0]).rem_euclid(1.0) * columns as f64;
        let row = (f64::from(position_m.y) / self.world_m[1] + 0.5) * rows as f64 - 0.5;
        let sector = direction_rad / std::f64::consts::TAU * OPEN_WATER_SECTORS as f64;
        let row = row.clamp(0.0, (rows - 1) as f64);
        let (columns_about, x) = cyclic_neighbours(column - 0.5, columns);
        let (sectors_about, z) = cyclic_neighbours(sector, OPEN_WATER_SECTORS);
        let lower_row = (row as usize).min(rows - 2);
        let y = row - lower_row as f64;
        let mut share = 0.0;
        for (sector, z) in sectors_about.into_iter().zip([1.0 - z, z]) {
            for (row, y) in [lower_row, lower_row + 1].into_iter().zip([1.0 - y, y]) {
                for (column, x) in columns_about.into_iter().zip([1.0 - x, x]) {
                    let stored = self.shares[(sector * rows + row) * columns + column][kind];
                    share += x * y * z * f64::from(stored);
                }
            }
        }
        share / f64::from(u16::MAX)
    }
}

/// The two of `count` cyclic places about `position`, and how far it lies from
/// the first to the second.
fn cyclic_neighbours(position: f64, count: usize) -> ([usize; 2], f64) {
    let lower = f64::floor(position);
    let first = lower.rem_euclid(count as f64) as usize % count;
    ([first, (first + 1) % count], position - lower)
}

type KeptMap = (WorldGeometry, u64, Arc<OnceLock<Arc<OpenWaterMap>>>);

/// The latest worlds' maps. Threads that ask for one being built wait for it.
static MAPS: RwLock<Vec<KeptMap>> = RwLock::new(Vec::new());
/// A page sails the match and a salvage run in turn, and tests sail a world to
/// a thread. A map of the default world takes 16 MB.
const KEPT_MAPS: usize = if cfg!(target_arch = "wasm32") { 2 } else { 16 };

fn kept_map(world_geometry: WorldGeometry, match_seed: u64) -> Arc<OnceLock<Arc<OpenWaterMap>>> {
    let find = |maps: &[KeptMap]| {
        maps.iter()
            .find(|(geometry, seed, _)| (*geometry, *seed) == (world_geometry, match_seed))
            .map(|(_, _, map)| Arc::clone(map))
    };
    if let Some(map) = find(&MAPS.read().unwrap()) {
        return map;
    }
    let mut maps = MAPS.write().unwrap();
    find(&maps).unwrap_or_else(|| {
        if maps.len() == KEPT_MAPS {
            maps.remove(0);
        }
        let map = Arc::default();
        maps.push((world_geometry, match_seed, Arc::clone(&map)));
        map
    })
}

/// Whether `open_water_map` has the world's map at once.
pub fn open_water_map_is_kept(world_geometry: WorldGeometry, match_seed: u64) -> bool {
    MAPS.read().unwrap().iter().any(|(geometry, seed, map)| {
        (*geometry, *seed) == (world_geometry, match_seed) && map.get().is_some()
    })
}

/// The world's map, built now unless it is kept, which takes a few tenths of a
/// second. Where that would stall something, build it ahead: the server before
/// its first step, a page in slices through `OpenWaterMapBuild`.
pub fn open_water_map(world_geometry: WorldGeometry, match_seed: u64) -> Arc<OpenWaterMap> {
    Arc::clone(kept_map(world_geometry, match_seed).get_or_init(|| {
        let mut build = OpenWaterMapBuild::new(world_geometry, match_seed);
        while build.step() {}
        Arc::new(build.map)
    }))
}

/// A map being built, in steps that take milliseconds each.
pub struct OpenWaterMapBuild {
    world_geometry: WorldGeometry,
    match_seed: u64,
    map: OpenWaterMap,
    /// The longest landforms' height at places spread evenly over the world, and
    /// how many columns and rows of them there are.
    longest_landforms_m: Vec<f32>,
    longest_landforms: [usize; 2],
    /// The broad landform by row and column; in deep water only the longest
    /// landforms' height, which is far cheaper.
    elevation_m: Vec<f32>,
    /// The share of the waves reaching each cell that land there stops.
    land: Vec<f32>,
    reefs: Vec<ReefCell>,
    steps_taken: usize,
}

/// A cell whose ground reaches the heights a reef grows on.
struct ReefCell {
    cell: usize,
    elevation_m: f32,
    /// How much the broad landform rises to the next column and the next row.
    rise_m: [f32; 2],
    growth: f32,
}

impl ReefCell {
    /// The share of their energy waves keep that cross the cell by `step`, in
    /// columns and rows. A reef is a band of heights, of which each cell on
    /// their way takes the part they climb there, so waves meet the whole reef
    /// once however many cells it spans, and pass along it freely.
    fn passing_share(&self, step: [f32; 2]) -> f32 {
        let climb_m = (self.rise_m[0] * step[0] + self.rise_m[1] * step[1]).abs();
        let [lowest_m, highest_m] = REEF_LANDFORM_M;
        let crossed_m = (self.elevation_m + 0.5 * climb_m).min(highest_m)
            - (self.elevation_m - 0.5 * climb_m).max(lowest_m);
        let crossed = crossed_m.max(0.0) / (highest_m - lowest_m);
        libm::powf(REEF_TRANSMISSION, crossed * self.growth)
    }
}

impl OpenWaterMapBuild {
    pub fn new(world_geometry: WorldGeometry, match_seed: u64) -> Self {
        let world_m = [world_geometry.width_m(), world_geometry.height_m()];
        let cells =
            world_m.map(|size_m| (size_m / CELL_M).round().clamp(2.0, MOST_CELLS_ACROSS) as usize);
        let count = cells[0] * cells[1];
        let longest_landforms = cells.map(|cells| cells.div_ceil(LONGEST_LANDFORMS_CELLS).max(2));
        Self {
            world_geometry,
            match_seed,
            map: OpenWaterMap {
                cells,
                world_m,
                shares: vec![[0; 2]; OPEN_WATER_SECTORS * count],
            },
            longest_landforms_m: Vec::with_capacity(longest_landforms[0] * longest_landforms[1]),
            longest_landforms,
            elevation_m: Vec::with_capacity(count),
            land: Vec::with_capacity(count),
            reefs: Vec::new(),
            steps_taken: 0,
        }
    }

    /// Takes one step and tells whether more remain.
    pub fn step(&mut self) -> bool {
        let rows = self.map.cells[1];
        let sampled = self.longest_landforms[1] + rows;
        let step = self.steps_taken;
        self.steps_taken += 1;
        if step < self.longest_landforms[1] {
            self.sample_longest_landforms(step);
        } else if step < sampled {
            self.sample_elevation(step - self.longest_landforms[1]);
        } else if step < sampled + HEADINGS {
            if step == sampled {
                self.find_shores();
            }
            self.sweep_heading(step - sampled);
        } else {
            self.spread_wind_sea(step - sampled - HEADINGS);
        }
        self.steps_taken < self.steps()
    }

    fn steps(&self) -> usize {
        self.longest_landforms[1] + 2 * self.map.cells[1] + HEADINGS
    }

    /// Keeps the map, once no steps remain, for `open_water_map`.
    pub fn keep(self) {
        debug_assert_eq!(self.steps_taken, self.steps());
        kept_map(self.world_geometry, self.match_seed).get_or_init(|| Arc::new(self.map));
    }

    /// The middle of one of the world's equal `parts`, by column and row.
    fn middle_m(&self, parts: [usize; 2], [column, row]: [usize; 2]) -> Vector {
        let [width_m, height_m] = self.map.world_m;
        Vector::new(
            ((column as f64 + 0.5) / parts[0] as f64 * width_m) as f32,
            (((row as f64 + 0.5) / parts[1] as f64 - 0.5) * height_m) as f32,
        )
    }

    fn sample_longest_landforms(&mut self, row: usize) {
        for column in 0..self.longest_landforms[0] {
            let position_m = self.middle_m(self.longest_landforms, [column, row]);
            self.longest_landforms_m.push(longest_landforms_elevation_m(
                self.world_geometry,
                self.match_seed,
                position_m,
            ));
        }
    }

    fn sample_elevation(&mut self, row: usize) {
        let cells = self.map.cells;
        let [columns, rows] = self.longest_landforms;
        let between = |cell: usize, axis: usize| {
            (cell as f64 + 0.5) / cells[axis] as f64 * self.longest_landforms[axis] as f64 - 0.5
        };
        let y = between(row, 1).clamp(0.0, (rows - 1) as f64);
        let lower_row = (y as usize).min(rows - 2);
        let y = (y - lower_row as f64) as f32;
        for column in 0..cells[0] {
            let (columns_about, x) = cyclic_neighbours(between(column, 0), columns);
            let along = |row: usize| {
                let [west, east] =
                    columns_about.map(|column| self.longest_landforms_m[row * columns + column]);
                west + (east - west) * x as f32
            };
            let (south, north) = (along(lower_row), along(lower_row + 1));
            let longest_landforms_m = south + (north - south) * y;
            self.elevation_m
                .push(if longest_landforms_m < DEEP_WATER_M {
                    longest_landforms_m
                } else {
                    broad_landform_elevation_m(
                        self.world_geometry,
                        self.match_seed,
                        self.middle_m(cells, [column, row]),
                    )
                });
        }
    }

    /// Finds the share of each cell that is land, by how far its coast lies from
    /// its centre along the slope there, and the cells that may hold a reef.
    fn find_shores(&mut self) {
        let [columns, rows] = self.map.cells;
        let at = |column: usize, row: usize| self.elevation_m[row * columns + column];
        for row in 0..rows {
            for column in 0..columns {
                let rise_m = [
                    0.5 * (at((column + 1) % columns, row)
                        - at((column + columns - 1) % columns, row)),
                    0.5 * (at(column, (row + 1).min(rows - 1)) - at(column, row.saturating_sub(1))),
                ];
                let fall_m = rise_m[0].abs() + rise_m[1].abs();
                let elevation_m = at(column, row);
                self.land
                    .push((0.5 + elevation_m / fall_m.max(1.0e-3)).clamp(0.0, 1.0));
                let [lowest_m, highest_m] = REEF_LANDFORM_M;
                if elevation_m + 0.5 * fall_m > lowest_m && elevation_m - 0.5 * fall_m < highest_m {
                    let position_m = self.middle_m(self.map.cells, [column, row]);
                    let growth = coral_growth_at(self.world_geometry, self.match_seed, position_m);
                    if growth > 0.0 {
                        self.reefs.push(ReefCell {
                            cell: row * columns + column,
                            elevation_m,
                            rise_m,
                            growth: growth as f32,
                        });
                    }
                }
            }
        }
    }

    fn sweep_heading(&mut self, heading: usize) {
        let sector = heading / HEADINGS_PER_SECTOR;
        let within = (heading % HEADINGS_PER_SECTOR) as f64 + 0.5;
        let sectors = sector as f64 + within / HEADINGS_PER_SECTOR as f64 - 0.5;
        let heading_rad = sectors * std::f64::consts::TAU / OPEN_WATER_SECTORS as f64;
        let cells = self.map.cells;
        let first = sector * cells[0] * cells[1];
        // From cell to cell the sweep moves one along its main axis.
        let (north, east) = libm::sincos(heading_rad);
        let cell_m = [0, 1].map(|axis| self.map.world_m[axis] / cells[axis] as f64);
        let step = [east / cell_m[0], north / cell_m[1]];
        let step = step.map(|along| (along / step[0].abs().max(step[1].abs())) as f32);
        let mut stopped = self.land.clone();
        for reef in &self.reefs {
            stopped[reef.cell] = 1.0 - (1.0 - stopped[reef.cell]) * reef.passing_share(step);
        }
        let shares = &mut self.map.shares[first..];
        sweep(
            cells,
            self.map.world_m,
            &stopped,
            heading_rad,
            |cell, arriving| {
                for (stored, share) in shares[cell].iter_mut().zip(arriving) {
                    *stored += stored_share(share / HEADINGS_PER_SECTOR as f32);
                }
            },
        );
    }

    fn spread_wind_sea(&mut self, row: usize) {
        let [columns, rows] = self.map.cells;
        for column in 0..columns {
            let at = |sector: usize| (sector * rows + row) * columns + column;
            let along: [f32; OPEN_WATER_SECTORS] =
                std::array::from_fn(|sector| f32::from(self.map.shares[at(sector)][0]));
            for sector in 0..OPEN_WATER_SECTORS {
                let share: f32 = COS_SQUARED_WEIGHTS
                    .iter()
                    .enumerate()
                    .map(|(offset, weight)| {
                        weight
                            * along[(sector + OPEN_WATER_SECTORS - 3 + offset) % OPEN_WATER_SECTORS]
                    })
                    .sum();
                self.map.shares[at(sector)][0] = share as u16;
            }
        }
    }
}

/// cos² of the three sectors either side of a direction, summing to 1.
const COS_SQUARED_WEIGHTS: [f32; 7] = [
    0.036_611_65,
    0.125,
    0.213_388_35,
    0.25,
    0.213_388_35,
    0.125,
    0.036_611_65,
];

fn stored_share(share: f32) -> u16 {
    (share * f32::from(u16::MAX) + 0.5) as u16
}

/// Calls `visit` with each cell and the shares of the wind sea and the swell
/// that arrive at it travelling toward `heading_rad`: a line of cells across
/// the heading at a time, downwind. Around the world the sweep goes twice, so
/// that its second round starts from what lies upwind; beyond the poles lies
/// land.
///
/// Inlined into `OpenWaterMapBuild::step`, WebAssembly takes half as long again.
#[inline(never)]
fn sweep(
    [columns, rows]: [usize; 2],
    world_m: [f64; 2],
    stopped: &[f32],
    heading_rad: f64,
    mut visit: impl FnMut(usize, [f32; 2]),
) {
    let cell_m = [world_m[0] / columns as f64, world_m[1] / rows as f64];
    let (north, east) = libm::sincos(heading_rad);
    let zonal = east.abs() / cell_m[0] >= north.abs() / cell_m[1];
    // The sweep's axis, then the one across it.
    let (toward, sideways, cell_m, lines, line_cells) = if zonal {
        (east, north, cell_m, columns, rows)
    } else {
        (north, east, [cell_m[1], cell_m[0]], rows, columns)
    };
    // What is left to grow over half a step.
    let half_step_m = (0.5 * cell_m[0] / toward.abs()) as f32;
    let left = [WIND_SEA_DISTANCE_SCALE_M, SWELL_RECOVERY_M]
        .map(|scale_m| libm::expf(-half_step_m / scale_m));
    let upwind = -sideways / toward.abs() * cell_m[0] / cell_m[1];
    let lower = f64::floor(upwind);
    let upper_weight = (upwind - lower) as f32;
    let lower = lower as i64;
    let mut line = vec![[0.0_f32; 2]; line_cells];
    let mut next = vec![[0.0_f32; 2]; line_cells];
    let rounds = if zonal { 2 } else { 1 };
    for step in 0..rounds * lines {
        let along = if toward > 0.0 {
            step % lines
        } else {
            lines - 1 - step % lines
        };
        for (across, next) in next.iter_mut().enumerate() {
            let from = |across: i64| {
                if zonal {
                    usize::try_from(across)
                        .ok()
                        .and_then(|across| line.get(across))
                        .map_or([0.0; 2], |shares| *shares)
                } else {
                    line[across.rem_euclid(line_cells as i64) as usize]
                }
            };
            let across_from = across as i64 + lower;
            let (nearer, farther) = (from(across_from), from(across_from + 1));
            let cell = if zonal {
                across * columns + along
            } else {
                along * columns + across
            };
            let arriving = [0, 1].map(|kind| {
                let share = nearer[kind] * (1.0 - upper_weight) + farther[kind] * upper_weight;
                (1.0 - (1.0 - share) * left[kind]).min(LARGEST_SHARE)
            });
            if step + lines >= rounds * lines {
                visit(cell, arriving);
            }
            for kind in 0..2 {
                next[kind] = (1.0 - (1.0 - arriving[kind]) * left[kind]) * (1.0 - stopped[cell]);
            }
        }
        std::mem::swap(&mut line, &mut next);
    }
}
