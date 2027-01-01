//! `uniquecore` CLI for validation, deterministic simulation, autonomous bot runs,
//! skill checks, glTF/GLB asset tools, pass benchmarking, headless offscreen PNG
//! capture, and interactive Stage 1 / Stage 2 Prologue play.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use uc_anim::{ProceduralMeshLibrary, inspect_glb, load_glb, write_glb};
use uc_core::{HeroBackground, RunSeed, WorldId};
use uc_narrative::DialogueBundle;
use uc_render::{
    HeadlessRenderer, PostEffectsState, QualityPreset, RenderFlags, run_interactive,
    run_interactive_prologue,
};
use uc_sim::{GuidedReport, Pace, run_guided_bot_from, run_prologue_bot, run_stage1_bot};
use uc_skills::{SkillBlueprint, validate_skill};
use uc_verify::run_deterministic_sim;
use uc_world::{WorldSpec, WorldValidator, instantiate_world};

#[derive(Parser)]
#[command(name = "uniquecore", about = "UniqueCore code-only 3D horror-RPG engine CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Validate a WorldSpec RON file (reachability, human/Stalker clearances, hiding spots, cameras).
    ValidateWorld { world: PathBuf },
    /// Generate a city world from its plan
    BuildCity {
        plan: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Run a headless deterministic simulation and output its final state hash.
    Sim {
        world: PathBuf,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 300)]
        ticks: u64,
    },
    /// Run the autonomous Stage 1 proving-ground bot and print a JSON BotReport.
    Bot {
        world: PathBuf,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 3600)]
        max_ticks: u64,
    },
    /// Run the autonomous Stage 2 Edgewall Prologue bot and print a JSON PrologueBotReport.
    PrologueBot {
        world: PathBuf,
        #[arg(long, default_value = "games/unquenched/data/dialogue/prologue_edgewall.ron")]
        dialogue: PathBuf,
        #[arg(long, default_value = "scavenger")]
        background: String,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 14_400)]
        max_ticks: u64,
    },
    /// Let a bot play the guided prologue and print the minutes per part (an estimate of a real player).
    StoryBot {
        world: PathBuf,
        #[arg(long, default_value = "games/unquenched/data/dialogue/prologue_edgewall.ron")]
        dialogue: PathBuf,
        /// Texts the bot "reads"; their length decides how long it takes.
        #[arg(long, default_value = "games/unquenched/locale/en.json")]
        locale: PathBuf,
        /// first-time, fast, skip or careless
        #[arg(long, default_value = "first-time")]
        pace: String,
        #[arg(long, default_value = "scavenger")]
        background: String,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        /// Begin at this story step (0 to 12).
        #[arg(long, default_value_t = 0)]
        step: usize,
        #[arg(long, default_value_t = 110_000)]
        max_ticks: u64,
    },
    /// Measure an 8-configuration A/B render pass benchmark matrix (software timings are flagged).
    Bench {
        world: PathBuf,
        #[arg(long)]
        camera: Option<String>,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 720)]
        height: u32,
        #[arg(long, default_value_t = 0.0)]
        contagion: f32,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Export all builtin procedural Style A meshes to glTF 2.0 `.glb` files.
    GenerateAssets {
        #[arg(long, default_value = "/tmp/uc_stage2_assets")]
        out: PathBuf,
    },
    /// Load and inspect a `.glb` asset for scale, normals, grounding, and Style A ember tags.
    ImportGlb {
        path: PathBuf,
        #[arg(long)]
        expected_height: Option<f32>,
    },
    /// Render pinned camera bookmarks offscreen in Style A (Ink & Ember) and emit metrics.json.
    RenderShots {
        world: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 720)]
        height: u32,
        #[arg(long, default_value = "high")]
        preset: String,
        #[arg(long, default_value_t = false)]
        no_outlines: bool,
        #[arg(long, default_value_t = false)]
        no_fog: bool,
        #[arg(long, default_value_t = false)]
        no_ssao: bool,
        #[arg(long, default_value_t = false)]
        no_volumetric: bool,
        #[arg(long, default_value_t = false)]
        with_hud: bool,
        #[arg(long, default_value_t = 0.0)]
        contagion: f32,
        #[arg(long, default_value_t = false)]
        reduced_flash: bool,
        #[arg(long, default_value_t = 1)]
        frames: u32,
    },
    /// Verify a RON list of SkillBlueprints against budget and flash-safety invariants.
    VerifySkills { skills: PathBuf },
    /// Open an interactive desktop window for playing Stage 1 or Stage 2 Prologue.
    Play {
        world: PathBuf,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = false)]
        prologue: bool,
        #[arg(long, default_value = "scavenger")]
        background: String,
        #[arg(long, default_value = "games/unquenched/data/dialogue/prologue_edgewall.ron")]
        dialogue: PathBuf,
        /// Draw the scene at most this often, for example 15 or 30, to see what Frame Warp (F9)
        /// does at low frame rates.
        #[arg(long, value_parser = clap::value_parser!(u32).range(10..=1000))]
        fps_limit: Option<u32>,
        /// Begin at this step of a guided prologue (0 to 12).
        #[arg(long, default_value_t = 0)]
        step: usize,
    },
}

