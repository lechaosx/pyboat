//! Finds where and when the match's world meets a list of conditions, for the
//! playground and the capture tool.

use std::{cell::OnceCell, collections::HashSet, ops::RangeInclusive, str::FromStr};

use game::{
    CelestialLighting, FULL_MOON_SUNLIGHT_RATIO, WorldEnvironment, celestial_lighting,
    fog::{FogPattern, fog_layer},
    procedural_coastal_sediment_amount, procedural_terrain_elevation_m,
    procedural_world_environment, rain_rate_mm_h, world_celestial_conditions,
};
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

/// A 16:9 view of the default world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceView {
    pub center_m: Vector,
    pub height_m: f32,
    pub world_time_seconds: f64,
}

/// What a condition can ask for, each with its name and meaning.
pub struct PlaceQuantity {
    pub name: &'static str,
    pub meaning: &'static str,
    measure: fn(&Spot) -> f32,
}

const fn quantity(
    name: &'static str,
    meaning: &'static str,
    measure: fn(&Spot) -> f32,
) -> PlaceQuantity {
    PlaceQuantity {
        name,
        meaning,
        measure,
    }
}

/// The quantities before this one stay the same at all times.
const FIRST_CHANGING_QUANTITY: usize = 4;

/// In the order of their cost, which is the order a search checks them in.
pub const PLACE_QUANTITIES: [PlaceQuantity; 19] = [
    quantity(
        "depth",
        "metres of water at mean tide, negative on land",
        |spot| -spot.elevation_m(Vector::ZERO),
    ),
    quantity(
        "shores",
        "shorelines that the view's middle row crosses, many where reefs and rocks break the coast",
        Spot::shores,
    ),
    quantity("land", "share of the view that is land", |spot| {
        spot.view_share(|spot| f32::from(spot.elevation_m(Vector::ZERO) >= 0.0))
    }),
    quantity(
        "sand",
        "share of the view that is beach above mean tide",
        |spot| spot.view_share(|spot| f32::from(spot.is_beach())),
    ),
    quantity("hour", "local solar time, 12 at noon", |spot| {
        24.0 * world_celestial_conditions(
            WorldGeometry::default(),
            spot.view.world_time_seconds,
            spot.view.center_m,
        )
        .day_phase
    }),
    quantity("sun", "the Sun's height in degrees", |spot| {
        spot.sky().sun_direction[2].asin().to_degrees()
    }),
    quantity("moon", "the Moon's height in degrees", |spot| {
        spot.sky().moon_direction[2].asin().to_degrees()
    }),
    quantity("moonlight", "share of a full Moon's light", |spot| {
        spot.sky().moon_intensity / FULL_MOON_SUNLIGHT_RATIO
    }),
    quantity("eclipse", "share of the Sun that the Moon hides", |spot| {
        spot.sky().solar_eclipse_fraction
    }),
    quantity("wind", "m/s on open water, with gusts", |spot| {
        spot.open_wind_m_s()
    }),
    quantity("rain", "mm/h", |spot| {
        rain_rate_mm_h(spot.environment().weather.rain_intensity)
    }),
    quantity(
        "upper-cloud",
        "share of the sky under the cloud deck",
        |spot| spot.environment().weather.upper_cloudiness,
    ),
    quantity(
        "low-cloud",
        "share of the deck's gaps that rising air fills with low cloud, as cumulus",
        |spot| {
            let weather = spot.environment().weather;
            let gaps = 1.0 - weather.upper_cloudiness;
            ((weather.cloudiness - weather.upper_cloudiness) / gaps.max(f32::MIN_POSITIVE)).max(0.0)
        },
    ),
    quantity("air", "surface air temperature in °C", |spot| {
        spot.environment().weather.surface_air_temperature_c
    }),
    quantity(
        "fog",
        "optical depth of the fog, between its denser and thinner patches",
        |spot| {
            fog_layer(&spot.environment().weather)
                .fog(FogPattern::default())
                .optical_depth
        },
    ),
    quantity("rain-area", "share of the view in rain", |spot| {
        spot.view_share(|spot| f32::from(spot.environment().weather.rain_intensity > 0.0))
    }),
    quantity(
        "upper-cloud-area",
        "share of the view under a deck that hides most of the sky",
        |spot| spot.view_share(|spot| f32::from(spot.environment().weather.upper_cloudiness > 0.5)),
    ),
    quantity(
        "low-cloud-area",
        "share of the view where rising air adds low cloud to the deck",
        |spot| {
            spot.view_share(|spot| {
                let weather = spot.environment().weather;
                f32::from(weather.cloudiness > weather.upper_cloudiness + 0.02)
            })
        },
    ),
    quantity("ice-area", "share of the view under sea ice", |spot| {
        spot.view_share(|spot| {
            f32::from(spot.environment().surface_climate.polar_ice_closure > 0.5)
        })
    }),
];

