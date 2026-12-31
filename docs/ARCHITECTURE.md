# UniqueCore Architecture Specification

**UniqueCore** is a code-only, deterministic 3D horror-RPG engine written in Rust (Edition 2024) for *The Unquenched / «Незгаслі»* and LLM-assisted development inside `kotlovyim-dev/glighty`.

## 1. Design Principles

1. **Code-Only & Plain-Text Data**: Worlds, realm links, destructibles, skills, localization (`en` primary/fallback, `uk` secondary), and Trial packages are typed Rust structs serialized as RON or JSON. No opaque binary scene files or mandatory GUI editor.
2. **Deterministic 60 Hz Core**: Simulation (`FIXED_DT = 1/60 s`) is decoupled from rendering and windowing, enabling fast headless bot runs and bit-exact replays verified via `World::state_hash()`.
3. **Explicit Capabilities (Inspired by Blood)**: Systems depend on explicit service traits (`ClockService`, `RngService`, future `WorldStore`/`NavQuery`/`AudioSink`/`VfxSink`) rather than hidden globals.
4. **Headless GPU Verification**: `wgpu` renders offscreen via Vulkan/DX12 (falling back to Lavapipe CPU Vulkan in CI/VMs) so agents capture pinned-camera PNGs and inspect layout, style, and shader outputs automatically.
5. **GTX 1660 Ti Primary / Iris Xe Low**: Target 1080p @ 60 FPS with ≤ 11–12 ms frame cost on GTX 1660 Ti (6 GB VRAM), keeping every expensive pass behind a toggle flag and supporting a Low preset for Intel Iris Xe.

## 2. Engine Kernel (Phase 0 Implemented)

- **`uc-core`**: Re-exports `glam` types; defines generational `EntityId { world, index, generation }`, `WorldId`, `ZoneId`, `SkillId`, `FactKey`, `RunSeed`, `FixedClock`, `DeterministicRng` (`ChaCha8Rng` with substream derivation), capability traits, `SimEvent` bus, *Unquenched* scales (`RiftCategory`, `MonsterIntel`, `HumanRank`, `GiftTier`, `KillMethod`, `PlaystyleAxis`, `WalkthroughProfile`, `Locale`), and `RemnantRoll`.
- **`uc-ecs`**: Zero-unsafe generational `World` backed by `BTreeMap` for deterministic iteration order. Stores `Transform3D`, `Velocity`, `PlayerState`, `PrimitiveMesh`, `SurfaceStyle`, `HidingSpot`, and `NameTag`. Includes `InputFrame`, `ReplayLog`, and FNV-1a `state_hash()`.
- **`uc-physics`**: `PhysicsBackend` trait + `RapierPhysics` (`rapier3d`) implementation. Includes swept kinematic character capsule (`1.8 m` standing / `1.1 m` crouch, `0.32 m` radius) with acceleration/deceleration weight, sprint stamina drain/regen, raycast queries, and `SpringCamera` over-the-shoulder arm with wall pull-in.
- **`uc-render`**: `wgpu` single-pass MRT **Ink & Ember (Style A)** pipeline (`lit_color: Rgba16Float`, `normal_depth_mat: Rgba16Float`, `depth: Depth32Float`) followed by a fullscreen edge-detection outline + fog + selective ember glow + tonemap pass. Supports `HeadlessRenderer` (PNG readback with 256-byte row alignment stripping) and `InteractiveApp` (`winit` window with F1/F2/F3 pass toggles).

## 3. The 5 Core UniqueCore Pillars

### Pillar 1 — World Creation (`uc-world`)
- Declarative `WorldSpec` combining a macro `ZoneGraph` (zones, danger tiers, connectors, reachability) and parametric geometry/props/lights/hiding spots/camera bookmarks.
- `WorldValidator` enforces `1.8 m` human scale (connector height ≥ `1.85 m`, width ≥ `0.75 m`, warning if Stalker zone connector height < `3.1 m`), BFS reachability from spawn zone to `objective_zone`, valid hiding spot zone containment, and camera bookmarks.
- Phase 1–3 additions: modular Sculta `.glb` `KitAssembler`, multi-agent tiled navmesh baking, tactical cover scoring, acoustic doorway attenuation, and diegetic danger signifier scattering.

### Pillar 2 — Connection Between Worlds (`uc-realm`)
- `RealmRegistry` hosts multiple concurrent `RealmInstance`s with lifecycle states (`Active`, `BackgroundLowHz`, `FrozenSnapshot`).
- Typed `WorldLink` variants:
  - `RiftPortal`: Live Reality ↔ Abyss tear with escalation timer tied to a `Heart of the Rift`.
  - `TrialLink`: Suspends Reality and projects consciousness into an isolated Trial package (`trials/<id>/`) carrying a persistent `SoulBridge` (`facts`, `death_cracks`, `cores_absorbed`, `profile`, `active_skills`).
  - `CanonOverlayLink`: Read-only historical echo replay synchronized to spatial triggers.
  - `SeamGate`: Persistent bidirectional transfer between Reality and Abyss fortresses (`The Lighthouse`, `The Ribcage`).
