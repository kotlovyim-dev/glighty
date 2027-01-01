//! Measures frame times and input lag in a real window, with low lag off, on and boosted.
//!
//! `cargo run -p uc-render --example input_lag -- [seconds per setting] [WIDTHxHEIGHT] [step]`
//! With a step (0 to 12) it measures the guided prologue from there, in the settings people play with.
//! Run from the project root. The window stays behind all others, plays by itself without sound, and takes neither the
//! mouse nor the keyboard. "lag" is an estimate: from the last reading of the mouse to the end of
//! the work on the card, or to the next change of the picture with plain V-Sync. The time in the
//! mouse, the system and the monitor comes on top and is the same for every setting.

use std::path::Path;

use uc_narrative::DialogueBundle;
use uc_render::{LagTest, measure_input_lag};
use uc_world::WorldSpec;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let secs = std::env::args().nth(1).map_or(Ok(5.0), |arg| arg.parse())?;
    let size = std::env::args().nth(2).unwrap_or_else(|| "1920x1080".into());
    let (width, height) = size.split_once('x').ok_or("sizes look like 1920x1080")?;
    let size = [width.parse()?, height.parse()?];
    let step: Option<usize> = std::env::args().nth(3).map(|arg| arg.parse()).transpose()?;
    let level = if step.is_some() { "stage2_last_shift" } else { "stage2_edgewall_prologue" };
    let mut spec = WorldSpec::load_ron(Path::new(&format!("games/unquenched/worlds/{level}.ron")))?;
    spec.start_step = step.unwrap_or(0);
    let dialogue = DialogueBundle::load_for_prologue(Path::new(
        "games/unquenched/data/dialogue/prologue_edgewall.ron",
    ))?;
    let mut tests: Vec<LagTest> = [(true, false, false), (true, true, false), (true, false, true), (true, true, true)]
        .into_iter()
        .flat_map(|(vsync, plain_vsync, frame_warp)| {
            [0, 1, 2].map(|low_lag| LagTest { low_lag, vsync, plain_vsync, frame_warp })
        })
        .collect();
    if step.is_some() {
        tests = [(true, true), (false, true), (false, false)]
            .map(|(vsync, frame_warp)| LagTest { low_lag: 1, vsync, plain_vsync: false, frame_warp })
            .to_vec();
    }
    println!("warp vsync  low lag    fps  1% low  frame   cpu   gpu  wait   lag  late");
    for (test, r) in measure_input_lag(spec, dialogue, &tests, size, secs)? {
        println!(
            "{:<4} {:<6} {:<7} {:>6.1} {:>7.1} {:>6.2} {:>5.2} {:>5.2} {:>5.2} {:>5.2} {:>5}",
            if test.frame_warp { "on" } else { "off" },
            match (test.vsync, test.plain_vsync) {
                (true, true) => "plain",
                (true, false) => "on",
                _ => "off",
            },
            ["off", "on", "boost"][usize::from(test.low_lag.min(2))],
            r.fps,
            r.low_fps,
            r.frame_ms,
            r.cpu_ms,
            r.gpu_ms,
            r.wait_ms,
            r.lag_ms,
            r.late_frames
        );
    }
    Ok(())
}
