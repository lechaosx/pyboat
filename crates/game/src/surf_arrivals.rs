use std::collections::BTreeMap;

use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

use super::procedural_terrain_surface_causes;

/// About as long as this, for a whole number of tiles around the world. Longer
/// cells would move the waterline visibly.
const CELL_M: f64 = 4.0;
const TILE_CELLS: usize = 64;
/// How many tiles' beds around its own a tile's waves are followed over.
/// Neighbours agree where the first waves come from deep water within them.
/// Compromise: here and there those come from farther away over wide shallows,
/// and a front breaks off at the border.
const MARGIN_TILES: usize = 2;
const REGION_TILES: usize = 2 * MARGIN_TILES + 1;
const REGION_CELLS: usize = REGION_TILES * TILE_CELLS;
/// Waves set out from water this deep, at first at once everywhere and from the
/// second depth on at their speed. From a single depth they would set out in
/// steps of whole cells, which show as notches in the swell.
const FROM_DEPTH_M: [f32; 2] = [10.0, 8.0];
/// The depth whose speed the last bore keeps on its way up the shore, by its
/// own height. Chosen.
const LEAST_DEPTH_M: f32 = 0.35;
/// Levels farther apart would noticeably bend and speed the fronts between them.
const LEVEL_SPACING_M: f32 = 0.5;
/// A level is prepared once the tide is this close to needing it.
const LEVEL_AHEAD_M: f32 = 0.05;
/// How far beyond the view arrivals are prepared.
const AHEAD_M: f32 = 128.0;
/// Blocks of cells whose corners all lie outside these heights are not sampled
/// further: at every tide they are deep water or dry land.
const BLOCK_CELLS: usize = 4;
const TILE_BLOCKS: usize = TILE_CELLS / BLOCK_CELLS;
const NEAR_SHORE_M: [f32; 2] = [-14.0, 4.0];
const ROWS_PER_STEP: usize = 32;

/// By column, which wrap around the world, and row, from the world's origin.
type Tile = [i64; 2];

/// When waves reach the shallows: how long a wave needs from deep water to each
/// place about a view. Fronts that follow it turn toward beaches and bend
/// around headlands.
///
/// It follows from the seed, the place and the tide. The world is divided into
/// tiles, each worked out from its own surroundings alone at fixed levels of the
/// tide, so everyone finds the same times whichever way they came.
///
/// Compromises: waves set out at once all along the shallows, wherever the sea
/// comes from, because they turn to face a beach before they break on it; they
/// run as fast as long waves, a little faster than surf does in its deepest
/// water; no ice stops them; and tides between two levels blend the levels'
/// times. Waves also cross dry land, as slowly as the last bore, so ponds have
/// waves, and behind a spit or a flat that has just dried they can come over it
/// before those that go around, and run out from the lee shore. If land stopped
/// them, water there would have waves at one level of the tide and none at the
/// next.
pub struct SurfArrivals {
    world_geometry: WorldGeometry,
    match_seed: u64,
    /// How many tiles go around the world.
    columns: i64,
    cell_m: f64,
    grounds: BTreeMap<Tile, Ground>,
    /// By tile and tide level. Infinite where no deep water lies near.
    arrivals_s: BTreeMap<(Tile, i32), Vec<f32>>,
    work: Option<Work>,
}

/// A tile's cells.
struct Ground {
    bed_m: Vec<f32>,
    /// `procedural_coastal_sediment_amount`, 0 where waves never break.
    sand: Vec<f32>,
}

/// One cell of the map.
#[derive(Clone, Copy, Debug)]
pub struct SurfCell {
    pub bed_m: f32,
    /// As `procedural_coastal_sediment_amount`, 0 where waves never break.
    pub sand: f32,
    /// When a wave that set out at 0 reaches it, linear between the tide's levels.
    /// Infinite where no deep water lies near.
    pub arrival_s: f32,
}

enum Work {
    Ground(GroundBuild),
    Arrivals(ArrivalBuild),
}

struct GroundBuild {
    tile: Tile,
    /// The bed at the blocks' corners.
    corners_m: Vec<f32>,
    ground: Ground,
    blocks_done: usize,
}

struct ArrivalBuild {
    tile: Tile,
    level: i32,
    /// The time a wave needs to cross each cell of the region.
    crossing_s: Vec<f32>,
    arrival_s: Vec<f32>,
    beds_read: usize,
    sweep_steps: usize,
    /// The most any time has changed in this round of sweeps.
    changed_s: f32,
}