/// A view at one moment, computing the sky and the weather once at most.
struct Spot {
    seed: u64,
    view: PlaceView,
    sky: OnceCell<CelestialLighting>,
    environment: OnceCell<WorldEnvironment>,
}

impl Spot {
    fn new(seed: u64, view: PlaceView) -> Self {
        Self {
            seed,
            view,
            sky: OnceCell::new(),
            environment: OnceCell::new(),
        }
    }

    fn elevation_m(&self, offset_m: Vector) -> f32 {
        procedural_terrain_elevation_m(
            WorldGeometry::default(),
            self.seed,
            self.view.center_m + offset_m,
        )
    }

    /// Whether the shaders' ground there is sand alone: their
    /// `terrain_surface` lets rock and grass in above this height and below
    /// this sediment.
    fn is_beach(&self) -> bool {
        (0.0..=1.2).contains(&self.elevation_m(Vector::ZERO))
            && procedural_coastal_sediment_amount(
                WorldGeometry::default(),
                self.seed,
                self.view.center_m,
            ) >= 0.42
    }

    fn sky(&self) -> &CelestialLighting {
        self.sky.get_or_init(|| {
            celestial_lighting(world_celestial_conditions(
                WorldGeometry::default(),
                self.view.world_time_seconds,
                self.view.center_m,
            ))
        })
    }

    fn environment(&self) -> &WorldEnvironment {
        self.environment.get_or_init(|| {
            procedural_world_environment(
                WorldGeometry::default(),
                self.seed,
                (self.view.world_time_seconds * TICKS_PER_SECOND as f64) as u64,
                self.view.center_m,
            )
        })
    }

    fn open_wind_m_s(&self) -> f32 {
        self.environment().weather.wind_velocity_m_s.length()
    }

    /// The mean of `share` over a grid of points across the view.
    fn view_share(&self, share: fn(&Spot) -> f32) -> f32 {
        const COLUMNS: u16 = 16;
        const ROWS: u16 = 9;
        let spacing_m = self.view.height_m / f32::from(ROWS);
        let sum: f32 = (0..COLUMNS * ROWS)
            .map(|index| {
                let offset = Vector::new(
                    f32::from(index % COLUMNS) - 0.5 * f32::from(COLUMNS - 1),
                    f32::from(index / COLUMNS) - 0.5 * f32::from(ROWS - 1),
                );
                share(&Spot::new(
                    self.seed,
                    PlaceView {
                        center_m: self.view.center_m + spacing_m * offset,
                        ..self.view
                    },
                ))
            })
            .sum();
        sum / f32::from(COLUMNS * ROWS)
    }

    fn shores(&self) -> f32 {
        let width_m = self.view.height_m * 16.0 / 9.0;
        let crossings = |steps: u16| {
            let is_land: Vec<_> = (0..=steps)
                .map(|step| {
                    let x_m = width_m * (f32::from(step) / f32::from(steps) - 0.5);
                    self.elevation_m(Vector::new(x_m, 0.0)) >= 0.0
                })
                .collect();
            is_land.windows(2).filter(|pair| pair[0] != pair[1]).count()
        };
        // Few places have a coast, which a coarse row finds at little cost.
        if crossings(12) == 0 {
            0.0
        } else {
            crossings(216) as f32
        }
    }
}

