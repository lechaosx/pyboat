/// Memory for the baked surface's textures by device class; above it the bake
/// coarsens. 256 MiB holds a 1080p scene at one texel per pixel and 512 MiB a
/// 1440p one. The raised cap needs `navigator.deviceMemory`'s largest report,
/// 8 GB; browsers without it keep 256 MiB. On an integrated Radeon 780M, whose
/// textures sit in system memory, halving the bake left frame times within the
/// spread between runs.
pub fn baked_surface_memory_bytes(touch_screen: bool, device_memory_gb: Option<f64>) -> u64 {
    if touch_screen {
        64 << 20
    } else if device_memory_gb.is_some_and(|memory| memory >= 8.0) {
        512 << 20
    } else {
        256 << 20
    }
}

/// Lowest scene scale. Only `GraphicsQuality::Low` goes below 0.5, where a
/// phone can't keep its frame rate otherwise.
pub const MINIMUM_RENDER_SCALE: f32 = 0.4;

pub fn scene_render_size(output_width: u32, output_height: u32, render_scale: f32) -> (u32, u32) {
    let scale = render_scale.clamp(MINIMUM_RENDER_SCALE, 1.0);
    let scaled = |dimension: u32| ((dimension as f32 * scale).round() as u32).clamp(1, dimension);
    (scaled(output_width), scaled(output_height))
}

/// Paces rendering below the display refresh rate while callers keep advancing
/// input and simulation on every display frame. A due frame stays due until
/// `frame_rendered` reports that one was submitted.
#[derive(Default)]
pub struct FramePacer {
    budget_seconds: f64,
}

impl FramePacer {
    pub fn frame_due(&mut self, elapsed_seconds: f64, frame_rate_cap: Option<f64>) -> bool {
        let Some(frame_rate_cap) = frame_rate_cap else {
            self.budget_seconds = 0.0;
            return true;
        };
        let interval_seconds = frame_rate_cap.recip();
        let elapsed_seconds = elapsed_seconds.max(0.0);
        self.budget_seconds += elapsed_seconds;
        // Render on the display frame nearest each due time, so timestamp
        // jitter cannot push a frame a whole refresh late.
        self.budget_seconds + 0.5 * elapsed_seconds >= interval_seconds
    }

    pub fn frame_rendered(&mut self, frame_rate_cap: Option<f64>) {
        if let Some(frame_rate_cap) = frame_rate_cap {
            let interval_seconds = frame_rate_cap.recip();
            // Steady pacing carries less than half a refresh; the bound stops a
            // pause from becoming a burst of catch-up frames.
            self.budget_seconds =
                (self.budget_seconds - interval_seconds).min(0.5 * interval_seconds);
        }
    }
}

const RESOLUTION_WINDOW_FRAMES: u32 = 60;
const RESOLUTION_STEP: f32 = 0.05;
/// Share of the interval above which a window's mean frame is late: 57 frames a
/// second where 60 are chosen. Frames that keep up average the interval when the
/// browser reports them late, give or take the reports' jitter.
const LATE_SHARE: f64 = 1.05;
/// Share of the interval that a frame should take after a fall.
const RESOLUTION_HEADROOM: f64 = 0.85;
/// The most windows between two tries of a finer scale, about a minute and a half
/// at 60 frames a second and three at 30.
const LONGEST_WAIT_WINDOWS: u32 = 96;
/// Windows in a row that must leave `QUALITY_HEADROOM` before the best preset
/// counts as fitting, past the frames that fill the kept surface.
const SETTLED_WINDOWS: u32 = 4;
/// Share of the interval the middle preset may use for the best one to fit.
const QUALITY_HEADROOM: f64 = 0.45;
/// The mean time of a frame above which a phone is too slow for the realistic
/// picture: fewer than 28.6 frames a second where it should hold 30.
const TOO_SLOW_FRAME_MS: f64 = LATE_SHARE * 1000.0 / 30.0;

/// Turns when frames were submitted and reported complete into each one's time.
#[derive(Default)]
pub struct FrameClock {
    last_completion_ms: f64,
}

impl FrameClock {
    /// The time since the submission, or since the previous frame completed if
    /// this one was queued behind it. Zero if both were reported at once.
    pub fn frame_ms(&mut self, submitted_ms: f64, completed_ms: f64) -> f64 {
        let started_ms = submitted_ms.max(self.last_completion_ms);
        self.last_completion_ms = completed_ms;
        completed_ms - started_ms
    }
}

