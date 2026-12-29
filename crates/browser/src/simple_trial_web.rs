use super::*;
use crate::{Flotsam, SimpleTrialFrame, SimpleTrialPicture};

/// The simple picture in the page's canvas. It builds its own small
/// shader and nothing of the scene's.
pub(super) struct SimpleTrialRenderer {
    _page_gpu_session: PageGpuSession,
    canvas: HtmlCanvasElement,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    terminal_error: Arc<AtomicBool>,
    picture: SimpleTrialPicture,
    flotsam: Vec<Flotsam>,
    graphics: GraphicsSettings,
    frame_queue: FrameQueue,
    frame_pacer: FramePacer,
    seconds_since_drawn: f64,
    presented_frames: u64,
}

fn pixel_ratio(graphics: GraphicsSettings) -> f64 {
    graphics.picture_scale(device_pixel_ratio()).pixel_ratio
}

impl SimpleTrialRenderer {
    pub(super) async fn new(
        canvas: HtmlCanvasElement,
        graphics: GraphicsSettings,
    ) -> Result<Self, JsValue> {
        let OpenCanvas {
            page_gpu_session,
            device,
            queue,
            surface,
            config,
            terminal_error,
        } = open_canvas(&canvas, pixel_ratio(graphics), false).await?;
        let picture = SimpleTrialPicture::new(&device, config.format);
        pipelines_built().await?;
        Ok(Self {
            _page_gpu_session: page_gpu_session,
            canvas,
            device,
            queue,
            surface,
            config,
            configured: false,
            terminal_error,
            picture,
            flotsam: Vec::new(),
            graphics,
            frame_queue: FrameQueue::default(),
            frame_pacer: FramePacer::default(),
            seconds_since_drawn: 0.0,
            presented_frames: 0,
        })
    }
}

impl Picture for SimpleTrialRenderer {
    fn canvas(&self) -> &HtmlCanvasElement {
        &self.canvas
    }

    fn is_available(&self) -> bool {
        !self.terminal_error.load(Ordering::Acquire)
    }

    fn begin_frame(&mut self, elapsed_seconds: f64) -> Option<FramePermit> {
        self.seconds_since_drawn += elapsed_seconds.max(0.0);
        self.frame_pacer
            .frame_due(elapsed_seconds, self.graphics.frame_rate_cap)
            .then(|| self.frame_queue.try_acquire())
            .flatten()
    }

    fn render(
        &mut self,
        frame_permit: FramePermit,
        scenes: &[BoatScene],
        match_seed: Option<u64>,
        world_geometry: WorldGeometry,
        render_clock: Option<(u64, f32)>,
        camera_m: Vector,
        view_height_m: f32,
    ) -> Result<(), JsValue> {
        let (Some(match_seed), Some(clock)) = (match_seed, render_clock) else {
            return Ok(());
        };
        let size = canvas_dimensions(
            &self.canvas,
            self.device.limits().max_texture_dimension_2d,
            pixel_ratio(self.graphics),
        );
        if !self.configured || size != (self.config.width, self.config.height) {
            self.configured = true;
            (self.config.width, self.config.height) = size;
            self.surface.configure(&self.device, &self.config);
        }
        let frame = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => frame,
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => return Ok(()),
            CurrentSurfaceTexture::Validation => {
                // The next `BrowserGame::frame` returns to the last picture or reports it.
                web_sys::console::error_1(&"WebGPU rejected the current surface texture".into());
                self.terminal_error.store(true, Ordering::Release);
                return Ok(());
            }
            _ => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
        };
        self.frame_pacer
            .frame_rendered(self.graphics.frame_rate_cap);
        self.picture.draw(
            &self.device,
            &self.queue,
            &frame.texture.create_view(&Default::default()),
            size,
            &SimpleTrialFrame {
                world_geometry,
                match_seed,
                clock,
                camera_m,
                view_height_m,
                scenes,
                flotsam: &self.flotsam,
                elapsed_seconds: mem::take(&mut self.seconds_since_drawn),
            },
        );
        self.queue
            .on_submitted_work_done(move || drop(frame_permit));
        self.queue.present(frame);
        self.presented_frames += 1;
        Ok(())
    }

    fn presented_frames(&self) -> u64 {
        self.presented_frames
    }

    fn graphics(&self) -> GraphicsSettings {
        self.graphics
    }

    fn set_graphics(&mut self, graphics: GraphicsSettings) {
        self.graphics = graphics;
        self.frame_pacer = FramePacer::default();
    }

    fn set_flotsam(&mut self, flotsam: Vec<Flotsam>) {
        self.flotsam = flotsam;
    }

    fn drawn_resolution(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    fn best_quality_fits(&self) -> bool {
        false
    }

    fn is_too_slow(&self) -> bool {
        false
    }

    fn skip_time(&mut self) {
        self.seconds_since_drawn = 0.0;
    }

    fn stop(&mut self) {
        self.terminal_error.store(true, Ordering::Release);
        self.device.destroy();
    }

    fn take_canvas_back(&mut self) {
        self.configured = false;
    }
}