/// Conditions that the owner and testers ask for by name.
pub const NAMED_PLACES: [(&str, &str); 6] = [
    (
        "beach",
        "depth=-1..3 land=0.1..0.8 sand=0.1.. sun=35.. rain=0 upper-cloud=..0.4",
    ),
    ("storm", "depth=20.. sun=30.. rain=10.. wind=14.."),
    ("gale", "depth=20.. sun=30.. rain=0 wind=17.2..24.4"),
    ("calm", "depth=20.. sun=30.. rain=0 wind=..1.5"),
    (
        "sunset",
        "depth=0.. shores=1.. land=0.1..0.6 hour=12..24 sun=1..6 rain=0 upper-cloud=..0.2",
    ),
    (
        "moonlight",
        "depth=0.. shores=1.. land=0.1..0.6 sun=..-15 moon=45.. moonlight=0.3.. upper-cloud=..0.1 low-cloud=..0.3",
    ),
];

/// Ranges that quantities have to lie in, written as `wind=8..12 sun=30..`, or
/// one of `NAMED_PLACES`. A range is open where it lacks a bound, and a single
/// value stands for itself.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceConditions(Vec<(usize, RangeInclusive<f32>)>);

impl FromStr for PlaceConditions {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = NAMED_PLACES
            .iter()
            .find(|(name, _)| *name == text)
            .map_or(text, |(_, conditions)| conditions);
        let mut conditions = text
            .split_whitespace()
            .map(|condition| {
                let (name, range) = condition
                    .split_once('=')
                    .ok_or_else(|| format!("{condition} is neither a named place nor a range"))?;
                let index = PLACE_QUANTITIES
                    .iter()
                    .position(|quantity| quantity.name == name)
                    .ok_or_else(|| format!("unknown quantity {name}"))?;
                let bound = |text: &str, open: f32| {
                    if text.is_empty() {
                        Ok(open)
                    } else {
                        text.parse()
                            .map_err(|_| format!("invalid range in {condition}"))
                    }
                };
                let (low, high) = range.split_once("..").unwrap_or((range, range));
                Ok((
                    index,
                    bound(low, f32::NEG_INFINITY)?..=bound(high, f32::INFINITY)?,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        if conditions.is_empty() {
            return Err("a place needs at least one condition".to_owned());
        }
        conditions.sort_by_key(|(index, _)| *index);
        Ok(Self(conditions))
    }
}

/// What every quantity measures at `view`, written as conditions are.
pub fn describe_place(seed: u64, view: PlaceView) -> String {
    let spot = Spot::new(seed, view);
    PLACE_QUANTITIES
        .each_ref()
        .map(|quantity| format!("{}={:.2}", quantity.name, (quantity.measure)(&spot)))
        .join(" ")
}

/// Metres apart that a search samples the ground.
const PLACE_SPACING_M: i32 = 500;
/// A search takes only the nearest suitable ground in each square of this many
/// samples, to save time; it can miss weather smaller than that.
const PLACES_PER_SQUARE: i32 = 4;
const TIME_STEP_SECONDS: f64 = 3600.0;
/// The Sun crosses the equator's 64 km in a day, so it moves this far in a
/// time step. A search takes waiting a step for as near as sailing this far.
const TIME_STEP_M: f32 = 64_000.0 / 24.0;
const SEARCHED_TIME_STEPS: usize = 30 * 24;

/// The nearest view to `start` in place and later time that meets
/// `conditions`, which is `start` itself if it does. The search samples the
/// whole world and a month, so it can miss places smaller or shorter than its
/// steps. Weather holds at the found moment and can pass within a minute.
///
/// A named place takes under a second for views up to about 1 km high.
/// Conditions at the view's centre that hold nowhere take up to half a minute to
/// rule out. Those on an area cost over a hundred times as much each, so give
/// them others beside them that rule out most places.
pub fn find_place(seed: u64, start: PlaceView, conditions: &PlaceConditions) -> Option<PlaceView> {
    let changing = conditions
        .0
        .partition_point(|(index, _)| *index < FIRST_CHANGING_QUANTITY);
    let (lasting, changing) = conditions.0.split_at(changing);
    let holds = |view: PlaceView, conditions: &[(usize, RangeInclusive<f32>)]| {
        let spot = Spot::new(seed, view);
        conditions
            .iter()
            .all(|(index, range)| range.contains(&(PLACE_QUANTITIES[*index].measure)(&spot)))
    };
    if holds(start, &conditions.0) {
        return Some(start);
    }
    let half_world = WorldGeometry::default().width_m() as i32 / (2 * PLACE_SPACING_M);
    let mut offsets: Vec<[i32; 2]> = (-half_world..half_world)
        .flat_map(|x| (-2 * half_world..=2 * half_world).map(move |y| [x, y]))
        .collect();
    offsets.sort_by_key(|[x, y]| x * x + y * y);
    let mut taken_squares = HashSet::new();
    let mut grounds = offsets
        .into_iter()
        .filter_map(|offset| {
            let offset_m = PLACE_SPACING_M as f32 * Vector::new(offset[0] as f32, offset[1] as f32);
            let center_m = start.center_m + offset_m;
            let square = offset.map(|index| index.div_euclid(PLACES_PER_SQUARE));
            let view = PlaceView { center_m, ..start };
            let suits = center_m.y.abs() <= 0.5 * WorldGeometry::default().height_m() as f32
                && !taken_squares.contains(&square)
                && holds(view, lasting);
            suits.then(|| {
                taken_squares.insert(square);
                (view, (offset_m.length() / TIME_STEP_M) as usize)
            })
        })
        .peekable();
    let mut reached = Vec::new();
    (0..SEARCHED_TIME_STEPS).find_map(|step| {
        while let Some(ground) = grounds.next_if(|(_, delay)| *delay <= step) {
            reached.push(ground);
        }
        reached
            .iter()
            .map(|(view, delay)| PlaceView {
                world_time_seconds: view.world_time_seconds
                    + (step - delay) as f64 * TIME_STEP_SECONDS,
                ..*view
            })
            .find(|&view| holds(view, changing))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: u64 = 0x5eed;

    fn start() -> PlaceView {
        PlaceView {
            center_m: Vector::ZERO,
            height_m: 240.0,
            world_time_seconds: 37.0,
        }
    }

    #[test]
    fn a_found_view_is_what_the_game_makes_there() {
        let world = WorldGeometry::default();
        let conditions = "depth=20.. sun=30.. wind=14.. rain=10..".parse().unwrap();
        let view = find_place(SEED, start(), &conditions).unwrap();
        assert!(view.world_time_seconds >= start().world_time_seconds);
        let tick = (view.world_time_seconds * TICKS_PER_SECOND as f64) as u64;
        let sample = procedural_world_environment(world, SEED, tick, view.center_m);
        assert!(sample.environment.water_depth_m > 15.0);
        assert!(celestial_lighting(sample.celestial).sun_direction[2] >= 0.499);
        assert!(sample.weather.wind_velocity_m_s.length() >= 14.0);
        assert!(rain_rate_mm_h(sample.weather.rain_intensity) >= 10.0);
    }

    #[test]
    fn a_view_that_meets_the_conditions_stays() {
        let conditions = "sun=30..".parse().unwrap();
        let day = find_place(SEED, start(), &conditions).unwrap();
        assert_eq!(find_place(SEED, day, &conditions), Some(day));
    }

    #[test]
    fn conditions_no_place_meets_find_nothing() {
        let conditions = "depth=100000..".parse().unwrap();
        assert_eq!(find_place(SEED, start(), &conditions), None);
    }

    #[test]
    fn every_named_place_exists() {
        for (name, _) in NAMED_PLACES {
            let conditions = name.parse().unwrap();
            assert!(find_place(SEED, start(), &conditions).is_some(), "{name}");
        }
    }

    #[test]
    fn malformed_conditions_are_rejected() {
        for text in ["", "storms", "wind", "breeze=3..", "wind=strong"] {
            assert!(text.parse::<PlaceConditions>().is_err(), "{text:?}");
        }
    }
}