impl SurfArrivals {
    pub fn new(world_geometry: WorldGeometry, match_seed: u64) -> Self {
        let columns = (world_geometry.width_m() / (CELL_M * TILE_CELLS as f64)).round();
        Self {
            world_geometry,
            match_seed,
            columns: columns as i64,
            cell_m: world_geometry.width_m() / (columns * TILE_CELLS as f64),
            grounds: BTreeMap::new(),
            arrivals_s: BTreeMap::new(),
            work: None,
        }
    }

    /// Does a small part of what a view of `view_size_m` about `centre_m` and
    /// its surroundings still lack, the nearest first, and tells whether more
    /// remains. A page takes as many steps a frame as it has time for, and asks
    /// for no more of the world than where surf can be seen: a view kilometres
    /// wide takes much memory and some long steps.
    pub fn step(&mut self, centre_m: Vector, view_size_m: [f32; 2], tide_m: f32) -> bool {
        if self.work.is_none() {
            self.work = self.next_work(centre_m, view_size_m, tide_m);
        }
        let done = match &mut self.work {
            None => return false,
            Some(Work::Ground(build)) => {
                let (geometry, seed, cell_m) = (self.world_geometry, self.match_seed, self.cell_m);
                build.step(|cells| {
                    let place_m = geometry.wrap_position_m(cells.map(|cells| cells * cell_m));
                    let place_m = Vector::new(place_m[0] as f32, place_m[1] as f32);
                    let causes = procedural_terrain_surface_causes(geometry, seed, place_m);
                    [causes.elevation_m, causes.coastal_sediment_amount]
                })
            }
            Some(Work::Arrivals(build)) => build.step(&self.grounds, self.columns, self.cell_m),
        };
        if done {
            match self.work.take() {
                Some(Work::Ground(build)) => {
                    self.grounds.insert(build.tile, build.ground);
                }
                Some(Work::Arrivals(build)) => {
                    let first = MARGIN_TILES * TILE_CELLS;
                    let arrival_s = build
                        .arrival_s
                        .chunks(REGION_CELLS)
                        .skip(first)
                        .take(TILE_CELLS)
                        .flat_map(|row| &row[first..first + TILE_CELLS])
                        .copied()
                        .collect();
                    self.arrivals_s.insert((build.tile, build.level), arrival_s);
                }
                None => {}
            }
        }
        true
    }

    /// The cells' side.
    pub fn cell_m(&self) -> f64 {
        self.cell_m
    }

    /// A cell counted from the world's origin. None where that is not worked out
    /// yet.
    pub fn cell(&self, column: i64, row: i64, tide_m: f32) -> Option<SurfCell> {
        let side = TILE_CELLS as i64;
        let tile = self.wrapped([column.div_euclid(side), row.div_euclid(side)]);
        let index = (row.rem_euclid(side) * side + column.rem_euclid(side)) as usize;
        let ground = self.grounds.get(&tile)?;
        let level = f32::floor(tide_m / LEVEL_SPACING_M);
        let rise = tide_m / LEVEL_SPACING_M - level;
        let at = |level: i32| Some(self.arrivals_s.get(&(tile, level))?[index]);
        let [lower_s, upper_s] = [at(level as i32)?, at(level as i32 + 1)?];
        Some(SurfCell {
            bed_m: ground.bed_m[index],
            sand: ground.sand[index],
            arrival_s: if lower_s.is_finite() && upper_s.is_finite() {
                lower_s + rise * (upper_s - lower_s)
            } else {
                f32::INFINITY
            },
        })
    }

    fn wrapped(&self, [column, row]: Tile) -> Tile {
        [column.rem_euclid(self.columns), row]
    }

