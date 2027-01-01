//! Low input lag: when to read the mouse, how long a frame lasts, and honest numbers about both.
//!
//! The idea is to start a frame as late as possible without leaving the graphics card idle, so
//! the mouse is read shortly before its picture is finished instead of long before. Everything
//! here is plain arithmetic on seconds, so it is tested with simulated cards and monitors.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LowLag {
    Off,
    #[default]
    On,
    /// Waits without letting the processor doze off, and with a thinner safety margin.
    Boost,
}

impl LowLag {
    pub(crate) fn from_setting(value: u8) -> Self {
        match value {
            0 => LowLag::Off,
            2 => LowLag::Boost,
            _ => LowLag::On,
        }
    }
}

/// Remembers the latest values and answers what is typical and what is nearly the worst.
#[derive(Clone, Debug, Default)]
struct Recent {
    values: VecDeque<f64>,
}

impl Recent {
    const KEPT: usize = 48;
    /// With fewer values than this nothing can be predicted.
    const ENOUGH: usize = 12;

    fn add(&mut self, value: f64) {
        if self.values.len() == Self::KEPT {
            self.values.pop_front();
        }
        self.values.push_back(value);
    }

    /// The value that `share` of all values stay below.
    fn at(&self, share: f64) -> Option<f64> {
        if self.values.len() < Self::ENOUGH {
            return None;
        }
        let mut sorted: Vec<f64> = self.values.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        Some(sorted[((sorted.len() - 1) as f64 * share).round() as usize])
    }

    fn typical(&self) -> Option<f64> {
        self.at(0.5)
    }

    fn high(&self) -> Option<f64> {
        self.at(0.92)
    }
}

const LEAST_MARGIN: [f64; 2] = [0.0010, 0.0005];
const MOST_MARGIN: f64 = 0.005;
/// Added after a frame came too late because of a wait, and taken back over some seconds.
const MARGIN_STEP: f64 = 0.0007;
const MARGIN_DECAY: f64 = 0.998;
/// So many late frames close together mean that this machine cannot be predicted right now.
const TOO_MANY_LATE: f64 = 4.0;
const RETRY_SECS: f64 = 4.0;
const LONGEST_WAIT: f64 = 0.040;

/// Decides whether to let the graphics card finish the scene before the mouse is read again.
/// That gives the freshest angle, but the processor cannot prepare the next frame meanwhile, so it
/// is only worth it while the game keeps up with the monitor.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LatchWait {
    /// Frames in a row that took too long with the wait.
    slow: u32,
    /// Frames in a row that were fine with it.
    good: u32,
    /// Frames left before trying again, and how long the last pause was.
    pause: u32,
    last_pause: u32,
}

impl LatchWait {
    pub(crate) fn worth_it(&mut self) -> bool {
        self.pause = self.pause.saturating_sub(1);
        self.pause == 0
    }

    /// `interval` is the time from the start of the frame before to the start of this one.
    pub(crate) fn waited(&mut self, interval: f32, refresh: f32) {
        if interval < refresh * 1.3 {
            self.slow = 0;
            self.good += 1;
            if self.good > 600 {
                self.last_pause = 0;
            }
            return;
        }
        self.good = 0;
        self.slow += 1;
        if self.slow >= 3 {
            self.slow = 0;
            // Every attempt may cost a picture or two, so a slow machine is asked less and less.
            self.last_pause = (self.last_pause * 2).clamp(240, 7680);
            self.pause = self.last_pause;
        }
    }
}

/// Decides how long to wait before a frame begins, and before the mouse is read.
#[derive(Clone, Debug)]
pub(crate) struct Pacer {
    pub(crate) mode: LowLag,
    /// Seconds between two pictures of the monitor.
    pub(crate) refresh: f64,
    /// Showing a picture waits for the monitor (V-Sync without a spare picture).
    pub(crate) blocking: bool,
    /// Shortest time between two frames, if the player wants a limit.
    pub(crate) limit: Option<f64>,
    /// From the start of a frame until it is handed to the graphics card.
    cpu: Recent,
    gpu: Recent,
    /// The same for the last part of a frame: Frame Warp and everything on top of the picture.
    late_cpu: Recent,
    late_gpu: Recent,
    latch: LatchWait,
    margin: f64,
    /// When the card is expected to finish what it was given.
    card_free_at: f64,
    last_begin: f64,
    last_acquired: f64,
    waited: bool,
    late: f64,
    off_until: f64,
    pub(crate) late_frames: u32,
}