- `snapshot_to_abyss` clones a Reality world **and its `DestructionJournal` scars** into a new Abyss realm while preserving the source.

### Pillar 3 — Destructions (`uc-destruct`)
- `MaterialClass` (`Wood`, `BrittleStone`, `RustedIron`, `Chain`, `RopeAnchor`, `OilBarrel`) and `DestructibleSpec` (`structural_hp`, `impulse_threshold`, `flammability`).
- Load-bearing `SupportGraph` models directional dependencies (`supporter -> supported`). Damaging or severing a node triggers deterministic BFS collapse cascades emitting `CollapseEvent` tagged with `CausalSource` (`PlayerTrap`, `Fire`, `MonsterSmash`, `Gravity`) — cycle-safe.
- Serializable `DestructionJournal` persists destroyed states across save/load, realm transfers, and Abyssal zone snapshots.
- Phase 1–2 additions: offline Voronoi pre-fracture (`uc-cli fracture`), pooled debris bodies (capped at 64 active, sleep/demote to static rubble), and async dirty-tile Recast carving.

### Pillar 4 — Unique Skills Creation (`uc-skills`)
- Unified `SkillBlueprint` model for Gifts, Prices (Flaws), and synthesized Hybrids:
  - Metadata & rank/tier scaling (`HumanRank`, `GiftTier`, stamina cost, cooldown).
  - Trigger hooks (`ActiveCast`, `OnLethalHit`, `OnDialogueFilter`, `OnFearHeartbeat`, `OnLightExposure`, `OnSightCheck`).
  - Composable `SkillOp` atoms (`EraseMemory`, `SpawnTetherWeb`, `IssueCommand`, `EmitRadiance`, `InterceptDeath`, `IgniteSurface`, `SeverSupport`, `EmitDecoySound`, and `Flaw*` interceptors).
  - 5-beat `BeatTimeline` (`charge -> build -> whiteout -> burst -> aftermath`) ensuring frame-locked VFX/feel/audio from a single `SkillBeatFired(power)` event, plus photosensitivity (< 3 full-screen flashes/sec) and particle pool (≤ 256) validation.
- `SkillForge::synthesize(profile, tier, death_cracks)` deterministically creates unique hybrid Gifts by combining a player's top-2 `PlaystyleAxis` affinities with Crack-scaled mutations.

### Pillar 5 — Unique Walkthroughs (`uc-director`, `uc-canon`, `uc-verdict`, `uc-loot`)
- **Exact `RemnantRoll` math** (locked in `uc-core` Phase 0):
  - `power = 10 × P × (1 + 0.15 × (I - 1))`
  - Trait slots by Intelligence: `I–II → 0`, `III–IV → 1`, `V–VI → 2`, `VII → 3` (1 unique)
  - Drop chance: `20% + 5% × I + 5% × consecutive_misses` (`100%` for Heart of the Rift)
  - Kill method determines affix (`Fire`, `FallOrCrush`, `Unseen`, `TrapCombo`, `Gift`).
- Planned Phase 3–4 crates: `uc-narrative` (`Facts`, `Canon`, `Divergence 0–60`, `Feat 0–40`, `en`/`uk` dialogue), `uc-director` (seeded micro-layout & patrol variance), and `uc-ai` (sight/hearing/scent senses, Tier I–VII AI, Notebook observation).

## 4. Ink & Ember (Style A) Rendering Pipeline

1. **Single-Pass MRT Geometry Pass**:
   - Attachment 0 (`lit_color`, `Rgba16Float`): Cel-banded monochrome greyscale lighting from moon/key directional light + dynamic point lights (lantern/Rift), preserving HDR ember orange strictly where `ember_intensity > 0`.
   - Attachment 1 (`normal_depth_mat`, `Rgba16Float`): View-space normal XYZ + material ID in W.
   - Depth (`Depth32Float`).
2. **Fullscreen Ink Post-Pass**:
   - Roberts-Cross / Sobel edge detection across view-normals and linearized depth, modulated by subtle procedural brush noise and distance attenuation for graphic-novel outlines.
   - Toggleable atmospheric distance/height fog and selective ember bloom/glow.
   - Exposure + filmic/neutral tonemapping to `Rgba8UnormSrgb`.

## 5. Audio & Verification

- **Audio (Phase 1+, `uc-audio` / `kira`)**: 3D spatial play-by-ear sound, doorway acoustic occlusion, sample-accurate adaptive music (`Calm ↔ Suspicion ↔ Chase ↔ Relief`), proximity silence ducking, and the shared lullaby leitmotif.
- **Verification (`uc-verify` + `uc-cli`)**: Unit tests, `proptest` property tests, finite-state model checking, deterministic replay hashes, bilingual `en`/`uk` key parity checks, and headless PNG visual inspection.
