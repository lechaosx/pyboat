use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use physics::glamx::Vec2 as Vector;
use simulation::WorldGeometry;

use super::{coral_growth_at, landform_outline};

/// The directions of travel a node holds, `TAU / 16` apart from east.
pub const OPEN_WATER_SECTORS: usize = 16;
const HEADINGS_PER_SECTOR: usize = 2;
const HEADINGS: usize = OPEN_WATER_SECTORS * HEADINGS_PER_SECTOR;
/// About as far apart as this, for a whole number of nodes around the world.
const NODE_SPACING_M: f64 = 128.0;
/// Neighbours share most of the land about them, so that a tile of 64 nodes
/// takes little longer than one node.
const TILE_NODES: i64 = 8;
/// Land is looked at in cells as long as the nodes' spacing over this many cells
/// from a node, in cells twice as long until twice as far, and so on. Waves then
/// come within 2 to 4% of a fully grown sea's height at the median place, and 5 to
/// 14% at nine in ten, of those over finely traced land and reefs. Their mean over
/// the default world's deep water is right within 1% in winds of 5 to 30 m/s, but
/// poleward of the reefs up to 4% too high at 30 m/s.
const CELLS_OUT: usize = 6;
/// Cells double in length up to 4 km, which reach 25 km from a node.
/// Compromise: waves from beyond that all have the shares they have there on
/// average over 12 worlds of the default size, land and reefs counted.
const LAND_LEVELS: u32 = 6;
const SHARES_FROM_AFAR: [f32; 2] = [0.48, 0.71];
/// Land in a longer cell stands in blocks about this wide, and waves crossing the
/// cell meet several. Fitted to finely traced water.
const LAND_BLOCK_M: f64 = 800.0;
/// Nodes store open distances F as 1 − exp(−F / L), which keeps short ones
/// fine and averages neighbouring directions by about the seas they let grow.
/// `WIND_SEA_DISTANCE_SCALE_M` in ocean-waves.wgsl mirrors it.
const WIND_SEA_DISTANCE_SCALE_M: f64 = 16_000.0;
/// Behind land the swell's energy recovers as 1 − exp(−F / L). Compromise: this
/// distance is chosen. The recovery stands in for the spread of directions a
/// real swell arrives from, which fills an island's lee.
const SWELL_RECOVERY_M: f64 = 6_000.0;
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

/// By sector, the wind sea's share, over the directions within 90° of the
/// sector's weighted by cos² as they feed its waves, then the swell's along the
/// sector alone, of 65535.
type NodeShares = [[u16; 2]; OPEN_WATER_SECTORS];

/// How far waves came over open water to a place, by the direction they travel
/// toward, which gives lees, bays and channels their smaller seas. It follows
/// from the seed and the land within 25 km.
///
/// Each node of a lattice looks along 32 headings for the land of the broad
/// landform. From cell to cell the shares grow over the step, and the part of a
/// cell that is land stops as much of them, as a reef does most.
///
/// Whoever needs a node first works out its tile at once, which takes a
/// millisecond or two on a desktop, so nobody waits for one or does without.
/// What is kept only saves time: a tile comes out the same whoever asks and
/// whenever.
///
/// Compromises: waves keep their heading, so they neither bend around headlands
/// nor turn toward shallows; coves and islets under about 200 m across blur,
/// which leaves higher waves in narrow coves; and tides and sea ice stop no
/// waves.
pub struct OpenWater {
    /// The nodes about the place and how much each counts.
    nodes: [(NodeShares, f64); 4],
}

/// The open water about a place.
pub fn open_water(world_geometry: WorldGeometry, match_seed: u64, position_m: Vector) -> OpenWater {
    let lattice = Lattice::new(world_geometry, 0);
    let place = lattice.cell_at(position_m.as_dvec2().into());
    let lower = place.map(f64::floor);
    let [x, y] = [0, 1].map(|axis| place[axis] - lower[axis]);
    let [column, row] = lower.map(|cell| cell as i64);
    let node = |column, row| node_shares(&lattice, match_seed, [column, row]);
    OpenWater {
        nodes: [
            (node(column, row), (1.0 - x) * (1.0 - y)),
            (node(column + 1, row), x * (1.0 - y)),
            (node(column, row + 1), (1.0 - x) * y),
            (node(column + 1, row + 1), x * y),
        ],
    }
}

