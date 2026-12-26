//! What a player sees of their own boat over an uneven connection: the real
//! match and the real client, joined by a simulated link and frame clock.

use browser::MultiplayerClient;
use protocol::{ClientMessage, ServerMessage};
use simulation::TICKS_PER_SECOND;

use super::*;

const TICK_SECONDS: f64 = 1.0 / TICKS_PER_SECOND as f64;

/// Uniform between 0 and 1, the same in every run.
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (mixed ^ (mixed >> 31)) as f64 / u64::MAX as f64
    }
}

/// One direction of a connection.
#[derive(Clone, Copy)]
struct Line {
    delay_s: f64,
    /// Each packet takes up to this much longer or shorter.
    jitter_s: f64,
    loss: f64,
    /// Every so often nothing arrives for a while, then all of it at once.
    stalls_per_s: f64,
    stall_s: f64,
}

struct Link<T> {
    line: Line,
    chance: Chance,
    stalled_until_s: f64,
    last_arrival_s: f64,
    under_way: Vec<(f64, T)>,
}

impl<T> Link<T> {
    fn new(line: Line, seed: u64) -> Self {
        Self {
            line,
            chance: Chance(seed),
            stalled_until_s: 0.0,
            last_arrival_s: 0.0,
            under_way: Vec::new(),
        }
    }

    fn send(&mut self, now_s: f64, packet: T) {
        let Line {
            delay_s,
            jitter_s,
            loss,
            ..
        } = self.line;
        let own_s = now_s + delay_s + jitter_s * (2.0 * self.chance.next() - 1.0);
        if self.chance.next() < loss {
            return;
        }
        // Packets queue behind each other, but one in a hundred takes another way.
        let arrival_s = if self.chance.next() < 0.01 {
            own_s
        } else {
            self.last_arrival_s = own_s.max(self.stalled_until_s).max(self.last_arrival_s);
            self.last_arrival_s
        };
        self.under_way.push((arrival_s, packet));
    }

    fn pass(&mut self, now_s: f64) {
        if now_s > self.stalled_until_s
            && self.chance.next() < self.line.stalls_per_s * TICK_SECONDS
        {
            self.stalled_until_s = now_s + self.line.stall_s * (0.5 + self.chance.next());
        }
    }

    fn arrived(&mut self, now_s: f64) -> Vec<T> {
        let mut arrived: Vec<_> = self
            .under_way
            .extract_if(.., |(arrival_s, _)| *arrival_s <= now_s)
            .collect();
        arrived.sort_by(|first, second| first.0.total_cmp(&second.0));
        arrived.into_iter().map(|(_, packet)| packet).collect()
    }
}

#[derive(Debug, Default)]
struct Seen {
    /// How far a picture showed the boat off its speed times the frame's time.
    worst_step_m: f64,
    /// The same for the clock that waves, clouds and light are drawn at.
    worst_clock_step_s: f64,
    /// From a new order until the player sees the rudder move.
    slowest_rudder_frames: u32,
    /// From a new order until the match follows it.
    slowest_order_s: f64,
}

/// Open sea with a fresh wind at the start of match 42.
const WINDY_M: Vector = Vector::new(10_000.0, -3_500.0);

