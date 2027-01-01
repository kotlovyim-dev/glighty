//! The window's surface, and the one place where a frame is handed over and shown.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use uc_world::WorldSpec;
use winit::window::Window;

use super::pacing::present_mode;
use crate::overlay::Overlay;
use crate::pipeline::InkEmberPipeline;
use crate::{RenderError, mesh_asset_to_render_mesh};

pub(super) struct GpuWindow {
    pub(super) window: Arc<Window>,
    pub(super) surface: wgpu::Surface<'static>,
    pub(super) config: wgpu::SurfaceConfiguration,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) pipeline: InkEmberPipeline,
    pub(super) overlay: Overlay,
    pub(super) adapter: wgpu::AdapterInfo,
    offered: Vec<wgpu::PresentMode>,
    /// Measurements only: as if the card had no better mode.
    pub(super) plain_vsync: bool,
    timer: Option<GpuTimer>,
    /// Frames the card may still be working on, oldest first.
    sent: VecDeque<wgpu::SubmissionIndex>,
    sent_count: u32,
    done_count: Arc<AtomicU32>,
}

impl GpuWindow {
    pub(super) fn new(window: Arc<Window>, spec: &WorldSpec, vsync: bool) -> Result<Self, RenderError> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or(RenderError::NoAdapter)?;
        // Measuring the card is a help, not a need: without it the waiting stays off.
        let timing = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let timing = if adapter.features().contains(timing) { timing } else { wgpu::Features::empty() };
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("uniquecore_window_device"),
                required_features: timing,
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: present_mode(&caps.present_modes, vsync),
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            // No pictures waiting in line in front of the monitor.
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);
        let mut pipeline = InkEmberPipeline::new(&device, format, config.width, config.height);
        for (name, asset) in uc_anim::ProceduralMeshLibrary::builtin() {
            pipeline.register_mesh(&device, &name, &mesh_asset_to_render_mesh(&asset));
        }
        pipeline.load_scenery(&device, spec);
        let overlay = Overlay::new(&device, format);
        let timer = (!timing.is_empty()).then(|| GpuTimer::new(&device, &queue));
        Ok(Self {
            window,
            surface,
            config,
            device,
            queue,
            pipeline,
            overlay,
            adapter: adapter.get_info(),
            offered: caps.present_modes,
            plain_vsync: false,
            timer,
            sent: VecDeque::new(),
            sent_count: 0,
            done_count: Arc::default(),
        })
    }

    pub(super) fn resize(&mut self, width: u32, height: u32) {
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.pipeline.resize(&self.device, width, height);
    }

    pub(super) fn set_vsync(&mut self, vsync: bool) {
        let offered: &[wgpu::PresentMode] = if self.plain_vsync { &[] } else { &self.offered };
        let mode = present_mode(offered, vsync);
        if mode != self.config.present_mode {
            self.config.present_mode = mode;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Showing a picture waits for the monitor.
    pub(super) fn blocking(&self) -> bool {
        self.config.present_mode == wgpu::PresentMode::Fifo
    }

    /// Seconds between two pictures of the monitor the window is on.
    pub(super) fn refresh_secs(&self) -> f64 {
        let hz = self
            .window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .map_or(60.0, |milli| f64::from(milli) / 1000.0);
        1.0 / hz.clamp(24.0, 1000.0)
    }

    /// Waits until the card has at most the previous frame left, so never more than one waits.
    /// `true` if there was something to wait for, which tells exactly when the card got there.
    pub(super) fn wait_for_older_frames(&mut self) -> bool {
        let start = Instant::now();
        while self.sent.len() > 1 {
            if let Some(oldest) = self.sent.pop_front() {
                self.device.poll(wgpu::Maintain::WaitForSubmissionIndex(oldest));
            }
        }
        start.elapsed() > Duration::from_micros(60)
    }

    /// New measurements on the card, in seconds: the scene, and what came after it.
    pub(super) fn gpu_times(&mut self) -> Vec<[f64; 2]> {
        self.device.poll(wgpu::Maintain::Poll);
        self.timer.as_mut().map_or_else(Vec::new, GpuTimer::collect)
    }

    /// The card has finished everything it was given.
    pub(super) fn is_idle(&self) -> bool {
        self.done_count.load(Ordering::Acquire) == self.sent_count
    }

    /// Hands over the scene. The last part follows with [`GpuWindow::end_frame`].
    pub(super) fn send_scene(&mut self, scene: wgpu::CommandBuffer) {
        let marks = self.timer.as_mut().and_then(|timer| timer.scene(&self.device));
        let (first, last) = marks.map_or((None, None), |(a, b)| (Some(a), Some(b)));
        self.queue.submit(first.into_iter().chain([scene]).chain(last));
    }

    /// Hands the last part to the card and shows the picture. Every frame of the window ends here.
    /// `submitted` runs as soon as the card has its work.
    pub(super) fn end_frame(
        &mut self,
        frame: wgpu::SurfaceTexture,
        work: impl IntoIterator<Item = wgpu::CommandBuffer>,
        submitted: impl FnOnce(),
    ) {
        let marks = self.timer.as_mut().and_then(|timer| timer.last_part(&self.device));
        let (first, last) = marks.map_or((None, None), |(a, b)| (Some(a), Some(b)));
        let index = self.queue.submit(first.into_iter().chain(work).chain(last));
        submitted();
        if let Some(timer) = &mut self.timer {
            timer.read_back();
        }
        self.sent.push_back(index);
        self.sent_count = self.sent_count.wrapping_add(1);
        let (count, done) = (self.sent_count, self.done_count.clone());
        self.queue.on_submitted_work_done(move || done.store(count, Ordering::Release));
        self.window.pre_present_notify();
        frame.present();
    }
}

const SLOTS: usize = 4;
const FREE: u32 = 0;
const WAITING: u32 = 1;
const READY: u32 = 2;
const FAILED: u32 = 3;

/// Asks the card for the time before and after the scene, and before and after the last part. Answers come some frames
/// later, and a frame is simply not measured while every slot is still waiting for one.
struct GpuTimer {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    slots: Vec<(wgpu::Buffer, Arc<AtomicU32>)>,
    asked: Option<usize>,
    secs_per_tick: f64,
}

impl GpuTimer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame_times"),
                size: 32,
                usage,
                mapped_at_creation: false,
            })
        };
        let read = wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST;
        Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("frame_times"),
                ty: wgpu::QueryType::Timestamp,
                count: 4,
            }),
            resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            slots: (0..SLOTS).map(|_| (buffer(read), Arc::default())).collect(),
            asked: None,
            secs_per_tick: f64::from(queue.get_timestamp_period()) * 1e-9,
        }
    }

    /// Commands for before and after the scene.
    fn scene(&mut self, device: &wgpu::Device) -> Option<(wgpu::CommandBuffer, wgpu::CommandBuffer)> {
        let slot = self.slots.iter().position(|(_, state)| state.load(Ordering::Acquire) == FREE)?;
        self.asked = Some(slot);
        let mark = |index| {
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.write_timestamp(&self.queries, index);
            encoder.finish()
        };
        Some((mark(0), mark(1)))
    }

    /// Commands for before and after the last part, if the scene before it was measured.
    fn last_part(&mut self, device: &wgpu::Device) -> Option<(wgpu::CommandBuffer, wgpu::CommandBuffer)> {
        let slot = self.asked?;
        let encoder = || device.create_command_encoder(&Default::default());
        let (mut first, mut last) = (encoder(), encoder());
        first.write_timestamp(&self.queries, 2);
        last.write_timestamp(&self.queries, 3);
        last.resolve_query_set(&self.queries, 0..4, &self.resolved, 0);
        last.copy_buffer_to_buffer(&self.resolved, 0, &self.slots[slot].0, 0, 32);
        Some((first.finish(), last.finish()))
    }

    /// Call after the commands were submitted.
    fn read_back(&mut self) {
        if let Some(slot) = self.asked.take() {
            let (buffer, state) = &self.slots[slot];
            state.store(WAITING, Ordering::Release);
            let state = state.clone();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
                state.store(if result.is_ok() { READY } else { FAILED }, Ordering::Release);
            });
        }
    }

    fn collect(&mut self) -> Vec<[f64; 2]> {
        let mut out = Vec::new();
        for (buffer, state) in &self.slots {
            if state.load(Ordering::Acquire) == READY {
                let t: [u64; 4] = bytemuck::pod_read_unaligned(&buffer.slice(..).get_mapped_range());
                buffer.unmap();
                state.store(FREE, Ordering::Release);
                let took = |a: u64, b: u64| b.saturating_sub(a) as f64 * self.secs_per_tick;
                let parts = [took(t[0], t[1]), took(t[2], t[3])];
                // Clocks that jump give nonsense, which is better left out.
                if parts.iter().all(|secs| *secs < 1.0) {
                    out.push(parts);
                }
            }
        }
        out
    }
}