impl Default for Pacer {
    fn default() -> Self {
        Self {
            mode: LowLag::On,
            refresh: 1.0 / 60.0,
            blocking: false,
            limit: None,
            cpu: Recent::default(),
            gpu: Recent::default(),
            late_cpu: Recent::default(),
            late_gpu: Recent::default(),
            latch: LatchWait::default(),
            margin: LEAST_MARGIN[0],
            card_free_at: 0.0,
            last_begin: 0.0,
            last_acquired: 0.0,
            waited: false,
            late: 0.0,
            off_until: 0.0,
            late_frames: 0,
        }
    }
}

impl Pacer {
    /// Forgets what was learnt, for example after the quality or the window has changed.
    pub(crate) fn relearn(&mut self) {
        self.cpu = Recent::default();
        self.gpu = Recent::default();
        self.late_cpu = Recent::default();
        self.late_gpu = Recent::default();
        self.late = 0.0;
    }

    fn least_margin(&self) -> f64 {
        LEAST_MARGIN[usize::from(self.mode == LowLag::Boost)]
    }

    /// Everything that does not need the mouse is done, and a picture to draw into has been there
    /// since `acquired`. Returns when to read the mouse; `now` means at once.
    pub(crate) fn begin_at(&mut self, acquired: f64, now: f64) -> f64 {
        let missed = self.blocking
            && self.waited
            && self.last_acquired > 0.0
            && acquired - self.last_acquired > self.refresh * 1.5;
        if missed {
            self.came_late(now);
        }
        self.last_acquired = acquired;
        let limit = self.limit.map_or(now, |gap| self.last_begin + gap);
        let paced = if self.mode == LowLag::Off || now < self.off_until {
            now
        } else {
            self.paced(acquired).unwrap_or(now)
        };
        // Only a wait made by prediction can be at fault for a late frame.
        self.waited = paced > now + 0.0002;
        paced.max(limit).clamp(now, now + LONGEST_WAIT.max(self.limit.unwrap_or(0.0)))
    }

    fn paced(&self, acquired: f64) -> Option<f64> {
        let (cpu, gpu) = (self.cpu.high()?, self.gpu.high()?);
        let last = self.late_cpu.high().unwrap_or(0.0) + self.late_gpu.high().unwrap_or(0.0);
        // The card should get its next work just when it runs out of it.
        // Sometimes it is quicker than usual, and must not run dry then either.
        let early = self.gpu.typical()? - self.gpu.at(0.15)?;
        let card = self.card_free_at - early - cpu - self.margin;
        if !self.blocking {
            return Some(card);
        }
        // The picture should be finished just before the monitor asks for it. A frame that does
        // not fit into one refresh has nothing to gain from waiting for the monitor.
        let needed = cpu + gpu + last + self.margin;
        let monitor = if needed < self.refresh { acquired + self.refresh - needed } else { acquired };
        Some(monitor.max(card))
    }

    pub(crate) fn began(&mut self, at: f64) {
        // Keep the beat of the limit instead of adding every small delay to it.
        self.last_begin = match self.limit {
            Some(gap) if at - self.last_begin < gap * 1.5 => self.last_begin + gap,
            _ => at,
        };
    }

    /// The frame that began at `began` was handed over.
    pub(crate) fn submitted(&mut self, began: f64, at: f64) {
        let idle = at - self.card_free_at;
        if self.waited && !self.blocking && idle > 0.0004 {
            self.came_late(at);
        }
        self.cpu.add((at - began).max(0.0));
        self.card_free_at = self.card_free_at.max(at) + self.gpu.typical().unwrap_or(0.0);
        self.margin = (self.margin * MARGIN_DECAY).max(self.least_margin());
        self.late = (self.late - 0.02).max(0.0);
    }

