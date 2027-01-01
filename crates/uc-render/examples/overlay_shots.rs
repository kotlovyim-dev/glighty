//! Renders every overlay state to PNG so text, layout and glyphs can be checked without a window.
//!
//! `cargo run -p uc-render --example overlay_shots -- <out-dir> [WIDTHxHEIGHT ...]`
//! Run from the project root. Sizes default to 960x540 and 1920x1080. Set `UC_SHOTS` to part of a
//! name to render only the states that match.

use std::path::{Path, PathBuf};

use uc_core::{AlertState, GameOutcome, ItemKind, Locale, WorldId};
use uc_render::{
    FrameReport, HeadlessRenderer, LiveInfo, MenuSettings, OverlayScreen, PostEffectsState, RenderFlags,
};
use uc_ui::{HudState, NoteCard, TutorialCard};
use uc_world::{WorldSpec, instantiate_world};

fn keys(list: &[&str]) -> Vec<String> {
    list.iter().map(|k| (*k).to_owned()).collect()
}

/// The longest line in the game with four of the longest replies.
fn long_dialogue(hud: HudState) -> HudState {
    HudState {
        objective_key: Some("goal.s2.medic".into()),
        last_toast_key: Some("toast.contagion_names".into()),
        toast_seq: 1,
        contagion_intensity: 0.5,
        rift_escalation: 0.8,
        dialogue_active: true,
        dialogue_speaker_key: Some("npc.quarantine_medic.name".into()),
        dialogue_text_key: Some("dlg.medic.reply_collapse".into()),
        dialogue_option_keys: keys(&[
            "dlg.tailor.opt_scavenger_salvage",
            "dlg.tailor.opt_courier_corners",
            "dlg.medic.opt_medic_consult",
            "dlg.watchman.opt_wall_hums",
        ]),
        ..hud
    }
}

/// The longest goal, inspection text and prompt together with a full notebook page.
fn long_hud(hud: HudState) -> HudState {
    HudState {
        objective_key: Some("goal.s2.threshold".into()),
        context_prompt_key: Some("prompt.ambush".into()),
        last_toast_key: Some("inspect.tent_list".into()),
        toast_seq: 1,
        contagion_intensity: 0.5,
        rift_escalation: 0.8,
        alert_state: AlertState::Searching,
        notebook_title_key: Some("notebook.stalker.name".into()),
        notebook_line_keys: keys(&[
            "notebook.stalker.senses",
            "notebook.stalker.habits",
            "notebook.stalker.weakness",
        ]),
        observe_progress: 1.0,
        ..hud
    }
}

/// A sample lesson. The texts stand in for `tut.*` keys, which belong to the simulation.
fn lesson(title: &str, body: &str, caps: &[&str], progress: f32) -> Option<TutorialCard> {
    Some(TutorialCard {
        id: title.into(),
        title_key: title.into(),
        body_key: body.into(),
        key_cap_keys: keys(caps),
        progress,
    })
}