fn parse_preset(name: &str) -> Result<QualityPreset, String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "low" => Ok(QualityPreset::Low),
        "medium" => Ok(QualityPreset::Medium),
        "high" => Ok(QualityPreset::High),
        other => Err(format!("unknown quality preset '{other}' (expected low|medium|high)")),
    }
}

fn parse_pace(name: &str) -> Result<Pace, String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "first-time" => Ok(Pace::FirstTime),
        "fast" => Ok(Pace::Fast),
        "skip" => Ok(Pace::Skipper),
        "careless" => Ok(Pace::Careless),
        other => Err(format!("unknown pace '{other}' (expected first-time|fast|skip|careless)")),
    }
}

fn print_story_report(r: &GuidedReport) {
    const PARTS: [(&str, &str); 8] = [
        ("A", "cafe and Rift"),
        ("B", "barricade"),
        ("C", "yard"),
        ("D", "house"),
        ("E", "laundry"),
        ("F", "trap"),
        ("G", "chase"),
        ("H", "checkpoint"),
    ];
    for (part, name) in PARTS {
        let minutes = r.part_minutes.get(part).copied().unwrap_or(0.0);
        let deaths = r.deaths.get(part).copied().unwrap_or(0);
        println!("{part}  {name:<14} {minutes:>5.1} min   deaths {deaths}");
    }
    println!(
        "total {:.1} min, {:.0} m walked, {} notes read, lowest health {:.0}%, longest stretch without a checkpoint {:.0} s",
        r.run.ticks as f32 / 3600.0,
        r.meters,
        r.notes_read,
        r.lowest_health * 100.0,
        r.longest_without_checkpoint_s
    );
    println!("This is a bot's estimate of a real player, not a measurement of one.");
}