    /// The scene is with the card, and only the last part is missing, which Frame Warp turns to the
    /// newest mouse position. Returns when to read the mouse for it: just before the card is done
    /// with the scene, or just before the monitor wants the picture.
    pub(crate) fn latch_at(&mut self, now: f64) -> f64 {
        if self.mode == LowLag::Off || now < self.off_until || !self.latch.worth_it() {
            return now;
        }
        let (Some(cpu), Some(gpu)) = (self.late_cpu.high(), self.late_gpu.high()) else {
            return now;
        };
        let card = self.card_free_at - cpu - self.margin;
        let monitor = if self.blocking {
            self.last_acquired + self.refresh - cpu - gpu - self.margin
        } else {
            now
        };
        card.max(monitor).clamp(now, now + LONGEST_WAIT)
    }

    /// `interval` is the time between the last two frames. Waiting for the card keeps the
    /// processor from preparing the next frame, so it is given up while frames take too long.
    pub(crate) fn latched(&mut self, interval: f64) {
        if self.limit.is_none_or(|gap| gap <= self.refresh) {
            self.latch.waited(interval as f32, self.refresh as f32);
        }
    }

    /// The last part, which read the mouse at `sampled`, was handed over.
    pub(crate) fn finished(&mut self, sampled: f64, at: f64) {
        self.late_cpu.add((at - sampled).max(0.0));
        self.card_free_at = self.card_free_at.max(at) + self.late_gpu.typical().unwrap_or(0.0);
    }

    fn came_late(&mut self, now: f64) {
        self.margin = (self.margin + MARGIN_STEP).min(MOST_MARGIN);
        self.late_frames = self.late_frames.wrapping_add(1);
        self.late += 1.0;
        if self.late > TOO_MANY_LATE {
            self.late = 0.0;
            self.off_until = now + RETRY_SECS;
        }
    }

    /// Time on the card for the scene and for the last part.
    pub(crate) fn gpu_took(&mut self, [scene, last]: [f64; 2]) {
        if scene > 0.0 && last >= 0.0 {
            self.gpu.add(scene);
            self.late_gpu.add(last);
        }
    }

    /// The card finished the frame before the last one right at `at`, so only one is left.
    pub(crate) fn one_frame_left(&mut self, at: f64) {
        if let Some(gpu) = self.gpu.typical() {
            self.card_free_at = at + gpu + self.late_gpu.typical().unwrap_or(0.0);
        }
    }

    /// The card has finished everything, seen at `at`.
    pub(crate) fn card_idle(&mut self, at: f64) {
        self.card_free_at = self.card_free_at.min(at);
    }

    pub(crate) fn gpu_secs(&self) -> Option<f64> {
        Some(self.gpu.typical()? + self.late_gpu.typical()?)
    }

    /// Estimated seconds from reading the mouse at `sampled` until the picture is on its way to
    /// the monitor. Mouse and monitor add their own delay, which no program can see.
    pub(crate) fn lag_estimate(&self, sampled: f64) -> f64 {
        let done = self.card_free_at;
        let shown = if self.blocking {
            // The next picture change after the work is done. Changes follow `last_acquired`.
            let beats = ((done - self.last_acquired) / self.refresh).ceil().max(1.0);
            self.last_acquired + beats * self.refresh
        } else {
            done
        };
        (shown - sampled).max(0.0)
    }
}

/// The present mode for the V-Sync setting, from what the card offers.
pub(crate) fn present_mode(offered: &[wgpu::PresentMode], vsync: bool) -> wgpu::PresentMode {
    use wgpu::PresentMode::{Fifo, Immediate, Mailbox};
    let order = if vsync { [Mailbox, Fifo, Fifo] } else { [Immediate, Mailbox, Fifo] };
    order.into_iter().find(|mode| offered.contains(mode)).unwrap_or(Fifo)
}

/// Seconds per frame just under `refresh_hz`, so pictures never queue up in front of the monitor.
pub(crate) fn limit_below(refresh_hz: f64) -> f64 {
    let hz = refresh_hz.clamp(24.0, 1000.0);
    1.0 / (hz - hz * hz / 3600.0).max(hz * 0.9)
}