    fn next_work(&mut self, centre_m: Vector, view_size_m: [f32; 2], tide_m: f32) -> Option<Work> {
        let tile_m = (self.cell_m * TILE_CELLS as f64) as f32;
        let tiles =
            [(centre_m.x, view_size_m[0]), (centre_m.y, view_size_m[1])].map(|(at, size)| {
                let half_m = 0.5 * size + AHEAD_M;
                [at - half_m, at + half_m].map(|m| f32::floor(m / tile_m) as i64)
            });
        let levels = [-LEVEL_AHEAD_M, LEVEL_AHEAD_M]
            .map(|ahead_m| f32::floor((tide_m + ahead_m) / LEVEL_SPACING_M) as i32);
        let levels = levels[0]..=levels[1] + 1;

        let columns = self.columns;
        let near = |tile: Tile, tiles_away: i64| {
            let [across, up] = tiles.map(|[first, last]| (first - tiles_away, last + tiles_away));
            (tile[0] - across.0).rem_euclid(columns) <= across.1 - across.0
                && (up.0..=up.1).contains(&tile[1])
        };
        // What a view turning back needs is kept a tile longer.
        self.grounds
            .retain(|&tile, _| near(tile, MARGIN_TILES as i64 + 1));
        self.arrivals_s
            .retain(|&(tile, level), _| near(tile, 1) && levels.contains(&level));

        let mut wanted: Vec<Tile> = (tiles[1][0]..=tiles[1][1])
            .flat_map(|row| (tiles[0][0]..=tiles[0][1]).map(move |column| [column, row]))
            .collect();
        let away = |tile: &Tile| {
            let [x, y] = tile.map(|index| (index as f32 + 0.5) * tile_m);
            (Vector::new(x, y) - centre_m).length_squared()
        };
        wanted.sort_by(|a, b| away(a).total_cmp(&away(b)));
        for tile in wanted {
            let tile = self.wrapped(tile);
            for level in levels.clone() {
                if self.arrivals_s.contains_key(&(tile, level)) {
                    continue;
                }
                let Some(ground) = self.grounds.get(&tile) else {
                    return Some(Work::Ground(GroundBuild::new(tile)));
                };
                let from_m = level as f32 * LEVEL_SPACING_M - FROM_DEPTH_M[0];
                if ground.bed_m.iter().all(|&bed_m| bed_m <= from_m) {
                    self.arrivals_s
                        .insert((tile, level), vec![0.0; TILE_CELLS * TILE_CELLS]);
                    continue;
                }
                return Some(
                    region(tile)
                        .map(|near| self.wrapped(near))
                        .find(|near| !self.grounds.contains_key(near))
                        .map_or_else(
                            || Work::Arrivals(ArrivalBuild::new(tile, level)),
                            |missing| Work::Ground(GroundBuild::new(missing)),
                        ),
                );
            }
        }
        None
    }
}

/// The tiles whose beds a tile's waves cross, row by row.
fn region([column, row]: Tile) -> impl Iterator<Item = Tile> {
    let margin = MARGIN_TILES as i64;
    (row - margin..=row + margin)
        .flat_map(move |row| (column - margin..=column + margin).map(move |column| [column, row]))
}

impl GroundBuild {
    fn new(tile: Tile) -> Self {
        Self {
            tile,
            corners_m: Vec::with_capacity((TILE_BLOCKS + 1) * (TILE_BLOCKS + 1)),
            ground: Ground {
                bed_m: vec![0.0; TILE_CELLS * TILE_CELLS],
                sand: vec![0.0; TILE_CELLS * TILE_CELLS],
            },
            blocks_done: 0,
        }
    }

    /// Samples a row of blocks' corners or one block, with `ground` giving the
    /// bed and sand so many cells from the world's origin, and tells whether
    /// that was the last.
    fn step(&mut self, ground: impl Fn([f64; 2]) -> [f32; 2]) -> bool {
        let origin = self.tile.map(|index| (index * TILE_CELLS as i64) as f64);
        let at = |cells: [f64; 2]| ground([origin[0] + cells[0], origin[1] + cells[1]]);
        let across = TILE_BLOCKS + 1;
        if self.corners_m.len() < across * across {
            let row = (self.corners_m.len() / across * BLOCK_CELLS) as f64;
            self.corners_m
                .extend((0..across).map(|column| at([(column * BLOCK_CELLS) as f64, row])[0]));
            return false;
        }
        let [column, row] = [
            self.blocks_done % TILE_BLOCKS,
            self.blocks_done / TILE_BLOCKS,
        ];
        let corner = row * across + column;
        let corners_m = [corner, corner + 1, corner + across, corner + across + 1]
            .map(|corner| self.corners_m[corner]);
        let sampled = !(corners_m.iter().all(|&ground_m| ground_m < NEAR_SHORE_M[0])
            || corners_m.iter().all(|&ground_m| ground_m > NEAR_SHORE_M[1]));
        for cell in 0..BLOCK_CELLS * BLOCK_CELLS {
            let column = column * BLOCK_CELLS + cell % BLOCK_CELLS;
            let row = row * BLOCK_CELLS + cell / BLOCK_CELLS;
            let [bed_m, sand] = if sampled {
                at([column as f64 + 0.5, row as f64 + 0.5])
            } else {
                [corners_m[0], 0.0]
            };
            self.ground.bed_m[row * TILE_CELLS + column] = bed_m;
            self.ground.sand[row * TILE_CELLS + column] = sand;
        }
        self.blocks_done += 1;
        self.blocks_done == TILE_BLOCKS * TILE_BLOCKS
    }
}