fn parse_background(name: &str) -> Result<HeroBackground, String> {
    HeroBackground::from_id_str(name)
        .ok_or_else(|| format!("unknown background '{name}' (expected scavenger|medic|courier)"))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Commands::ValidateWorld { world } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            let report = WorldValidator::validate(&spec);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            if report.valid {
                Ok(())
            } else {
                Err(format!("world '{}' failed validation", spec.name))
            }
        }
        Commands::BuildCity { plan, out } => {
            let shown = plan.display().to_string().replace('\\', "/");
            let city = uc_world::city::CityPlan::load_ron(&plan).map_err(|e| e.to_string())?;
            let spec = uc_world::city::build_city(&city);
            let text = uc_world::city::world_to_ron(&spec, &shown).map_err(|e| e.to_string())?;
            std::fs::write(&out, text).map_err(|e| e.to_string())?;
            println!(
                "{}: {} boxes ({} solid), {} people, {} monsters",
                out.display(),
                spec.static_boxes.len(),
                spec.static_boxes.iter().filter(|b| b.collidable).count(),
                spec.npcs.len(),
                spec.monsters.len()
            );
            Ok(())
        }
        Commands::Sim { world, seed, ticks } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            let (hash, pos, stamina) = run_deterministic_sim(&spec, RunSeed(seed), ticks);
            let out = serde_json::json!({
                "world": spec.name,
                "seed": seed,
                "ticks": ticks,
                "state_hash": format!("{hash:016x}"),
                "player_pos": [pos.x, pos.y, pos.z],
                "stamina": stamina,
            });
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            Ok(())
        }
        Commands::Bot {
            world,
            seed,
            max_ticks,
        } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            let report = run_stage1_bot(&spec, RunSeed(seed), max_ticks);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            if report.victory {
                Ok(())
            } else {
                Err(format!(
                    "bot did not reach victory on '{}' (defeated={}, ticks={})",
                    spec.name, report.defeated, report.ticks
                ))
            }
        }
        Commands::PrologueBot {
            world,
            dialogue,
            background,
            seed,
            max_ticks,
        } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            let dlg = DialogueBundle::load_for_prologue(&dialogue).map_err(|e| e.to_string())?;
            let bg = parse_background(&background)?;
            let report = run_prologue_bot(&spec, &dlg, bg, RunSeed(seed), max_ticks);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            if report.victory && report.projected_to_trial {
                Ok(())
            } else {
                Err(format!(
                    "prologue bot did not project to Trial on '{}' (victory={}, defeated={}, beat={}, ticks={})",
                    spec.name, report.victory, report.defeated, report.final_beat, report.ticks
                ))
            }
        }
        Commands::StoryBot {
            world,
            dialogue,
            locale,
            pace,
            background,
            seed,
            step,
            max_ticks,
        } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            if spec.story.is_empty() {
                return Err(format!("'{}' has no guided story", spec.name));
            }
            let dlg = DialogueBundle::load_for_prologue(&dialogue).map_err(|e| e.to_string())?;
            let text = std::fs::read_to_string(&locale).map_err(|e| e.to_string())?;
            let text: std::collections::BTreeMap<String, String> =
                serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let words = |key: &str| text.get(key).map_or(0, |t| t.split_whitespace().count());
            let report = run_guided_bot_from(
                &spec,
                &dlg,
                parse_background(&background)?,
                RunSeed(seed),
                max_ticks,
                parse_pace(&pace)?,
                &words,
                step,
            );
            print_story_report(&report);
            if report.run.victory {
                Ok(())
            } else {
                let last = report.tasks.last().map_or("", |(name, _)| name.as_str());
                let tries = report.run.attempts;
                Err(format!("the bot did not finish ({tries} tries, last task {last})"))
            }
        }
        Commands::Bench {
            world,
            camera,
            width,
            height,
            contagion,
            out,
        } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            let cam = match camera {
                Some(name) => spec
                    .cameras
                    .iter()
                    .find(|c| c.name == name)
                    .ok_or_else(|| format!("camera '{name}' not found in '{}'", spec.name))?,
                None => spec
                    .cameras
                    .first()
                    .ok_or_else(|| format!("world '{}' has no cameras", spec.name))?,
            };
            let (ecs_world, _phys, _graph, _journal) = instantiate_world(&spec, WorldId(1));
            let mut renderer =
                HeadlessRenderer::new(width, height).map_err(|e| e.to_string())?;
            renderer.load_scenery(&spec);
            let entries = renderer
                .render_bench_matrix(&ecs_world, cam, contagion)
                .map_err(|e| e.to_string())?;
            let software = entries.first().is_some_and(|e| e.metrics.software_rendering);
            let payload = serde_json::json!({
                "world": spec.name,
                "camera": cam.name,
                "software_rendering": software,
                "note": if software {
                    "Lavapipe/CPU software rendering timings are for visual/pipeline checks only and NOT GTX 1660 Ti hardware benchmarks."
                } else {
                    "Hardware GPU timings captured."
                },
                "entries": entries,
            });
            let json = serde_json::to_string_pretty(&payload).unwrap();
            if let Some(path) = out {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::write(&path, &json).map_err(|e| e.to_string())?;
            }
            println!("{json}");
            Ok(())
        }
        Commands::GenerateAssets { out } => {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            let lib = ProceduralMeshLibrary::builtin();
            let mut summary = Vec::new();
            for (name, asset) in &lib {
                let glb_path = out.join(format!("{name}.glb"));
                write_glb(asset, &glb_path).map_err(|e| e.to_string())?;
                let report = inspect_glb(asset, None);
                summary.push(serde_json::json!({
                    "file": glb_path.display().to_string(),
                    "report": report,
                }));
            }
            let summary_path = out.join("assets_summary.json");
            let json = serde_json::to_string_pretty(&summary).unwrap();
            std::fs::write(&summary_path, &json).map_err(|e| e.to_string())?;
            println!("generated {} GLB assets in {}", lib.len(), out.display());
            Ok(())
        }
        Commands::ImportGlb {
            path,
            expected_height,
        } => {
            let asset = load_glb(&path).map_err(|e| e.to_string())?;
            let report = inspect_glb(&asset, expected_height);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            if report.issues.is_empty() && report.within_scale {
                Ok(())
            } else {
                Err(format!(
                    "GLB '{}' failed inspection (within_scale={}, issues={:?})",
                    path.display(),
                    report.within_scale,
                    report.issues
                ))
            }
        }
        Commands::RenderShots {
            world,
            out,
            width,
            height,
            preset,
            no_outlines,
            no_fog,
            no_ssao,
            no_volumetric,
            with_hud,
            contagion,
            reduced_flash,
            frames,
        } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            let (ecs_world, _phys, _graph, _journal) = instantiate_world(&spec, WorldId(1));
            let base_flags = parse_preset(&preset)?.to_flags();
            let flags = RenderFlags {
                outlines: base_flags.outlines && !no_outlines,
                cel_banding: base_flags.cel_banding,
                fog: base_flags.fog && !no_fog,
                volumetric_fog: base_flags.volumetric_fog && !no_volumetric,
                ssao: base_flags.ssao && !no_ssao,
                ember_accent: base_flags.ember_accent,
                contagion_fx: base_flags.contagion_fx,
                hud: with_hud,
                shadows: base_flags.shadows,
                particles: base_flags.particles,
                antialias: base_flags.antialias,
                frame_warp: base_flags.frame_warp,
                depth_of_field: base_flags.depth_of_field,
            };
            let post_fx = PostEffectsState {
                contagion_intensity: contagion.clamp(0.0, 1.0),
                time_secs: 0.75,
                reduced_flash,
            };
            let mut renderer =
                HeadlessRenderer::new(width, height).map_err(|e| e.to_string())?;
            renderer.load_scenery(&spec);
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;

            if frames > 1 {
                let start_cam = spec
                    .cameras
                    .first()
                    .ok_or_else(|| format!("world '{}' has no cameras", spec.name))?;
                let mut end_cam = start_cam.clone();
                end_cam.eye.x += 1.6;
                end_cam.target.x += 0.5;
                let metrics_list = renderer
                    .render_sequence(&ecs_world, start_cam, &end_cam, frames, flags, post_fx, &out)
                    .map_err(|e| e.to_string())?;
                println!(
                    "captured {} motion frames in {}",
                    metrics_list.len(),
                    out.display()
                );
                let metrics_path = out.join("metrics.json");
                std::fs::write(
                    &metrics_path,
                    serde_json::to_string_pretty(&metrics_list).unwrap(),
                )
                .map_err(|e| e.to_string())?;
                return Ok(());
            }

            let hud_state = if with_hud {
                Some(uc_ui::HudState {
                    contagion_intensity: contagion.clamp(0.0, 1.0),
                    rift_escalation: if !spec.rift_portals.is_empty() {
                        0.45
                    } else {
                        0.0
                    },
                    objective_key: Some("goal.s2.city_north".into()),
                    objective_bearing: Some([0.6, 184.0]),
                    ..Default::default()
                })
            } else {
                None
            };
            let mut all_metrics = Vec::new();
            for cam in &spec.cameras {
                let png_path = out.join(format!("{}.png", cam.name));
                let metrics = renderer
                    .render_to_png_with_state(
                        &ecs_world,
                        cam,
                        flags,
                        post_fx,
                        hud_state.as_ref(),
                        &png_path,
                    )
                    .map_err(|e| e.to_string())?;
                println!(
                    "captured {} ({}x{}, tris={}, draws={}, {:.2} ms, software={})",
                    png_path.display(),
                    metrics.width,
                    metrics.height,
                    metrics.triangles,
                    metrics.draw_calls,
                    metrics.total_frame_ms,
                    metrics.software_rendering
                );
                all_metrics.push(serde_json::json!({
                    "camera": cam.name,
                    "metrics": metrics,
                }));
            }
            let metrics_path = out.join("metrics.json");
            std::fs::write(
                &metrics_path,
                serde_json::to_string_pretty(&all_metrics).unwrap(),
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        }
        Commands::VerifySkills { skills } => {
            let raw = std::fs::read_to_string(&skills).map_err(|e| e.to_string())?;
            let list: Vec<SkillBlueprint> = ron::from_str(&raw).map_err(|e| e.to_string())?;
            let mut failed = Vec::new();
            for sk in &list {
                if let Err(errs) = validate_skill(sk) {
                    failed.push(format!("{}: {:?}", sk.id.0, errs));
                }
            }
            if failed.is_empty() {
                println!("ok: {} skills validated", list.len());
                Ok(())
            } else {
                Err(format!("skill validation failed:\n{}", failed.join("\n")))
            }
        }
        Commands::Play {
            world,
            seed,
            prologue,
            background,
            dialogue,
            fps_limit,
            step,
        } => {
            let mut spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            spec.start_step = step;
            if prologue {
                let dlg = DialogueBundle::load_for_prologue(&dialogue).map_err(|e| e.to_string())?;
                let bg = parse_background(&background)?;
                run_interactive_prologue(spec, dlg, bg, seed, fps_limit).map_err(|e| e.to_string())
            } else {
                run_interactive(spec, seed, fps_limit).map_err(|e| e.to_string())
            }
        }
    }
}