impl OpenWater {
    /// The open water a wind sea travelling toward `direction_rad` grew over.
    pub fn wind_sea_open_water_m(&self, direction_rad: f64) -> f64 {
        let share = self.share(direction_rad, 0);
        let distance_m = -WIND_SEA_DISTANCE_SCALE_M * libm::log(1.0 - share);
        distance_m * (1.0 + distance_m / TRUE_DISTANCE_M)
    }

    /// The share of its energy a swell travelling toward `direction_rad` keeps.
    pub fn swell_share(&self, direction_rad: f64) -> f64 {
        self.share(direction_rad, 1)
    }

    /// Linear between nodes and between sectors.
    fn share(&self, direction_rad: f64, kind: usize) -> f64 {
        let sector = direction_rad / std::f64::consts::TAU * OPEN_WATER_SECTORS as f64;
        let lower = f64::floor(sector);
        let turn = sector - lower;
        let lower = (lower as i64).rem_euclid(OPEN_WATER_SECTORS as i64) as usize;
        let upper = (lower + 1) % OPEN_WATER_SECTORS;
        let share: f64 = self
            .nodes
            .iter()
            .map(|(node, weight)| {
                let [lower, upper] = [lower, upper].map(|sector| f64::from(node[sector][kind]));
                weight * (lower + (upper - lower) * turn)
            })
            .sum();
        share / f64::from(u16::MAX)
    }
}

/// The nodes about a view. Wide views take a coarser lattice, whose nodes are
/// worked out from coarser cells, so that a view of any size takes as long.
#[derive(Clone, Copy, PartialEq)]
pub struct OpenWaterGrid {
    world_geometry: WorldGeometry,
    match_seed: u64,
    level: u32,
    first: [i64; 2],
    last: [i64; 2],
}

/// Along each side of a grid at most.
pub const OPEN_WATER_GRID_NODES: usize = 32;

impl OpenWaterGrid {
    /// The nodes to read up to `reach_m` east or west and north or south of a
    /// place from. Those beyond a whole world away read as the outermost ones.
    pub fn new(
        world_geometry: WorldGeometry,
        match_seed: u64,
        centre_m: [f64; 2],
        reach_m: [f64; 2],
    ) -> Self {
        let world_m = [world_geometry.width_m(), world_geometry.height_m()];
        let reach_m = [0, 1].map(|axis| f64::min(reach_m[axis], world_m[axis]));
        let mut level = 0;
        let mut lattice = Lattice::new(world_geometry, level);
        while (0..2).any(|axis| {
            2.0 * reach_m[axis] / lattice.cell_m[axis] + 3.0 > OPEN_WATER_GRID_NODES as f64
        }) {
            level += 1;
            lattice = Lattice::new(world_geometry, level);
        }
        let at =
            |side: f64| lattice.cell_at([0, 1].map(|axis| centre_m[axis] + side * reach_m[axis]));
        Self {
            world_geometry,
            match_seed,
            level,
            first: at(-1.0).map(|cell| cell.floor() as i64),
            last: at(1.0).map(|cell| cell.floor() as i64 + 1),
        }
    }

    /// Works out one tile that the nodes are missing, ahead of their use, or
    /// tells that none is.
    pub fn work_ahead(&self) -> bool {
        let lattice = Lattice::new(self.world_geometry, self.level);
        let [columns, rows] = [0, 1].map(|axis| {
            self.first[axis].div_euclid(TILE_NODES)..=self.last[axis].div_euclid(TILE_NODES)
        });
        rows.flat_map(|row| columns.clone().map(move |column| [column, row]))
            .any(|tile| {
                let node = lattice.within(tile.map(|tile| tile * TILE_NODES));
                kept_tile(
                    &lattice,
                    self.match_seed,
                    node.map(|node| node / TILE_NODES),
                )
                .1
            })
    }