impl ArrivalBuild {
    fn new(tile: Tile, level: i32) -> Self {
        Self {
            tile,
            level,
            crossing_s: vec![0.0; REGION_CELLS * REGION_CELLS],
            arrival_s: vec![f32::INFINITY; REGION_CELLS * REGION_CELLS],
            beds_read: 0,
            sweep_steps: 0,
            changed_s: 0.0,
        }
    }

    /// Reads a tile's bed or sweeps some rows, and tells whether the times stand.
    fn step(&mut self, grounds: &BTreeMap<Tile, Ground>, columns: i64, cell_m: f64) -> bool {
        const STEPS_PER_SWEEP: usize = REGION_CELLS / ROWS_PER_STEP;
        /// Further rounds would change no time by more than this.
        const SETTLED_S: f32 = 1.0e-3;
        if let Some([column, row]) = region(self.tile).nth(self.beds_read) {
            let ground = &grounds[&[column.rem_euclid(columns), row]];
            self.read_bed(&ground.bed_m, cell_m as f32);
            self.beds_read += 1;
            return false;
        }
        let sweep = self.sweep_steps / STEPS_PER_SWEEP % 4;
        let first = self.sweep_steps % STEPS_PER_SWEEP * ROWS_PER_STEP;
        for row in first..first + ROWS_PER_STEP {
            self.sweep_row(row, [sweep % 2 == 1, sweep >= 2]);
        }
        self.sweep_steps += 1;
        if !self.sweep_steps.is_multiple_of(4 * STEPS_PER_SWEEP) {
            return false;
        }
        std::mem::take(&mut self.changed_s) < SETTLED_S
    }

    fn read_bed(&mut self, bed_m: &[f32], cell_m: f32) {
        const GRAVITY_M_S2: f32 = 9.81;
        let [from_m, full_m] = FROM_DEPTH_M;
        let tide_m = self.level as f32 * LEVEL_SPACING_M;
        let first = self.beds_read / REGION_TILES * TILE_CELLS * REGION_CELLS
            + self.beds_read % REGION_TILES * TILE_CELLS;
        for (row, bed_m) in bed_m.chunks(TILE_CELLS).enumerate() {
            for (column, bed_m) in bed_m.iter().enumerate() {
                let cell = first + row * REGION_CELLS + column;
                let depth_m = tide_m - bed_m;
                let speed_m_s = f32::sqrt(GRAVITY_M_S2 * depth_m.max(LEAST_DEPTH_M));
                let delayed = (from_m - depth_m) / (from_m - full_m);
                self.crossing_s[cell] = cell_m / speed_m_s * delayed.clamp(0.0, 1.0);
                if depth_m >= from_m {
                    self.arrival_s[cell] = 0.0;
                }
            }
        }
    }

    /// Lets waves on into a row's cells from the neighbours they reach first, by
    /// the fast sweeping method (Zhao 2005, Math. Comp. 74). `back` counts
    /// columns and rows from the far end.
    fn sweep_row(&mut self, row: usize, back: [bool; 2]) {
        const LAST: usize = REGION_CELLS - 1;
        let row = if back[1] { LAST - row } else { row };
        for column in 0..REGION_CELLS {
            let column = if back[0] { LAST - column } else { column };
            let cell = row * REGION_CELLS + column;
            let earliest = |index: usize, stride: usize| {
                let before = if index > 0 {
                    self.arrival_s[cell - stride]
                } else {
                    f32::INFINITY
                };
                let after = if index < LAST {
                    self.arrival_s[cell + stride]
                } else {
                    f32::INFINITY
                };
                before.min(after)
            };
            let (across_s, along_s) = (earliest(column, 1), earliest(row, REGION_CELLS));
            let here_s = self.arrival_s[cell];
            if across_s.min(along_s) >= here_s {
                continue;
            }
            let crossing_s = self.crossing_s[cell];
            let apart_s = (across_s - along_s).abs();
            let arrival_s = if apart_s < crossing_s {
                0.5 * (across_s
                    + along_s
                    + f32::sqrt(2.0 * crossing_s * crossing_s - apart_s * apart_s))
            } else {
                across_s.min(along_s) + crossing_s
            };
            if arrival_s < here_s {
                self.changed_s = self.changed_s.max(here_s - arrival_s);
                self.arrival_s[cell] = arrival_s;
            }
        }
    }
}