/// Cinematic moments and tutorial cards of the café opening.
fn opening(uk: HudState, en: HudState) -> Vec<(&'static str, usize, OverlayScreen, HudState)> {
    let game = OverlayScreen::Playing;
    let day = |hud: HudState| HudState { daylight: 1.0, ..hud };
    let talk = keys(&[
        "dlg.tailor.opt_scavenger_salvage",
        "dlg.tailor.opt_courier_corners",
        "dlg.medic.opt_medic_consult",
        "dlg.watchman.opt_wall_hums",
    ]);
    vec![
        (
            "scene_uk",
            0,
            game,
            HudState {
                letterbox: 1.0,
                subtitle_key: Some("inspect.tent_list".into()),
                skip_progress: 0.65,
                objective_key: Some("goal.s2.market".into()),
                ..day(uk.clone())
            },
        ),
        (
            "scene_long_en",
            1,
            game,
            HudState {
                letterbox: 1.0,
                subtitle_key: Some("dlg.medic.reply_collapse".into()),
                ..en.clone()
            },
        ),
        (
            "scene_bars_half_en",
            1,
            game,
            HudState {
                letterbox: 0.5,
                subtitle_key: Some("toast.threshold_step".into()),
                objective_key: Some("goal.s2.siren".into()),
                ..en.clone()
            },
        ),
        (
            "lesson_look_uk",
            0,
            game,
            HudState {
                objective_key: Some("goal.s2.market".into()),
                objective_bearing: Some([0.4, 12.0]),
                tutorial: lesson("Роззирнися", "Води мишею, щоб озирнутися довкола.", &["key.mouse_move"], 0.4),
                ..day(uk.clone())
            },
        ),
        (
            "lesson_walk_en",
            0,
            game,
            HudState {
                objective_key: Some("goal.s2.market".into()),
                objective_bearing: Some([-2.0, 24.0]),
                context_prompt_key: Some("prompt.talk_npc".into()),
                tutorial: lesson("Stretch your legs", "Walk to the terrace. The mark under the goal shows the way.", &["key.w", "key.a", "key.s", "key.d"], 0.7),
                ..day(en.clone())
            },
        ),
        (
            "lesson_strike_uk",
            0,
            game,
            HudState {
                tutorial: lesson("Бий мітлою", "Підійди ближче й удар, поки воно тебе не бачить.", &["key.mouse_left", "key.space"], 0.0),
                alert_state: AlertState::Suspicious,
                stamina_ratio: 0.7,
                ..day(uk.clone())
            },
        ),
        (
            "lesson_run_uk",
            1,
            game,
            HudState {
                objective_key: Some("goal.s2.run".into()),
                objective_bearing: Some([0.1, 31.0]),
                alert_state: AlertState::Chasing,
                health_ratio: 0.8,
                stamina_ratio: 0.9,
                hidden_factor: 0.1,
                time_scale: 0.3,
                tutorial: lesson("Біжи!", "Тримай і біжи до задніх дверей кав'ярні.", &["key.shift", "key.w"], 0.25),
                ..uk.clone()
            },
        ),
        (
            "lesson_hide_en",
            1,
            game,
            HudState {
                alert_state: AlertState::Searching,
                hidden_factor: 0.7,
                stamina_ratio: 0.5,
                time_scale: 0.5,
                tutorial: lesson("Get low, go dark", "Crouch in the shadow and put out the lantern.", &["key.ctrl", "key.l"], 0.5),
                ..en.clone()
            },
        ),
        (
            "lesson_done_uk",
            1,
            game,
            HudState {
                stamina_ratio: 0.5,
                tutorial: lesson("Кинь дзвоник", "Вони побіжать на звук. Іди в інший бік.", &["key.f"], 1.0),
                ..uk.clone()
            },
        ),
        (
            "lesson_reply_uk",
            2,
            game,
            HudState {
                dialogue_active: true,
                dialogue_speaker_key: Some("npc.quarantine_medic.name".into()),
                dialogue_text_key: Some("dlg.medic.reply_collapse".into()),
                dialogue_option_keys: talk.clone(),
                tutorial: lesson("Відповідай", "Обери відповідь цифрою.", &["key.1_4"], 0.0),
                ..day(uk)
            },
        ),
        (
            "lesson_reply_done_en",
            2,
            game,
            HudState {
                dialogue_active: true,
                dialogue_speaker_key: Some("npc.quarantine_medic.name".into()),
                dialogue_text_key: Some("dlg.medic.reply_collapse".into()),
                dialogue_option_keys: talk,
                tutorial: lesson("Answer", "Pick a reply with a number key.", &["key.1", "key.2", "key.3", "key.4"], 1.0),
                ..day(en)
            },
        ),
    ]
}

/// Notes, things carried, hints and the sprint. The note's text only stands in for the real one.
fn corridor(uk: HudState, en: HudState) -> Vec<(&'static str, usize, OverlayScreen, HudState)> {
    let game = OverlayScreen::Playing;
    let note = |title: &str, body: &[&str]| {
        Some(NoteCard { title_key: title.into(), body_keys: keys(body) })
    };
    let all = vec![
        (ItemKind::Key, 1),
        (ItemKind::Fuse, 1),
        (ItemKind::OilCan, 1),
        (ItemKind::Cloth, 2),
        (ItemKind::Bell, 3),
        (ItemKind::Bandage, 1),
    ];
    let options = keys(&[
        "dlg.tailor.opt_scavenger_salvage",
        "dlg.medic.opt_medic_consult",
        "dlg.watchman.opt_wall_hums",
    ]);
    vec![
        (
            "note_uk",
            1,
            game,
            HudState {
                note: note(
                    "Записка на холодильнику",
                    &[
                        "Ганно, ключ від пральні в синій чашці. Не віддавай його дядькові з третього, він знову загубить.",
                        "Якщо вимкнуть світло, запобіжник лежить за лічильником. Нижній, не верхній!",
                        "Вечеря в духовці. Буду пізно.",
                    ],
                ),
                ..uk.clone()
            },
        ),
        (
            "note_long_en",
            1,
            game,
            HudState {
                note: note("Shift log", &["dlg.medic.reply_collapse"; 7]),
                ..en.clone()
            },
        ),
        (
            "items_uk",
            1,
            game,
            HudState {
                objective_key: Some("goal.s2.market".into()),
                hint_key: Some("ui.death.hint_bell".into()),
                items: all.clone(),
                remnants_collected: 2,
                ..uk.clone()
            },
        ),
        (
            "items_en",
            1,
            game,
            HudState {
                objective_key: Some("goal.s2.medic".into()),
                hint_key: Some("ui.death.hint_observe".into()),
                context_prompt_key: Some("prompt.ambush".into()),
                items: all[..2].to_vec(),
                ..en.clone()
            },
        ),
        (
            "sprint_debug_uk",
            0,
            game,
            HudState { stamina_ratio: 0.6, hidden_factor: 0.1, ..uk.clone() },
        ),
        (
            "choice_hover_uk",
            0,
            game,
            HudState {
                dialogue_active: true,
                dialogue_speaker_key: Some("npc.watchman.name".into()),
                dialogue_text_key: Some("dlg.watchman.greeting".into()),
                dialogue_option_keys: options,
                daylight: 1.0,
                ..uk
            },
        ),
    ]
}