    /// The first node's place from `origin_m`, then the nodes' spacing.
    pub fn rows_m(&self, origin_m: [f64; 2]) -> [f32; 4] {
        let lattice = Lattice::new(self.world_geometry, self.level);
        let first_m = lattice.middle_m(self.first);
        [
            (first_m[0] - origin_m[0]) as f32,
            (first_m[1] - origin_m[1]) as f32,
            lattice.cell_m[0] as f32,
            lattice.cell_m[1] as f32,
        ]
    }

    /// `OPEN_WATER_GRID_NODES` rows of as many nodes for each sector, and one
    /// more such layer with the sectors' means. The outermost nodes fill what is
    /// left.
    pub fn shares(&self) -> Vec<[u16; 2]> {
        const LAYER: usize = OPEN_WATER_GRID_NODES * OPEN_WATER_GRID_NODES;
        let lattice = Lattice::new(self.world_geometry, self.level);
        let mut shares = vec![[0; 2]; (OPEN_WATER_SECTORS + 1) * LAYER];
        for index in 0..LAYER {
            let along = [index % OPEN_WATER_GRID_NODES, index / OPEN_WATER_GRID_NODES];
            let node =
                [0, 1].map(|axis| (self.first[axis] + along[axis] as i64).min(self.last[axis]));
            let node = node_shares(&lattice, self.match_seed, node);
            for (sector, stored) in node.into_iter().enumerate() {
                shares[sector * LAYER + index] = stored;
            }
            shares[OPEN_WATER_SECTORS * LAYER + index] = [0, 1].map(|kind| {
                let sum: u32 = node.iter().map(|shares| u32::from(shares[kind])).sum();
                (sum / OPEN_WATER_SECTORS as u32) as u16
            });
        }
        shares
    }
}

/// Equal cells over the whole world, twice as long at each level as at the one
/// before. Nodes stand in their middles.
#[derive(Clone, Copy)]
struct Lattice {
    world_geometry: WorldGeometry,
    level: u32,
    cells: [i64; 2],
    cell_m: [f64; 2],
}

impl Lattice {
    fn new(world_geometry: WorldGeometry, level: u32) -> Self {
        let world_m = [world_geometry.width_m(), world_geometry.height_m()];
        let cell_m = NODE_SPACING_M * f64::from(1_u32 << level);
        let cells = world_m.map(|side_m| (side_m / cell_m).round().max(1.0));
        Self {
            world_geometry,
            level,
            cells: cells.map(|cells| cells as i64),
            cell_m: [world_m[0] / cells[0], world_m[1] / cells[1]],
        }
    }

    /// The cell of the world that stands at a column and row past the seam or a
    /// pole.
    fn within(&self, [column, row]: [i64; 2]) -> [i64; 2] {
        [
            column.rem_euclid(self.cells[0]),
            row.clamp(0, self.cells[1] - 1),
        ]
    }

    /// The middle of a cell, by column and row; also of those past the seam and
    /// the poles.
    fn middle_m(&self, [column, row]: [i64; 2]) -> [f64; 2] {
        [
            (column as f64 + 0.5) * self.cell_m[0],
            (row as f64 + 0.5) * self.cell_m[1] - 0.5 * self.world_geometry.height_m(),
        ]
    }

    /// A place's column and row, whole in the middle of cells.
    fn cell_at(&self, position_m: [f64; 2]) -> [f64; 2] {
        [
            position_m[0] / self.cell_m[0] - 0.5,
            (position_m[1] + 0.5 * self.world_geometry.height_m()) / self.cell_m[1] - 0.5,
        ]
    }
}

/// World sides, seed, level, then the tile's column and row.
type TileKey = ([u64; 2], u64, u32, [i64; 2]);
type Tile = [NodeShares; (TILE_NODES * TILE_NODES) as usize];

/// The tiles in use, and those that were before there were `MOST_TILES`.
#[derive(Default)]
struct KeptTiles {
    recent: HashMap<TileKey, Arc<Tile>>,
    older: HashMap<TileKey, Arc<Tile>>,
}