/// Waits until `at`. Sleeping is exact to about half a millisecond on Windows, so the last bit is
/// spent spinning. `busy` never sleeps, which also keeps the processor at full speed.
pub(crate) fn wait_until(at: Instant, busy: bool, mut enough: impl FnMut() -> bool) {
    const SPIN: Duration = Duration::from_micros(900);
    const NAP: Duration = Duration::from_millis(1);
    loop {
        let left = at.saturating_duration_since(Instant::now());
        if left.is_zero() || enough() {
            return;
        }
        if busy || left < SPIN + NAP {
            std::hint::spin_loop();
        } else {
            std::thread::sleep(NAP);
        }
    }
}

/// Frame times without their jitter. What is held back is added later, so no time is ever lost.
#[derive(Clone, Debug, Default)]
pub(crate) struct FrameClock {
    recent: VecDeque<f32>,
    owed: f32,
}

impl FrameClock {
    /// A frame longer than this shows as what it is.
    const LONGEST: f32 = 0.1;

    pub(crate) fn step(&mut self, measured: f32) -> f32 {
        let measured = measured.clamp(0.0, Self::LONGEST);
        if self.recent.len() == 9 {
            self.recent.pop_front();
        }
        self.recent.push_back(measured);
        let mut sorted: Vec<f32> = self.recent.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        // The middle value ignores a single spike. The debt then brings the spike back softly.
        let middle = sorted[sorted.len() / 2];
        self.owed += measured - middle;
        let out = (middle + self.owed * 0.2).max(0.0);
        self.owed -= out - middle;
        if self.owed.abs() > 0.035 {
            // A real stall, not jitter: catch up now.
            let all = (out + self.owed).max(0.0);
            self.owed = 0.0;
            return all.min(Self::LONGEST);
        }
        out
    }
}

