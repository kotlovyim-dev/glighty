//! Films the prologue as the bot plays it: every cinematic shot, and every task a moment after it
//! starts. `cargo run -p uc-render --example story_film -- <out_dir> [skip-to-seconds] [level]`
use std::collections::BTreeMap;
use std::path::Path;

use uc_core::{HeroBackground, RunSeed, Vec3};
use uc_render::{HeadlessRenderer, OverlayScreen, PostEffectsState, RenderFlags};
use uc_sim::{Pace, PrologueSession, run_guided_bot_watched};
use uc_world::CameraBookmark;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).cloned().unwrap_or_else(|| "story_film".into());
    let spec = uc_world::WorldSpec::load_ron(Path::new("games/unquenched/worlds/stage2_last_shift.ron")).unwrap();
    let dialogue = uc_narrative::DialogueBundle::load_for_prologue(Path::new(
        "games/unquenched/data/dialogue/prologue_edgewall.ron",
    ))
    .unwrap();
    let text = uc_ui::LocaleCatalog::load_from_dir(Path::new("games/unquenched/locale")).unwrap();
    let words = |key: &str| text.tr(uc_core::Locale::En, key).split_whitespace().count();
    let mut renderer = HeadlessRenderer::new(960, 540).unwrap();
    renderer.load_builtin_meshes();
    renderer.load_scenery(&spec);

    let (mut tick, mut last, mut due) = (0u32, String::new(), BTreeMap::<u32, String>::new());
    let mut n = 0;
    let mut watch = |s: &PrologueSession| {
        tick += 1;
        let shot = s.cinematic_shot();
        let now = match (&shot, s.story_position()) {
            (Some(shot), _) => format!("shot{}", shot.shot),
            (None, Some((step, task))) => format!("{step}_{task}"),
            _ => return,
        };
        if now != last {
            due.insert(tick + if now == "shot402" { 170 } else if shot.is_some() { 50 } else { 100 }, now.clone());
            last = now;
        }
        let Some(name) = due.remove(&tick) else { return };
        let player = &s.base.world.players[&s.player_id()];
        let feet = s.player_pos();
        let camera = match shot {
            Some(c) => CameraBookmark { name: name.clone(), eye: c.eye, target: c.target, fov_y_deg: c.fov_y_deg },
            None => {
                let ahead = Vec3::new(-player.yaw.sin(), 0.0, -player.yaw.cos());
                let side = Vec3::new(-ahead.z, 0.0, ahead.x);
                CameraBookmark {
                    name: name.clone(),
                    eye: feet + Vec3::Y * 1.75 - ahead * 1.9 + side * 0.35,
                    target: feet + Vec3::Y * 1.35 + ahead * 3.0,
                    fov_y_deg: 62.0,
                }
            }
        };
        let fx = PostEffectsState {
            contagion_intensity: s.base.hud.contagion_intensity,
            time_secs: tick as f32 / 60.0,
            reduced_flash: false,
        };
        let path = Path::new(&out).join(format!("{n:03}_{}.png", name.replace([':', '/'], "-")));
        n += 1;
        renderer
            .render_screen_to_png(&s.base.world, &camera, RenderFlags::default(), fx, &s.base.hud, &OverlayScreen::Playing, &path)
            .unwrap();
    };
    let report = run_guided_bot_watched(
        &spec,
        &dialogue,
        HeroBackground::Scavenger,
        RunSeed(42),
        110_000,
        Pace::FirstTime,
        &words,
        0,
        &mut watch,
    );
    println!("win {} in {} tries, {:.1} min, {n} pictures", report.run.victory, report.run.attempts, report.run.ticks as f32 / 3600.0);
}