/// Of 4 KB each. A view needs up to 25 and a boat one to four, of which a full
/// match has 64.
const MOST_TILES: usize = 256;

static TILES: LazyLock<Mutex<KeptTiles>> = LazyLock::new(Mutex::default);

impl KeptTiles {
    fn get(&mut self, key: &TileKey) -> Option<Arc<Tile>> {
        if let Some(tile) = self.recent.get(key) {
            return Some(Arc::clone(tile));
        }
        let tile = self.older.remove(key)?;
        self.keep(*key, Arc::clone(&tile));
        Some(tile)
    }

    fn keep(&mut self, key: TileKey, tile: Arc<Tile>) {
        if self.recent.len() == MOST_TILES {
            self.older = std::mem::take(&mut self.recent);
        }
        self.recent.insert(key, tile);
    }
}

/// Past the poles, which solid ice keeps boats from, the outermost rows stand.
fn node_shares(lattice: &Lattice, match_seed: u64, [column, row]: [i64; 2]) -> NodeShares {
    let node = lattice.within([column, row]);
    let tile = node.map(|node| node / TILE_NODES);
    let shares = kept_tile(lattice, match_seed, tile).0;
    let [column, row] = node.map(|node| node % TILE_NODES);
    shares[(row * TILE_NODES + column) as usize]
}