/// Chooses a scene scale from the times of a `FrameClock`: falls when a window's
/// frames are late on average, and otherwise tries one step finer now and then.
/// Each fall makes the wait before the next try four times as long, and a finer
/// scale that lasts shortens it again.
///
/// Only lateness counts. A chip with little to do slows its clock until frames
/// take most of the interval, so how long they take tells nothing about the room
/// left. Browsers report single frames up to a few refreshes late or several at
/// once, which only the mean evens out. Observed frame intervals don't count,
/// because browsers slow animation callbacks to match an overloaded GPU.
///
/// Compromise: once the chip's time and the browser's delay together pass about
/// three intervals, the `FrameQueue` is full and holds the page back, which looks
/// like a slow chip and lowers the scale. So does a screen slower than the chosen
/// rate, such as 50 Hz, when reports overlap.
pub struct ResolutionController {
    scale: f32,
    window_ms: f64,
    longest_ms: f64,
    window_frames: u32,
    /// Whether the last change was a rise.
    rose: bool,
    windows_since_change: u32,
    windows_since_fall: u32,
    wait_windows: u32,
    roomy_windows: u32,
    slow_windows: u32,
}

impl ResolutionController {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            window_ms: 0.0,
            longest_ms: 0.0,
            window_frames: 0,
            rose: false,
            windows_since_change: 0,
            windows_since_fall: 0,
            wait_windows: 1,
            roomy_windows: 0,
            slow_windows: 0,
        }
    }

    /// Whether the last seconds left so much room that `GraphicsQuality::High`
    /// would fit too, even if all of a frame's cost grew with its pixels. A chip
    /// that slows its clock hides its room, so this errs towards no.
    pub fn best_quality_fits(&self) -> bool {
        self.roomy_windows >= SETTLED_WINDOWS
    }

    /// Whether the last seconds stayed above `TOO_SLOW_FRAME_MS` even at the
    /// coarsest scale.
    pub fn is_too_slow(&self) -> bool {
        self.slow_windows >= SETTLED_WINDOWS
    }

    /// Takes the time of a frame that should take at most `interval_ms`.
    pub fn record_frame(
        &mut self,
        frame_ms: f64,
        interval_ms: f64,
        [coarsest, finest]: [f32; 2],
    ) -> f32 {
        self.scale = self.scale.clamp(coarsest, finest);
        let frame_ms = frame_ms.min(4.0 * interval_ms);
        self.window_ms += frame_ms;
        self.longest_ms = self.longest_ms.max(frame_ms);
        self.window_frames += 1;
        if self.window_frames < RESOLUTION_WINDOW_FRAMES {
            return self.scale;
        }
        // The longest frame is left out: the page stopping once, as for a hidden
        // tab, is no load.
        let mean_ms = (self.window_ms - self.longest_ms) / f64::from(self.window_frames - 1);
        (self.window_ms, self.longest_ms, self.window_frames) = (0.0, 0.0, 0);
        self.windows_since_change += 1;
        self.windows_since_fall += 1;
        let scale = f64::from(self.scale);
        self.roomy_windows = if mean_ms / scale.powi(2) < QUALITY_HEADROOM * interval_ms {
            self.roomy_windows + 1
        } else {
            0
        };
        self.slow_windows = if mean_ms > TOO_SLOW_FRAME_MS && self.scale <= coarsest {
            self.slow_windows + 1
        } else {
            0
        };
        if mean_ms > LATE_SHARE * interval_ms {
            let mut lowered = self.scale - RESOLUTION_STEP;
            if !self.rose {
                // Scene cost follows pixel count, the square of the scale.
                let fitting = scale * (RESOLUTION_HEADROOM * interval_ms / mean_ms).sqrt();
                lowered = lowered.min(fitting as f32);
            }
            self.scale = lowered.max(coarsest);
            self.wait_windows = (4 * self.wait_windows).min(LONGEST_WAIT_WINDOWS);
            self.rose = false;
            self.windows_since_change = 0;
            self.windows_since_fall = 0;
        } else if self.scale < finest && self.windows_since_change >= self.wait_windows {
            if self.rose && self.windows_since_fall >= LONGEST_WAIT_WINDOWS {
                self.wait_windows = (self.wait_windows / 4).max(1);
            }
            self.scale = (self.scale + RESOLUTION_STEP).min(finest);
            self.rose = true;
            self.windows_since_change = 0;
        }
        self.scale
    }
}

/// A graphics preset, and the level of the wave detail.
/// Graphics detail changes only appearance-only surface detail;
/// `tools/playground-capture/tests/graphics_quality.rs` checks that shorelines,
/// shallow water, the sea-ice edge, and darkening match `High`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsQuality {
    Low,
    Medium,
    High,
}