/// What a running window would add to some of the states.
fn live(name: &str, width: u32, height: u32) -> LiveInfo {
    match name {
        "sprint_debug_uk" => LiveInfo {
            rush: 1.0,
            report: Some(FrameReport {
                fps: 141.0,
                frame_ms: 7.1,
                low_fps: 118.0,
                cpu_ms: 2.3,
                gpu_ms: 6.4,
                wait_ms: 3.9,
                lag_ms: 9.8,
                late_frames: 12,
            }),
            ..LiveInfo::default()
        },
        "choice_hover_uk" => LiveInfo {
            cursor: Some([width as f32 * 0.5, height as f32 * 0.86]),
            ..LiveInfo::default()
        },
        _ => LiveInfo::default(),
    }
}

fn shots() -> Vec<(&'static str, usize, OverlayScreen, HudState)> {
    let start = |level_title_key| OverlayScreen::Start { level_title_key };
    let game = OverlayScreen::Playing;
    let uk = || HudState { locale: Locale::Uk, ..HudState::default() };
    let en = HudState::default;
    let mut shots = vec![
        ("start_uk", 0, start("ui.level.prologue"), uk()),
        ("start_en", 0, start("ui.level.proving_ground"), en()),
        (
            "pause_uk",
            1,
            OverlayScreen::Paused { selected: 5, settings: MenuSettings::default() },
            HudState { objective_key: Some("prompt.enter_quarantine".into()), ..uk() },
        ),
        (
            "pause_en",
            1,
            OverlayScreen::Paused {
                selected: 0,
                settings: MenuSettings { effects_volume: 3, quality: None, ..MenuSettings::default() },
            },
            en(),
        ),
        (
            "play_calm_uk",
            0,
            game,
            HudState {
                objective_key: Some("prompt.enter_quarantine".into()),
                context_prompt_key: Some("prompt.talk_npc".into()),
                beat_label_key: Some("beat.ordinary_day".into()),
                last_toast_key: Some("toast.radio_lullaby".into()),
                toast_seq: 1,
                ..uk()
            },
        ),
        (
            "play_chase_uk",
            1,
            game,
            HudState {
                objective_key: Some("dlg.watchman.reply_siren".into()),
                context_prompt_key: Some("prompt.observe".into()),
                alert_state: AlertState::Chasing,
                health_ratio: 0.25,
                stamina_ratio: 0.55,
                hidden_factor: 0.1,
                lantern_lit: false,
                bells_remaining: 0,
                contagion_intensity: 0.72,
                rift_escalation: 0.45,
                cores_absorbed: 1,
                remnants_collected: 2,
                observed_kinds: 1,
                last_toast_key: Some("toast.barricade_smashed".into()),
                ..uk()
            },
        ),
        (
            "notebook_uk",
            2,
            game,
            HudState {
                notebook_title_key: Some("notebook.stalker.name".into()),
                notebook_line_keys: keys(&["notebook.stalker.senses", "notebook.stalker.habits"]),
                observe_progress: 0.66,
                alert_state: AlertState::Suspicious,
                hidden_factor: 0.8,
                stamina_ratio: 0.8,
                ..uk()
            },
        ),
        (
            "notebook_en",
            2,
            game,
            HudState {
                notebook_title_key: Some("notebook.drone.name".into()),
                notebook_line_keys: keys(&[
                    "notebook.drone.senses",
                    "notebook.drone.habits",
                    "notebook.drone.weakness",
                ]),
                observe_progress: 1.0,
                alert_state: AlertState::Searching,
                ..en()
            },
        ),
        (
            "dialogue_uk",
            0,
            game,
            HudState {
                objective_key: Some("prompt.talk_npc".into()),
                dialogue_active: true,
                dialogue_speaker_key: Some("npc.watchman.name".into()),
                dialogue_text_key: Some("dlg.watchman.greeting".into()),
                dialogue_option_keys: keys(&[
                    "dlg.watchman.opt_scavenger",
                    "dlg.watchman.opt_medic",
                    "dlg.watchman.opt_courier",
                    "dlg.watchman.opt_default",
                ]),
                ..uk()
            },
        ),
        (
            "dialogue_en",
            2,
            game,
            HudState {
                alert_state: AlertState::Staggered,
                dialogue_active: true,
                dialogue_speaker_key: Some("npc.quarantine_medic.name".into()),
                dialogue_text_key: Some("dlg.medic.reply_collapse".into()),
                dialogue_option_keys: keys(&["dlg.medic.opt_steady"]),
                ..en()
            },
        ),
        ("death_uk", 1, game, HudState { outcome: GameOutcome::Defeated, health_ratio: 0.0, ..uk() }),
        ("death_en", 1, game, HudState { outcome: GameOutcome::Defeated, health_ratio: 0.0, ..en() }),
        ("victory_uk", 0, game, HudState { outcome: GameOutcome::Victory, ..uk() }),
        (
            "prologue_death_uk",
            1,
            OverlayScreen::PrologueOutcome { from_alley: true },
            HudState { outcome: GameOutcome::Defeated, health_ratio: 0.0, ..uk() },
        ),
        (
            "prologue_death_en",
            1,
            OverlayScreen::PrologueOutcome { from_alley: true },
            HudState { outcome: GameOutcome::Defeated, health_ratio: 0.0, ..en() },
        ),
        (
            "prologue_victory_uk",
            0,
            OverlayScreen::PrologueOutcome { from_alley: false },
            HudState { outcome: GameOutcome::Victory, ..uk() },
        ),
        (
            "prologue_victory_en",
            0,
            OverlayScreen::PrologueOutcome { from_alley: false },
            HudState { outcome: GameOutcome::Victory, ..en() },
        ),
        ("long_reply_uk", 2, game, long_dialogue(uk())),
        ("long_reply_en", 2, game, long_dialogue(en())),
        ("long_hud_uk", 1, game, long_hud(uk())),
        ("long_hud_en", 1, game, long_hud(en())),
    ];
    shots.extend(opening(uk(), en()));
    shots.extend(corridor(uk(), en()));
    shots
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().ok_or("usage: overlay_shots <out-dir> [WIDTHxHEIGHT ...]")?);
    let mut sizes = Vec::new();
    for arg in args {
        let (w, h) = arg.split_once('x').ok_or("sizes look like 1920x1080")?;
        sizes.push((w.parse()?, h.parse()?));
    }
    if sizes.is_empty() {
        sizes = vec![(960, 540), (1920, 1080)];
    }

    let spec = WorldSpec::load_ron(Path::new(
        "games/unquenched/worlds/stage2_edgewall_prologue.ron",
    ))?;
    let (world, _physics, _graph, _journal) = instantiate_world(&spec, WorldId(1));
    for (width, height) in sizes {
        let mut renderer = HeadlessRenderer::new(width, height)?;
        renderer.load_scenery(&spec);
        let wanted = std::env::var("UC_SHOTS").unwrap_or_default();
        for (name, camera, screen, hud) in shots() {
            if !name.contains(&wanted) {
                continue;
            }
            let path = out.join(format!("{name}_{width}x{height}.png"));
            let camera = &spec.cameras[camera.min(spec.cameras.len() - 1)];
            let post = PostEffectsState {
                contagion_intensity: hud.contagion_intensity,
                ..PostEffectsState::default()
            };
            renderer.live = live(name, width, height);
            renderer.render_screen_to_png(
                &world,
                camera,
                RenderFlags::default(),
                post,
                &hud,
                &screen,
                &path,
            )?;
            println!("{}", path.display());
        }
        let missing = renderer.missing_overlay_glyphs();
        if !missing.is_empty() {
            return Err(format!("no font could draw: {missing}").into());
        }
    }
    Ok(())
}