/// Sails for 40 s, turning now and then, on a 60 Hz display whose pictures last
/// as many refreshes as `refreshes` says in turn, and one in twenty longer.
fn sail(line: Line, refreshes: &[u32]) -> Seen {
    const SETTLED_S: f64 = 5.0;

    let mut game_match = GameMatch::new(42);
    let mut session = SessionState {
        key: None,
        outbound: watch::channel(None).0,
        boat_id: None,
        flight_end_tick: 0,
        flight_radius_m: 0.0,
        last_viewport: None,
        spectator_target: None,
    };
    let spawn = Spawn {
        position_m: WINDY_M,
        start_m: WINDY_M,
    };
    session.board(&mut game_match, "Sailor".into(), 1, &mut 1, spawn);
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".into(),
        match_seed: game_match.match_seed,
        world_geometry: game_match.world_geometry,
    });
    let mut commands = Link::new(line, 1);
    let mut snapshots = Link::new(line, 2);
    let mut chance = Chance(3);
    let mut seen = Seen::default();
    let mut newest: Option<(u64, ServerMessage)> = None;
    let (mut pictures, mut next_picture, mut picture_s) = (0, 0, 0.0);
    let mut previous: Option<(Vector, f64)> = None;
    let mut order = 0.0;
    let mut ordered_s = None;
    let mut rudder_before = None;
    let mut frames_since_order = 0;
    for tick in 0..40 * TICKS_PER_SECOND as u32 {
        let now_s = f64::from(tick) * TICK_SECONDS;
        snapshots.pass(now_s);
        commands.pass(now_s);
        for (snapshot_tick, snapshot) in snapshots.arrived(now_s) {
            if newest
                .as_ref()
                .is_none_or(|(tick, _)| snapshot_tick > *tick)
            {
                newest = Some((snapshot_tick, snapshot));
            }
        }
        if tick >= next_picture {
            next_picture = tick + refreshes[pictures % refreshes.len()];
            pictures += 1;
            if chance.next() < 0.05 {
                next_picture += 1 + (3.0 * chance.next()) as u32;
            }
            let elapsed_s = now_s - picture_s;
            picture_s = now_s;
            let wanted = [0.0, 0.7, 0.0, -0.7][(now_s / 2.0) as usize % 4];
            if wanted != order {
                order = wanted;
                ordered_s = Some(now_s);
                rudder_before = client.rudder_angle_rad();
                frames_since_order = 0;
            }
            // As the page's frame does it.
            client.set_player_input(1.0, order, 0.0, 0.0);
            for input in client.take_inputs(elapsed_s) {
                commands.send(now_s, input);
            }
            if let Some((_, snapshot)) = newest.take() {
                client.accept(snapshot);
            }
            if let (Some(before), Some(now)) = (rudder_before, client.rudder_angle_rad()) {
                frames_since_order += 1;
                if (now - before).abs() > 0.003 {
                    seen.slowest_rudder_frames = seen.slowest_rudder_frames.max(frames_since_order);
                    rudder_before = None;
                }
            }
            if let (Some(camera_m), Some((clock_tick, fraction))) =
                (client.camera_m(), client.render_clock())
            {
                let camera_m = camera_m.as_dvec2();
                let clock_s = (clock_tick as f64 + f64::from(fraction)) * TICK_SECONDS;
                if let Some((previous_m, previous_s)) = previous
                    && now_s > SETTLED_S
                {
                    let velocity_m_s = game_match.simulation.motion(0).velocity_m_s;
                    let step_m = (camera_m - previous_m).dot(velocity_m_s.normalize());
                    seen.worst_step_m = seen
                        .worst_step_m
                        .max((step_m - velocity_m_s.length() * elapsed_s).abs());
                    seen.worst_clock_step_s = seen
                        .worst_clock_step_s
                        .max((clock_s - previous_s - elapsed_s).abs());
                }
                previous = Some((camera_m, clock_s));
            }
        }
        for input in commands.arrived(now_s) {
            if let ClientMessage::Input {
                sequence,
                forward,
                turn,
            } = input
            {
                let intent = MotionIntent {
                    forward: forward.into(),
                    turn: turn.into(),
                };
                game_match.set_input("player-1", sequence, intent);
            }
        }
        game_match.advance();
        if let Some(since_s) = ordered_s
            && (game_match.players[0].intent.turn - f64::from(order)).abs() < 0.01
        {
            seen.slowest_order_s = seen.slowest_order_s.max(now_s - since_s);
            ordered_s = None;
        }
        snapshots.send(now_s, (game_match.tick, session.snapshot(&game_match)));
    }
    seen
}

#[test]
fn an_uneven_connection_and_uneven_pictures_leave_the_view_steady() {
    let short = Line {
        delay_s: 0.01,
        jitter_s: 0.002,
        loss: 0.0,
        stalls_per_s: 0.0,
        stall_s: 0.0,
    };
    let mobile = Line {
        delay_s: 0.06,
        jitter_s: 0.03,
        loss: 0.01,
        stalls_per_s: 0.3,
        stall_s: 0.15,
    };
    let far = Line {
        delay_s: 0.15,
        ..mobile
    };
    for (name, line, refreshes) in [
        ("short", short, &[1][..]),
        ("mobile", mobile, &[2, 3]),
        ("far", far, &[2]),
    ] {
        let seen = sail(line, refreshes);

        // At over 3 m/s a picture moves the boat by 5 cm or more, and one tick by as much.
        assert!(seen.worst_step_m < 0.05, "{name}: {seen:?}");
        assert!(
            seen.worst_clock_step_s < 1.5 * TICK_SECONDS,
            "{name}: {seen:?}"
        );
        assert_eq!(seen.slowest_rudder_frames, 1, "{name}: {seen:?}");
        assert!(
            seen.slowest_order_s < line.delay_s + 0.2,
            "{name}: {seen:?}"
        );
    }
}