impl GraphicsQuality {
    const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|quality| quality.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// The most short-wave tile layers a frame transforms and draws; the
    /// unresolved slopes take the rest. Each layer costs its transform every
    /// frame and its texture reads at every water pixel.
    pub fn wave_tile_layers(self) -> usize {
        match self {
            Self::Low | Self::Medium => 3,
            Self::High => usize::MAX,
        }
    }

    /// The resolutions the preset lets the game pick from.
    fn resolution_range(self) -> ResolutionRange {
        match self {
            Self::Low => ResolutionRange {
                pixel_ratio: 1.5,
                // A frame's time can't tell how hard a phone works, so what keeps it
                // cool is one scene pixel per CSS pixel at most.
                render_scales: [MINIMUM_RENDER_SCALE, 0.67],
            },
            Self::Medium => ResolutionRange {
                pixel_ratio: 1.5,
                render_scales: [0.5, 1.0],
            },
            Self::High => ResolutionRange {
                pixel_ratio: 2.0,
                render_scales: [0.67, 1.0],
            },
        }
    }

    /// What this preset draws.
    pub fn detail(self) -> GraphicsDetail {
        GraphicsDetail {
            waves: self,
            caustics: if self == Self::High {
                Caustics::Soft
            } else {
                Caustics::Off
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ResolutionRange {
    /// Output pixels per CSS pixel, as far as the screen has them. Compromise:
    /// a dense screen shows fewer than it has. The boats and the eye's pass draw
    /// every one of them, which would cost a phone more than its scene.
    pixel_ratio: f64,
    /// The coarsest and the finest scene scale: the share of the output's
    /// resolution the scene is drawn at, per axis.
    render_scales: [f32; 2],
}

/// How the Sun's caustics light the bed; without them it takes level water's
/// light. `BedLightMap` sets their cost and detail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Caustics {
    Off,
    Soft,
    Detailed,
}

impl Caustics {
    const ALL: [Self; 3] = [Self::Off, Self::Soft, Self::Detailed];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|caustics| caustics.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Soft => "soft",
            Self::Detailed => "detailed",
        }
    }

    /// Kelp is drawn only with caustics, whose map holds its shadow.
    pub fn draws_kelp(self) -> bool {
        self != Self::Off
    }
}

/// What a preset draws, whatever the resolution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GraphicsDetail {
    /// `GraphicsQuality::wave_tile_layers`.
    pub waves: GraphicsQuality,
    pub caustics: Caustics,
}

impl GraphicsDetail {
    /// The preset that draws this, if any.
    pub fn preset(self) -> Option<GraphicsQuality> {
        GraphicsQuality::ALL
            .into_iter()
            .find(|quality| quality.detail() == self)
    }
}

/// The device a page runs on, as far as browsers tell reliably. Whether a
/// computer is a laptop, or how fast its graphics card is, they don't.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Device {
    /// Its browser has only WebGPU's compatibility mode, which draws nothing but the
    /// simple picture.
    CompatibleOnly,
    /// A touch device that `web/src/graphics-speed.ts` or
    /// `ResolutionController::is_too_slow` found too slow for the realistic
    /// picture.
    SlowTouch,
    Touch,
    Computer,
    /// `ResolutionController::best_quality_fits` this visit.
    FastComputer,
}

/// How many pixels the scene is drawn with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resolution {
    /// What holds the frame rate, within the preset's range.
    Automatic,
    /// Half of the screen's own pixels per axis.
    Half,
    /// One for each CSS pixel, on any screen and at any zoom.
    Window,
    /// All of the screen's own pixels.
    Full,
}

impl Resolution {
    const ALL: [Self; 4] = [Self::Automatic, Self::Half, Self::Window, Self::Full];

    fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|resolution| resolution.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "auto",
            Self::Half => "half",
            Self::Window => "window",
            Self::Full => "full",
        }
    }
}

/// How the canvas and the scene in it are sized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureScale {
    /// Output pixels per CSS pixel.
    pub pixel_ratio: f64,
    /// The scene scale, or with `Resolution::Automatic` where it starts.
    pub render_scale: f32,
    /// The scales automatic resolution picks from, the coarsest first.
    pub render_scales: [f32; 2],
}

/// What the game draws itself with. Each has shader programs of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PictureStyle {
    /// Plain shapes, in simple_trial.rs. No preset changes it.
    Simple,
    Realistic,
}