/// Numbers for the debug line and for comparing settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameReport {
    pub fps: f32,
    pub frame_ms: f32,
    /// Frames per second of the slowest hundredth of the frames.
    pub low_fps: f32,
    /// From reading the mouse to handing over the frame: measured.
    pub cpu_ms: f32,
    /// Measured on the card, or 0 when the card cannot tell.
    pub gpu_ms: f32,
    pub wait_ms: f32,
    /// From the mouse to the end of the work on the card, or the next picture change: estimated.
    pub lag_ms: f32,
    pub late_frames: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FrameSample {
    pub(crate) frame: f32,
    pub(crate) cpu: f32,
    pub(crate) wait: f32,
    pub(crate) lag: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FrameStats {
    samples: VecDeque<FrameSample>,
}

impl FrameStats {
    const KEPT: usize = 1000;

    pub(crate) fn clear(&mut self) {
        self.samples.clear();
    }

    pub(crate) fn add(&mut self, sample: FrameSample) {
        if self.samples.len() == Self::KEPT {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub(crate) fn report(&self, gpu: Option<f64>, late_frames: u32) -> FrameReport {
        if self.samples.is_empty() {
            return FrameReport::default();
        }
        let n = self.samples.len();
        let mean = |f: fn(&FrameSample) -> f32| self.samples.iter().map(f).sum::<f32>() / n as f32;
        let mut frames: Vec<f32> = self.samples.iter().map(|s| s.frame).collect();
        frames.sort_by(|a, b| b.total_cmp(a));
        let worst = &frames[..n.div_ceil(100)];
        let worst = worst.iter().sum::<f32>() / worst.len() as f32;
        let frame = mean(|s| s.frame);
        FrameReport {
            fps: 1.0 / frame.max(1e-5),
            frame_ms: frame * 1000.0,
            low_fps: 1.0 / worst.max(1e-5),
            cpu_ms: mean(|s| s.cpu) * 1000.0,
            gpu_ms: gpu.unwrap_or(0.0) as f32 * 1000.0,
            wait_ms: mean(|s| s.wait) * 1000.0,
            lag_ms: mean(|s| s.lag) * 1000.0,
            late_frames,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer with fixed speeds plus some deterministic unevenness.
    struct Machine {
        cpu: f64,
        gpu: f64,
        jitter: f64,
        refresh: f64,
        blocking: bool,
    }

    struct Outcome {
        fps: f64,
        lag: f64,
    }

    /// The processor may always be one frame ahead of the card, as in the real window.
    fn simulate(machine: &Machine, pacer: &mut Pacer, frames: usize) -> Outcome {
        pacer.blocking = machine.blocking;
        pacer.refresh = machine.refresh;
        let mut now = 1.0_f64;
        let mut done = [0.0_f64; 2];
        let (mut shown, mut lag, mut counted, mut first) = (0.0_f64, 0.0, 0, 0.0);
        let mut noise = 7u32;
        let mut rough = |size: f64| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            size * (1.0 + machine.jitter * (f64::from(noise >> 16) / 32768.0 - 1.0))
        };
        for frame in 0..frames {
            if done[0] > now {
                now = done[0];
                pacer.one_frame_left(now);
            }
            if machine.blocking {
                now = now.max(shown);
            }
            let begin = pacer.begin_at(now, now).max(now);
            pacer.began(begin);
            now = begin + rough(machine.cpu);
            pacer.submitted(begin, now);
            let took = rough(machine.gpu);
            let finished = now.max(done[1]) + took;
            pacer.gpu_took([took, 0.0]);
            done = [done[1], finished];
            shown = if machine.blocking {
                let beat = (finished / machine.refresh).ceil() * machine.refresh;
                beat.max(shown + machine.refresh)
            } else {
                finished
            };
            if frame == frames / 2 {
                first = shown;
            } else if frame > frames / 2 {
                lag += shown - begin;
                counted += 1;
            }
        }
        Outcome { fps: f64::from(counted) / (shown - first), lag: lag / f64::from(counted) }
    }

    fn off() -> Pacer {
        Pacer { mode: LowLag::Off, ..Pacer::default() }
    }

    fn machine(cpu: f64, gpu: f64, jitter: f64, hz: f64, blocking: bool) -> Machine {
        Machine { cpu, gpu, jitter, refresh: 1.0 / hz, blocking }
    }

    #[test]
    fn a_busy_card_gives_less_lag_at_the_same_rate() {
        let machine = machine(0.003, 0.012, 0.05, 60.0, false);
        let before = simulate(&machine, &mut off(), 2000);
        let after = simulate(&machine, &mut Pacer::default(), 2000);
        assert!(after.fps > before.fps * 0.985, "{} -> {} fps", before.fps, after.fps);
        assert!(after.lag < before.lag - 0.006, "{} -> {} s", before.lag, after.lag);
    }

    #[test]
    fn with_plain_vsync_the_mouse_is_read_just_before_the_picture() {
        let machine = machine(0.003, 0.004, 0.1, 60.0, true);
        let before = simulate(&machine, &mut off(), 2000);
        let after = simulate(&machine, &mut Pacer::default(), 2000);
        assert!((after.fps - 60.0).abs() < 0.5, "{} fps", after.fps);
        assert!(after.lag < before.lag - 0.006, "{} -> {} s", before.lag, after.lag);
    }

    #[test]
    fn waiting_for_the_card_stops_when_frames_get_too_long() {
        let mut latch = LatchWait::default();
        for _ in 0..100 {
            assert!(latch.worth_it());
            latch.waited(1.0 / 60.0, 1.0 / 60.0);
        }
        for _ in 0..40 {
            if latch.worth_it() {
                latch.waited(0.030, 1.0 / 60.0);
            }
        }
        assert!(!latch.worth_it());
    }

    #[test]
    fn frame_warp_reads_the_mouse_when_the_card_is_nearly_done() {
        for blocking in [false, true] {
            let mut pacer = Pacer { blocking, ..Pacer::default() };
            for _ in 0..30 {
                pacer.late_cpu.add(0.0004);
                pacer.gpu_took([0.006, 0.0005]);
            }
            pacer.last_acquired = 1.0;
            pacer.card_free_at = 1.009;
            let at = pacer.latch_at(1.003);
            let done = if blocking { 1.0 + 1.0 / 60.0 } else { 1.009 };
            assert!(at < done - 0.0012 && at > done - 0.0025, "{at} for {done}");
            pacer.mode = LowLag::Off;
            assert_eq!(pacer.latch_at(1.003), 1.003);
        }
    }

    #[test]
    fn a_slow_processor_is_never_held_back() {
        let machine = machine(0.014, 0.004, 0.1, 144.0, false);
        let before = simulate(&machine, &mut off(), 1000);
        let after = simulate(&machine, &mut Pacer::default(), 1000);
        assert!(after.fps > before.fps * 0.995, "{} -> {} fps", before.fps, after.fps);
    }

    #[test]
    fn wildly_uneven_frames_cost_hardly_any_rate() {
        for blocking in [false, true] {
            let machine = machine(0.005, 0.008, 0.8, 60.0, blocking);
            let before = simulate(&machine, &mut off(), 4000);
            let after = simulate(&machine, &mut Pacer::default(), 4000);
            assert!(after.fps > before.fps * 0.97, "{blocking}: {} -> {} fps", before.fps, after.fps);
        }
    }

    #[test]
    fn repeated_late_frames_widen_the_margin_and_then_switch_it_off() {
        let mut pacer = Pacer::default();
        let margin = pacer.margin;
        pacer.came_late(1.0);
        assert!(pacer.margin > margin);
        for _ in 0..6 {
            pacer.came_late(1.0);
        }
        assert!(pacer.off_until > 1.0);
        for _ in 0..50 {
            pacer.cpu.add(0.001);
            pacer.gpu.add(0.010);
        }
        pacer.card_free_at = 1.02;
        assert_eq!(pacer.begin_at(1.0, 1.0), 1.0);
        pacer.card_free_at = 10.02;
        assert!(pacer.begin_at(10.0, 10.0) > 10.01);
    }

    #[test]
    fn the_limit_holds_its_rate_even_with_low_lag_off() {
        let machine = machine(0.001, 0.001, 0.2, 144.0, false);
        let gap = limit_below(144.0);
        let result = simulate(&machine, &mut Pacer { limit: Some(gap), ..off() }, 1000);
        assert!((result.fps - 1.0 / gap).abs() < 1.0, "{}", result.fps);
        assert!(1.0 / gap < 144.0 && 1.0 / gap > 130.0);
    }

    #[test]
    fn present_modes_follow_what_the_card_offers() {
        use wgpu::PresentMode::{Fifo, Immediate, Mailbox};
        assert_eq!(present_mode(&[Fifo, Mailbox, Immediate], true), Mailbox);
        assert_eq!(present_mode(&[Fifo, Immediate], true), Fifo);
        assert_eq!(present_mode(&[Fifo, Mailbox, Immediate], false), Immediate);
        assert_eq!(present_mode(&[Fifo], false), Fifo);
    }

    #[test]
    fn the_frame_clock_hides_jitter_but_loses_no_time() {
        let mut clock = FrameClock::default();
        let (mut real, mut shown, mut roughest) = (0.0_f32, 0.0_f32, 0.0_f32);
        for i in 0..600 {
            let dt = match i % 40 {
                7 => 0.022,
                8 => 0.011,
                n => 0.0165 + if n % 2 == 0 { 0.001 } else { -0.001 },
            };
            let out = clock.step(dt);
            real += dt;
            shown += out;
            if i > 20 {
                roughest = roughest.max((out - 0.0165).abs());
            }
        }
        assert!((real - shown).abs() < 0.01, "{real} against {shown}");
        assert!(roughest < 0.0026, "{roughest}");
        // A real stall is passed on.
        assert!(clock.step(0.09) + clock.step(0.0165) > 0.08);
    }

    #[test]
    fn one_percent_low_is_the_mean_of_the_slowest_frames() {
        let mut stats = FrameStats::default();
        for i in 0..200 {
            let frame = if i % 100 == 0 { 0.050 } else { 0.010 };
            stats.add(FrameSample { frame, ..FrameSample::default() });
        }
        let report = stats.report(None, 0);
        assert!((report.low_fps - 20.0).abs() < 0.1 && report.fps > 90.0);
    }
}