/// A tile, and whether it was missing.
fn kept_tile(lattice: &Lattice, match_seed: u64, tile: [i64; 2]) -> (Arc<Tile>, bool) {
    let world = lattice.world_geometry;
    let key = (
        [world.width_m().to_bits(), world.height_m().to_bits()],
        match_seed,
        lattice.level,
        tile,
    );
    let kept = TILES.lock().unwrap().get(&key);
    if let Some(kept) = kept {
        return (kept, false);
    }
    // Others may read the tiles meanwhile, or work out the same one.
    let made = Arc::new(work_out(lattice, match_seed, tile));
    TILES.lock().unwrap().keep(key, Arc::clone(&made));
    (made, true)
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

/// The land of one level about a tile.
struct Land {
    lattice: Lattice,
    first: [i64; 2],
    columns: usize,
    /// The share of the waves reaching each cell that passes its land.
    passing: Vec<f32>,
    reefs: Vec<ReefCell>,
}

impl Land {
    /// The land to read up to `reach_m` from places between `lowest_m` and
    /// `highest_m`.
    fn new(lattice: Lattice, match_seed: u64, corners_m: [[f64; 2]; 2], reach_m: f64) -> Self {
        let world_geometry = lattice.world_geometry;
        let [lowest, highest] = corners_m.map(|corner_m| lattice.cell_at(corner_m));
        let reach = lattice.cell_m.map(|cell_m| reach_m / cell_m);
        // Slopes take one more cell either way.
        let first = [0, 1].map(|axis| (lowest[axis] - reach[axis]).floor() as i64 - 1);
        let last = [0, 1].map(|axis| (highest[axis] + reach[axis]).floor() as i64 + 2);
        let [columns, rows] = [0, 1].map(|axis| (last[axis] - first[axis] + 1) as usize);
        let middle_m = move |cell: usize| {
            let along = [cell % columns, cell / columns];
            let middle_m = lattice.middle_m([0, 1].map(|axis| first[axis] + along[axis] as i64));
            let [x, y] = world_geometry.wrap_position_m(middle_m);
            Vector::new(x as f32, y as f32)
        };
        let outlines: Vec<_> = (0..columns * rows)
            .map(|cell| {
                let middle_m = middle_m(cell);
                // Beyond the poles lies land.
                (f64::from(middle_m.y).abs() < 0.5 * world_geometry.height_m())
                    .then(|| landform_outline(world_geometry, match_seed, middle_m, lattice.level))
            })
            .collect();
        let mut land = Self {
            lattice,
            first,
            columns,
            passing: vec![1.0; columns * rows],
            reefs: Vec::new(),
        };
        let blocks = (land.lattice.cell_m[0] / LAND_BLOCK_M).max(1.0) as f32;
        for cell in (1..rows - 1).flat_map(|row| row * columns + 1..(row + 1) * columns - 1) {
            let Some(outline) = &outlines[cell] else {
                land.passing[cell] = 0.0;
                continue;
            };
            let height = |cell: usize| {
                outlines[cell]
                    .as_ref()
                    .map_or(outline.height, |it| it.height)
            };
            let rise = [
                0.5 * (height(cell + 1) - height(cell - 1)),
                0.5 * (height(cell + columns) - height(cell - columns)),
            ];
            // How far the coast lies from the cell's middle along the slope
            // there tells how much of the cell is land.
            let fall = rise[0].abs() + rise[1].abs() + outline.left_out;
            let water = (0.5 - outline.height / fall.max(1.0e-3)).clamp(0.0, 1.0);
            land.passing[cell] = libm::powf(water, blocks);
            let [lowest_m, highest_m] = REEF_LANDFORM_M;
            // Even heights √12 spreads wide have the same spread.
            let heights = rise[0].abs() + rise[1].abs() + 3.46 * outline.left_out;
            let [elevation_m, heights_m] = [outline.height, heights].map(|it| it * outline.scale);
            let reef_heights_m = (elevation_m + 0.5 * heights_m).min(highest_m)
                - (elevation_m - 0.5 * heights_m).max(lowest_m);
            if reef_heights_m > 0.0 {
                let growth = coral_growth_at(world_geometry, match_seed, middle_m(cell)) as f32;
                if growth > 0.0 {
                    // On shoals too small for the cell, waves cross as many reefs,
                    // here and there, as the ground climbs through their heights.
                    let climbed_m =
                        outline.left_out_slope * outline.scale * land.lattice.cell_m[0] as f32;
                    let reefs = climbed_m * reef_heights_m / heights_m / (highest_m - lowest_m);
                    land.passing[cell] *=
                        libm::expf(-reefs * (1.0 - libm::powf(REEF_TRANSMISSION, growth)));
                    land.reefs.push(ReefCell {
                        cell,
                        elevation_m,
                        rise_m: rise.map(|rise| rise * outline.scale),
                        growth,
                    });
                }
            }
        }
        land
    }
}

fn work_out(nodes: &Lattice, match_seed: u64, tile: [i64; 2]) -> Tile {
    let first = tile.map(|tile| tile * TILE_NODES);
    let places_m: [[f64; 2]; (TILE_NODES * TILE_NODES) as usize] = std::array::from_fn(|node| {
        let node = node as i64;
        nodes.middle_m([first[0] + node % TILE_NODES, first[1] + node / TILE_NODES])
    });
    let corners_m = [places_m[0], places_m[places_m.len() - 1]];
    let scales_m = [WIND_SEA_DISTANCE_SCALE_M, SWELL_RECOVERY_M];
    // From half a cell away on, as the node's own ground stops nothing: waves
    // reach a windward shore whole.
    let mut out_m = 0.5 * nodes.cell_m[0];
    let left = scales_m.map(|scale_m| libm::exp(-out_m / scale_m) as f32);
    // By heading and node: the shares grown so far, looking upwind, and what
    // passes from there on to the node.
    let mut grown = vec![[(left.map(|left| 1.0 - left), left); HEADINGS]; places_m.len()];
    for level in nodes.level..LAND_LEVELS.max(nodes.level + 1) {
        let steps = if level == nodes.level {
            CELLS_OUT
        } else {
            CELLS_OUT / 2
        };
        let lattice = Lattice::new(nodes.world_geometry, level);
        let step_m = lattice.cell_m[0];
        let farthest_m = out_m + steps as f64 * step_m;
        let land = Land::new(lattice, match_seed, corners_m, farthest_m);
        let half_step = scales_m.map(|scale_m| libm::exp(-0.5 * step_m / scale_m) as f32);
        for heading in 0..HEADINGS {
            // Each sector's two headings lie either side of its direction.
            let headings_per_turn = HEADINGS as f64;
            let heading_rad = (heading as f64 - 0.5) / headings_per_turn * std::f64::consts::TAU;
            let (north, east) = libm::sincos(heading_rad);
            let step = [
                east * step_m / land.lattice.cell_m[0],
                north * step_m / land.lattice.cell_m[1],
            ];
            let mut passing = land.passing.clone();
            for reef in &land.reefs {
                passing[reef.cell] *= reef.passing_share(step.map(|step| step as f32));
            }
            for (place_m, grown) in places_m.iter().zip(&mut grown) {
                let place = land.lattice.cell_at(*place_m);
                let from = [0, 1].map(|axis| place[axis] - land.first[axis] as f64);
                let (share, left) = &mut grown[heading];
                for index in 0..steps {
                    let steps_away = out_m / step_m + 0.5 + index as f64;
                    let [x, y] = [0, 1].map(|axis| from[axis] - steps_away * step[axis]);
                    let cell = y as usize * land.columns + x as usize;
                    let [x, y] = [x, y].map(|along| (along - f64::floor(along)) as f32);
                    let between = |cell: usize| passing[cell] * (1.0 - x) + passing[cell + 1] * x;
                    let passing = between(cell) * (1.0 - y) + between(cell + land.columns) * y;
                    for kind in 0..2 {
                        // They grow before the land in the cell's middle and after it.
                        share[kind] += left[kind] * (1.0 - half_step[kind]);
                        left[kind] *= half_step[kind] * passing;
                        share[kind] += left[kind] * (1.0 - half_step[kind]);
                        left[kind] *= half_step[kind];
                    }
                }
            }
        }
        out_m = farthest_m;
    }
    std::array::from_fn(|node| {
        let along: [[f32; 2]; OPEN_WATER_SECTORS] = std::array::from_fn(|sector| {
            [0, 1].map(|kind| {
                let headings = &grown[node][HEADINGS_PER_SECTOR * sector..][..HEADINGS_PER_SECTOR];
                let sum: f32 = headings
                    .iter()
                    .map(|(share, left)| share[kind] + left[kind] * SHARES_FROM_AFAR[kind])
                    .sum();
                sum / HEADINGS_PER_SECTOR as f32
            })
        });
        std::array::from_fn(|sector| {
            let wind_sea: f32 = COS_SQUARED_WEIGHTS
                .iter()
                .enumerate()
                .map(|(offset, weight)| {
                    weight
                        * along[(sector + OPEN_WATER_SECTORS - 3 + offset) % OPEN_WATER_SECTORS][0]
                })
                .sum();
            [wind_sea, along[sector][1]].map(|share| (share * f32::from(u16::MAX) + 0.5) as u16)
        })
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Among reefs, also those of shoals too small for a coarse cell, a stretch
    /// of sea lets as many waves through in cells of any size.
    #[test]
    fn coarse_cells_let_as_many_waves_through_reefs_as_fine_ones() {
        const STRETCH_M: f64 = 8_192.0;
        let world = WorldGeometry::default();
        let mean_passing = |level: u32| {
            let lattice = Lattice::new(world, level);
            let steps = (STRETCH_M / lattice.cell_m[0]) as usize;
            let (mut passing_sum, mut stretches) = (0.0, 0);
            for seed in 0..12 {
                let corners_m = [[0.0, 0.0], [STRETCH_M; 2]];
                let land = Land::new(lattice, seed, corners_m, 0.0);
                let mut passing = land.passing.clone();
                for reef in &land.reefs {
                    passing[reef.cell] *= reef.passing_share([1.0, 0.0]);
                }
                for row in 1..=steps {
                    let cells = &passing[row * land.columns + 1..][..steps];
                    passing_sum += f64::from(cells.iter().product::<f32>());
                    stretches += 1;
                }
            }
            passing_sum / f64::from(stretches)
        };
        let fine = mean_passing(0);
        for level in 1..=3 {
            let coarse = mean_passing(level);
            assert!(
                (coarse / fine - 1.0).abs() < 0.08,
                "{coarse} at level {level}, {fine} at level 0"
            );
        }
    }
}