impl PictureStyle {
    const ALL: [Self; 2] = [Self::Simple, Self::Realistic];

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Realistic => "realistic",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsSettings {
    pub picture: PictureStyle,
    pub quality: GraphicsQuality,
    pub resolution: Resolution,
    pub frame_rate_cap: Option<f64>,
}

impl GraphicsSettings {
    pub fn from_sources(saved: &str, search: &str, device: Device) -> Self {
        let mut picture = match device {
            Device::CompatibleOnly | Device::SlowTouch => PictureStyle::Simple,
            _ => PictureStyle::Realistic,
        };
        let mut quality = match device {
            Device::Computer => GraphicsQuality::Medium,
            Device::FastComputer => GraphicsQuality::High,
            _ => GraphicsQuality::Low,
        };
        let mut resolution = Resolution::Automatic;
        let mut chosen_cap = None;
        for (key, value) in saved
            .trim_start_matches('?')
            .split('&')
            .chain(search.trim_start_matches('?').split('&'))
            .filter_map(|parameter| parameter.split_once('='))
        {
            match key {
                "picture" if device != Device::CompatibleOnly => {
                    picture = PictureStyle::parse(value).unwrap_or(picture);
                }
                "quality" => {
                    quality = GraphicsQuality::parse(value).unwrap_or(quality);
                }
                "resolution" => {
                    resolution = Resolution::parse(value).unwrap_or(resolution);
                }
                "fps" => match value.parse::<f64>() {
                    Ok(rate) if rate >= 0.0 && rate.is_finite() => {
                        chosen_cap = Some((1.0..=60.0).contains(&rate).then_some(rate));
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        let usual_cap = match device {
            Device::Computer | Device::FastComputer => 60.0,
            _ => 30.0,
        };
        Self {
            picture,
            quality,
            resolution,
            frame_rate_cap: chosen_cap.unwrap_or(Some(usual_cap)),
        }
    }

    /// The picture's scale on a screen of `device_pixel_ratio` physical pixels
    /// per CSS pixel. Browser zoom changes that ratio, and with it how many
    /// pixels `Resolution::Window` is.
    pub fn picture_scale(&self, device_pixel_ratio: f64) -> PictureScale {
        let range = match self.picture {
            PictureStyle::Simple => GraphicsQuality::Low,
            PictureStyle::Realistic => self.quality,
        }
        .resolution_range();
        let [coarsest, finest] = range.render_scales;
        let usual_ratio = device_pixel_ratio.min(range.pixel_ratio);
        let scene_ratio = match self.resolution {
            Resolution::Automatic if self.adapts_resolution() => {
                return PictureScale {
                    pixel_ratio: usual_ratio,
                    render_scale: (1.0 / usual_ratio as f32).clamp(coarsest, finest),
                    render_scales: range.render_scales,
                };
            }
            Resolution::Half => 0.5 * device_pixel_ratio,
            Resolution::Automatic | Resolution::Window => device_pixel_ratio.min(1.0),
            Resolution::Full => device_pixel_ratio,
        };
        let pixel_ratio = usual_ratio.max(scene_ratio);
        let render_scale = (scene_ratio / pixel_ratio) as f32;
        PictureScale {
            pixel_ratio,
            render_scale,
            render_scales: [render_scale; 2],
        }
    }

    /// Whether the resolution follows the load. At the display's own rate it
    /// keeps the window's size, because the load can't be told: a frame that
    /// misses a refresh on a fast display and one from a chip that slowed its
    /// clock on a slow display take the same time.
    pub fn adapts_resolution(&self) -> bool {
        self.resolution == Resolution::Automatic && self.frame_rate_cap.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_bake_memory_holds_1080p_and_raised_memory_1440p_at_one_texel_per_pixel() {
        let density = |size, device_memory_gb| {
            crate::baked_surface_sizes(size, baked_surface_memory_bytes(false, device_memory_gb))
                .density
        };
        assert_eq!(density((1920, 1080), None), 1.0);
        assert_eq!(density((2560, 1440), Some(8.0)), 1.0);
    }

    #[test]
    fn a_large_reported_device_memory_raises_only_the_desktop_bake_memory() {
        let desktop = baked_surface_memory_bytes(false, None);
        assert_eq!(baked_surface_memory_bytes(false, Some(4.0)), desktop);
        assert!(baked_surface_memory_bytes(false, Some(8.0)) > desktop);
        let touch = baked_surface_memory_bytes(true, None);
        assert!(touch < desktop);
        assert_eq!(baked_surface_memory_bytes(true, Some(8.0)), touch);
    }

    #[test]
    fn scene_size_rounds_the_scaled_output_within_its_bounds() {
        assert_eq!(scene_render_size(1921, 1081, 1.0), (1921, 1081));
        assert_eq!(scene_render_size(1920, 1080, 0.5), (960, 540));
        assert_eq!(scene_render_size(1920, 1080, 0.67), (1286, 724));
        assert_eq!(scene_render_size(1920, 1080, 0.25), (768, 432));
        assert_eq!(scene_render_size(1920, 1080, 2.0), (1920, 1080));
        assert_eq!(scene_render_size(1, 3, 0.5), (1, 2));
    }

    fn rendered_frames(pacer: &mut FramePacer, interval_ms: &[f64], cap: Option<f64>) -> Vec<bool> {
        interval_ms
            .iter()
            .map(|interval| {
                let due = pacer.frame_due(interval / 1000.0, cap);
                if due {
                    pacer.frame_rendered(cap);
                }
                due
            })
            .collect()
    }

    #[test]
    fn a_due_frame_that_could_not_render_stays_due() {
        let mut pacer = FramePacer::default();
        let frame = 1.0 / 60.0;
        assert!(!pacer.frame_due(frame, Some(30.0)));
        assert!(pacer.frame_due(frame, Some(30.0)));
        assert!(pacer.frame_due(frame, Some(30.0)));
        pacer.frame_rendered(Some(30.0));
        let after = rendered_frames(&mut pacer, &[1000.0 * frame; 4], Some(30.0));
        assert_eq!(after.iter().filter(|due| **due).count(), 2, "{after:?}");
    }

    #[test]
    fn uncapped_or_slower_than_cap_display_renders_every_frame() {
        let display = [1000.0 / 60.0; 30];
        for cap in [None, Some(60.0), Some(144.0)] {
            let frames = rendered_frames(&mut FramePacer::default(), &display, cap);
            assert!(frames.iter().all(|due| *due), "{cap:?}");
        }
    }

    #[test]
    fn a_cap_dividing_the_refresh_rate_renders_evenly_despite_jitter() {
        let jittered: Vec<f64> = (0..60)
            .map(|frame| 1000.0 / 60.0 + if frame % 3 == 0 { 0.4 } else { -0.2 })
            .collect();
        let frames = rendered_frames(&mut FramePacer::default(), &jittered, Some(30.0));
        for pair in frames.chunks(2) {
            assert_eq!(pair.iter().filter(|due| **due).count(), 1, "{frames:?}");
        }
    }

    #[test]
    fn a_cap_not_dividing_the_refresh_rate_holds_its_average_rate() {
        let display = [1000.0 / 144.0; 144 * 5];
        let frames = rendered_frames(&mut FramePacer::default(), &display, Some(60.0));
        let rendered = frames.iter().filter(|due| **due).count();
        assert!((299..=301).contains(&rendered), "{rendered}");
        let segments: Vec<usize> = frames.split(|due| *due).map(<[bool]>::len).collect();
        let gaps = &segments[1..segments.len() - 1];
        assert!(gaps.iter().all(|gap| (1..=2).contains(gap)), "{gaps:?}");
    }

    #[test]
    fn a_long_pause_renders_once_without_a_catch_up_burst() {
        let mut pacer = FramePacer::default();
        rendered_frames(&mut pacer, &[1000.0 / 60.0; 10], Some(30.0));
        assert!(pacer.frame_due(5.0, Some(30.0)));
        pacer.frame_rendered(Some(30.0));
        let after = rendered_frames(&mut pacer, &[1000.0 / 60.0; 10], Some(30.0));
        assert!(after.iter().filter(|due| **due).count() <= 6, "{after:?}");
    }

    const SIXTIETH_MS: f64 = 1000.0 / 60.0;

    fn record_window(controller: &mut ResolutionController, frame_ms: f64, maximum: f32) -> f32 {
        let mut scale = 0.0;
        for _ in 0..RESOLUTION_WINDOW_FRAMES {
            scale = controller.record_frame(frame_ms, SIXTIETH_MS, [0.5, maximum]);
        }
        scale
    }

    #[test]
    fn resolution_holds_until_a_window_of_frames_is_measured() {
        let mut controller = ResolutionController::new(1.0);
        for _ in 1..RESOLUTION_WINDOW_FRAMES {
            assert_eq!(controller.record_frame(40.0, SIXTIETH_MS, [0.5, 1.0]), 1.0);
        }
        assert!(controller.record_frame(40.0, SIXTIETH_MS, [0.5, 1.0]) < 1.0);
    }

    #[test]
    fn resolution_falls_with_pixel_cost_to_the_minimum() {
        let mut controller = ResolutionController::new(1.0);
        let fitted = record_window(&mut controller, SIXTIETH_MS * 4.0, 1.0);
        assert_eq!(fitted, 0.5);
        assert_eq!(record_window(&mut controller, 100.0, 1.0), 0.5);

        let mut controller = ResolutionController::new(1.0);
        let slightly_over = record_window(&mut controller, 18.0, 1.0);
        assert!(
            (0.85..=0.95).contains(&slightly_over),
            "a small overrun still drops at least one step: {slightly_over}"
        );
    }

    struct Chip {
        name: &'static str,
        frame_rate: f64,
        scales: [f32; 2],
        /// A frame's work in ms at full clock, and the fastest clock then, by
        /// seconds and scene scale.
        load: fn(f64, f64) -> (f64, f64),
        /// The scales it may end at.
        ends: [f32; 2],
    }

    /// When the browser reports a frame that finished at a time in ms, by its number.
    type Report = fn(f64, u32) -> f64;

    /// Plays 15 minutes and returns the scale at the end and the changes in the
    /// last ten. A chip kept to a share of its time slows its clock until its
    /// frames take that share of the interval, as phones and laptops do.
    fn play(chip: &Chip, kept_busy: Option<f64>, reported_ms: Report) -> (f32, u32) {
        let interval_ms = 1000.0 / chip.frame_rate;
        let mut controller = ResolutionController::new(chip.scales[1]);
        let mut frame_clock = FrameClock::default();
        let (mut scale, mut changes) = (chip.scales[1], 0);
        let (mut submitted_ms, mut finished_ms, mut clock) = (0.0_f64, 0.0_f64, 1.0);
        let mut reports = [0.0_f64; 3];
        for frame in 0_u32.. {
            if submitted_ms > 15.0 * 60_000.0 {
                break;
            }
            let (work_ms, fastest) = (chip.load)(submitted_ms / 1000.0, f64::from(scale));
            if let Some(share) = kept_busy {
                let wanted = (work_ms / (share * interval_ms)).clamp(0.15, fastest);
                clock += 0.1 * (wanted - clock);
            }
            finished_ms = finished_ms.max(submitted_ms) + work_ms / clock.min(fastest);
            let completed_ms = reported_ms(finished_ms, frame).max(reports[2]);
            let frame_ms = frame_clock.frame_ms(submitted_ms, completed_ms);
            let next = controller.record_frame(frame_ms, interval_ms, chip.scales);
            changes += u32::from(next != scale && submitted_ms >= 5.0 * 60_000.0);
            scale = next;
            // The page submits at most three frames ahead of the reports.
            reports = [reports[1], reports[2], completed_ms];
            submitted_ms = (submitted_ms + interval_ms).max(reports[0]);
        }
        (scale, changes)
    }

    #[test]
    fn automatic_resolution_finds_what_a_chip_can_draw_and_stays_there() {
        let phone = |name, load, ends| Chip {
            name,
            frame_rate: 30.0,
            scales: [0.4, 0.67],
            load,
            ends,
        };
        let laptop = |name, load, ends| Chip {
            name,
            frame_rate: 60.0,
            scales: [0.5, 1.0],
            load,
            ends,
        };
        let chips = [
            phone(
                "a phone with room",
                |_, scale| (5.0 + 10.0 * scale * scale, 1.0),
                [0.67, 0.67],
            ),
            laptop(
                "a laptop with room after a stall while loading",
                |seconds, scale| {
                    let work_ms = 2.0 + 6.0 * scale * scale;
                    (if seconds < 3.0 { 120.0 } else { work_ms }, 1.0)
                },
                [1.0, 1.0],
            ),
            laptop(
                "a laptop that fits three quarters",
                |_, scale| (3.0 + 24.0 * scale * scale, 1.0),
                [0.65, 0.81],
            ),
            laptop(
                "a load that swings every 20 seconds and fits 0.93 at its peak",
                |seconds, scale| {
                    let full_ms = 14.0 + 5.0 * (std::f64::consts::TAU * seconds / 20.0).sin();
                    (full_ms * (0.2 + 0.8 * scale * scale), 1.0)
                },
                [0.8, 1.0],
            ),
            phone(
                "a phone that heat slows to 60 % over ten minutes",
                |seconds, scale| {
                    let fastest = 1.0 - 0.4 * (seconds / 600.0).min(1.0);
                    (6.0 + 45.0 * scale * scale, fastest)
                },
                [0.45, 0.61],
            ),
            phone(
                "a phone that cools down after five minutes",
                |seconds, scale| {
                    let fastest = if seconds < 300.0 { 0.5 } else { 1.0 };
                    (6.0 + 45.0 * scale * scale, fastest)
                },
                [0.67, 0.67],
            ),
        ];
        let browsers: [(&str, Report); 3] = [
            ("at once", |finished_ms, _| finished_ms),
            ("up to 12 ms late", |finished_ms, frame| {
                finished_ms + f64::from(frame * 7 % 13)
            }),
            ("two refreshes at a time", |finished_ms, _| {
                (finished_ms / (2.0 * SIXTIETH_MS)).ceil() * 2.0 * SIXTIETH_MS
            }),
        ];
        for chip in &chips {
            for (reported, reported_ms) in browsers {
                for kept_busy in [None, Some(0.65), Some(0.8), Some(0.9)] {
                    let (scale, changes) = play(chip, kept_busy, reported_ms);
                    assert!(
                        (chip.ends[0]..=chip.ends[1]).contains(&scale) && changes <= 2 * 10,
                        "{}, reported {reported}, kept busy {kept_busy:?}: \
                         ends at {scale}, {changes} changes in ten minutes",
                        chip.name,
                    );
                }
            }
        }
    }

    #[test]
    fn a_stop_of_the_page_leaves_the_resolution_alone() {
        // Frames that keep up average the interval once their reports overlap,
        // here on a screen slightly slower than 60 Hz.
        let usual_ms = 17.0;
        for stop_ms in [60.0, 100.0, 60_000.0] {
            let mut controller = ResolutionController::new(1.0);
            for frame in 0..5 * 60 * 60 {
                let stops = frame % (60 * 60) == 100;
                let frame_ms = if stops { stop_ms } else { usual_ms };
                let scale = controller.record_frame(frame_ms, SIXTIETH_MS, [0.5, 1.0]);
                assert_eq!(scale, 1.0, "a stop of {stop_ms} ms, frame {frame}");
            }
        }
    }

    #[test]
    fn resolution_follows_a_lowered_maximum_immediately() {
        let mut controller = ResolutionController::new(1.0);
        assert_eq!(controller.record_frame(1.0, SIXTIETH_MS, [0.5, 0.6]), 0.6);
    }

    #[test]
    fn the_best_quality_fits_only_after_seconds_of_steady_room() {
        let mut controller = ResolutionController::new(1.0);
        record_window(&mut controller, 2.0, 1.0);
        assert!(!controller.best_quality_fits());
        record_window(&mut controller, 12.0, 1.0);
        for _ in 1..SETTLED_WINDOWS {
            record_window(&mut controller, 2.0, 1.0);
            assert!(!controller.best_quality_fits());
        }
        record_window(&mut controller, 2.0, 1.0);
        assert!(controller.best_quality_fits());
    }

    #[test]
    fn a_phone_is_too_slow_once_it_misses_30_frames_a_second_at_the_coarsest_scale() {
        let too_slow = |frame_ms: f64, interval_ms: f64| {
            let mut controller = ResolutionController::new(0.67);
            for _ in 0..10 * RESOLUTION_WINDOW_FRAMES {
                controller.record_frame(frame_ms, interval_ms, [0.4, 0.67]);
            }
            controller.is_too_slow()
        };
        assert!(too_slow(40.0, 1000.0 / 30.0));
        assert!(!too_slow(33.0, 1000.0 / 30.0));
        // It misses only what the player asks beyond that.
        assert!(!too_slow(25.0, SIXTIETH_MS));
        let mut starting = ResolutionController::new(0.67);
        record_window(&mut starting, 200.0, 0.67);
        assert!(!starting.is_too_slow());
    }

    #[test]
    fn a_device_starts_with_its_preset_and_a_players_choice_wins() {
        for (device, quality) in [
            (Device::SlowTouch, GraphicsQuality::Low),
            (Device::Touch, GraphicsQuality::Low),
            (Device::Computer, GraphicsQuality::Medium),
            (Device::FastComputer, GraphicsQuality::High),
        ] {
            let default = GraphicsSettings::from_sources("", "?webtransportPort=1", device);
            assert_eq!(default.quality, quality);
            assert_eq!(default.resolution, Resolution::Automatic);
            let simple = default.picture == PictureStyle::Simple;
            assert_eq!(simple, device == Device::SlowTouch);
            for chosen in GraphicsQuality::ALL {
                for picture in PictureStyle::ALL {
                    let saved = format!("picture={}&quality={}", picture.name(), chosen.name());
                    let settings = GraphicsSettings::from_sources(&saved, "", device);
                    assert_eq!((settings.picture, settings.quality), (picture, chosen));
                }
            }
        }
        let only = GraphicsSettings::from_sources("picture=realistic", "", Device::CompatibleOnly);
        assert_eq!(only.picture, PictureStyle::Simple);
    }

    #[test]
    fn only_the_player_changes_the_frame_rate() {
        for (device, usual) in [
            (Device::SlowTouch, 30.0),
            (Device::Touch, 30.0),
            (Device::Computer, 60.0),
            (Device::FastComputer, 60.0),
        ] {
            for quality in ["low", "medium", "high"] {
                for (chosen, cap) in [
                    ("", Some(usual)),
                    ("&fps=30", Some(30.0)),
                    ("&fps=60", Some(60.0)),
                    ("&fps=120", None),
                    ("&fps=0", None),
                ] {
                    let saved = format!("quality={quality}{chosen}");
                    let settings = GraphicsSettings::from_sources(&saved, "", device);
                    assert_eq!(settings.frame_rate_cap, cap, "{device:?} {saved}");
                    assert_eq!(settings.adapts_resolution(), cap.is_some(), "{saved}");
                    if cap.is_none() {
                        let window = GraphicsSettings {
                            resolution: Resolution::Window,
                            ..settings
                        };
                        assert_eq!(settings.picture_scale(2.0), window.picture_scale(2.0));
                    }
                }
            }
        }
    }

    #[test]
    fn an_address_overrides_saved_settings_where_it_is_readable() {
        let device = Device::Computer;
        let overridden = GraphicsSettings::from_sources(
            "quality=low&fps=30&resolution=auto",
            "?quality=high&fps=0&resolution=window",
            device,
        );
        assert_eq!(overridden.quality, GraphicsQuality::High);
        assert_eq!(overridden.frame_rate_cap, None);
        assert_eq!(overridden.resolution, Resolution::Window);
        for saved in ["", "quality=low&fps=45&resolution=half"] {
            for invalid in [
                "?quality=ultra&fps=-5&resolution=0.5",
                "?quality=&fps=NaN&resolution=",
                "?fps=inf&resolution=Full",
            ] {
                assert_eq!(
                    GraphicsSettings::from_sources(saved, invalid, device),
                    GraphicsSettings::from_sources(saved, "", device)
                );
            }
        }
    }

    #[test]
    fn a_fixed_resolution_draws_the_pixels_it_names_on_every_screen() {
        for quality in GraphicsQuality::ALL {
            for device_pixel_ratio in [0.67_f64, 1.0, 1.25, 1.5, 2.0, 2.625, 3.0, 4.0] {
                for (resolution, scene_ratio) in [
                    ("window", device_pixel_ratio.min(1.0)),
                    ("half", 0.5 * device_pixel_ratio),
                    ("full", device_pixel_ratio),
                ] {
                    let saved = format!("quality={}&resolution={resolution}", quality.name());
                    let scale = GraphicsSettings::from_sources(&saved, "", Device::Touch)
                        .picture_scale(device_pixel_ratio);
                    let drawn = scale.pixel_ratio * f64::from(scale.render_scale);
                    assert!(
                        (drawn - scene_ratio).abs() < 1e-6,
                        "{saved} at {device_pixel_ratio}: {scale:?}"
                    );
                    assert!(scale.pixel_ratio <= device_pixel_ratio);
                    assert!((MINIMUM_RENDER_SCALE..=1.0).contains(&scale.render_scale));
                }
            }
        }
    }

    #[test]
    fn automatic_resolution_starts_within_its_presets_range() {
        for quality in GraphicsQuality::ALL {
            let saved = format!("quality={}", quality.name());
            let settings = GraphicsSettings::from_sources(&saved, "", Device::Touch);
            for device_pixel_ratio in [0.67_f64, 1.0, 1.25, 1.5, 2.0, 3.0] {
                let scale = settings.picture_scale(device_pixel_ratio);
                let [coarsest, finest] = scale.render_scales;
                assert!(MINIMUM_RENDER_SCALE <= coarsest && coarsest < finest && finest <= 1.0);
                assert!((coarsest..=finest).contains(&scale.render_scale));
                assert!(scale.pixel_ratio <= device_pixel_ratio);
            }
        }
    }
}
