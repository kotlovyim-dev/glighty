//! `uniquecore` CLI for validation, deterministic simulation, autonomous bot runs,
//! skill checks, headless offscreen PNG capture, and interactive Stage 1 play.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use uc_core::{RunSeed, WorldId};
use uc_render::{HeadlessRenderer, RenderFlags, run_interactive};
use uc_sim::run_stage1_bot;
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
    /// Render pinned camera bookmarks offscreen in Style A (Ink & Ember) and emit metrics.json.
    RenderShots {
        world: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 720)]
        height: u32,
        #[arg(long, default_value_t = false)]
        no_outlines: bool,
        #[arg(long, default_value_t = false)]
        no_fog: bool,
        #[arg(long, default_value_t = false)]
        with_hud: bool,
    },
    /// Verify a RON list of SkillBlueprints against budget and flash-safety invariants.
    VerifySkills { skills: PathBuf },
    /// Open an interactive desktop window for playing a WorldSpec (Stage 1 session).
    Play {
        world: PathBuf,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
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
        Commands::RenderShots {
            world,
            out,
            width,
            height,
            no_outlines,
            no_fog,
            with_hud,
        } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            let (ecs_world, _phys, _graph, _journal) = instantiate_world(&spec, WorldId(1));
            let flags = RenderFlags {
                outlines: !no_outlines,
                cel_banding: true,
                fog: !no_fog,
                ember_accent: true,
                hud: with_hud,
            };
            let mut renderer =
                HeadlessRenderer::new(width, height).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;

            let mut all_metrics = Vec::new();
            for cam in &spec.cameras {
                let png_path = out.join(format!("{}.png", cam.name));
                let metrics = renderer
                    .render_to_png(&ecs_world, cam, flags, &png_path)
                    .map_err(|e| e.to_string())?;
                println!(
                    "captured {} ({}x{}, {:.2} ms, software={})",
                    png_path.display(),
                    metrics.width,
                    metrics.height,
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
        Commands::Play { world, seed } => {
            let spec = WorldSpec::load_ron(&world).map_err(|e| e.to_string())?;
            run_interactive(spec, seed).map_err(|e| e.to_string())
        }
    }
}
