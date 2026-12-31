# AGENTS.md — UniqueCore Engineering Contract

UniqueCore is a code-only, deterministic 3D horror-RPG engine built in Rust (Edition 2024) inside `kotlovyim-dev/glighty`, tailored to *The Unquenched / «Незгаслі»* and optimized for LLM-driven development and verification.

## 1. Crate Dependency DAG

No circular dependencies are allowed. Keep `uc-core` at the bottom and keep `games/unquenched/` strictly data-only (RON/JSON + assets):

- `uc-core` — math (`glam`), IDs, `FixedClock`, `DeterministicRng`, capability traits, domain scales, `RemnantRoll`
- `uc-ecs` → `uc-core`
- `uc-destruct` → `uc-core`
- `uc-skills` → `uc-core`
- `uc-nav` → `uc-core`
- `uc-loot` → `uc-core`
- `uc-audio` → `uc-core` (`kira` procedural PCM + `HeadlessAudioSink` silence ducking)
- `uc-ui` → `uc-core` (`LocaleCatalog`, Style A `HudState` / `HudQuad`)
- `uc-physics` → `uc-core`, `uc-ecs`
- `uc-ai` → `uc-core`, `uc-ecs`, `uc-physics`, `uc-nav`
- `uc-world` → `uc-core`, `uc-ecs`, `uc-physics`, `uc-destruct`
- `uc-realm` → `uc-core`, `uc-ecs`, `uc-destruct`
- `uc-sim` → `uc-core`, `uc-ecs`, `uc-physics`, `uc-world`, `uc-destruct`, `uc-nav`, `uc-ai`, `uc-loot`, `uc-audio`, `uc-ui`
- `uc-render` → `uc-core`, `uc-ecs`, `uc-physics`, `uc-world`, `uc-ui`, `uc-sim`, `uc-audio`
- `uc-verify` → `uc-core`, `uc-ecs`, `uc-physics`, `uc-world`, `uc-destruct` (+ dev-deps for all engine crates)
- `uc-cli` → engine crates (binary: `uniquecore`)

## 2. Determinism Rules (Simulation Crates)

In `uc-core`, `uc-ecs`, `uc-physics`, `uc-world`, `uc-realm`, `uc-destruct`, `uc-skills`, `uc-nav`, `uc-ai`, `uc-loot`, `uc-ui`, `uc-sim`, and `uc-verify`:
- Never read `std::time::Instant` or `SystemTime`. Use `FixedClock` (`FIXED_DT = 1.0 / 60.0`).
- Never use unseeded RNG or `rand::thread_rng()`. Use `DeterministicRng` (`ChaCha8Rng`) with explicit substream derivation (`derive_stream(salt)`).
- Never depend on `HashMap` / `HashSet` iteration order. Use `BTreeMap` / `BTreeSet` or sorted dense storage.
- Pass side-effect dependencies through explicit capability traits (`ClockService`, `RngService`, `AudioSink`, and future `WorldStore`/`VfxSink` traits).
- Every world state change must preserve bit-exact replay: identical `(RunSeed, InputFrame[])` must yield identical `World::state_hash()` / `Stage1Session::state_hash()`.

## 3. Performance Contract

- **Primary target**: NVIDIA GTX 1660 Ti (6 GB VRAM), 1080p @ 60 FPS → **≤ 11–12 ms total frame time** (70% of 16.67 ms budget).
- **Low preset target**: Intel Iris Xe @ 60 FPS.
- Every expensive visual pass (`outlines`, `cel_banding`, `fog`, `ember_accent`, `hud`, future volumetric fog / SSAO / bloom) must sit behind a runtime toggle flag in `RenderFlags` so passes can be measured A/B.
- Never treat timings where `software_rendering: true` (e.g., `llvmpipe` / Lavapipe) as real GPU performance benchmarks. Use software rendering for visual correctness, pipeline validation, and layout checks only.
- Use `RenderMetrics` (`draw_calls`, `triangles`, `cpu_encode_ms`, `total_frame_ms`, `software_rendering`) when reporting captures.

## 4. Style A ("Ink & Ember") Visual Rule

- Graphic-novel cel-shaded 3D art: heavy black ink shadows, rough brush outlines, near-monochrome greys.
- **Ember orange is strictly reserved for gameplay-critical elements**: fire, monster cores, Rifts, Gifts, extraction thresholds, damage warning, and Tailor stitching. Do not tint ordinary scenery, clothes, or neutral characters orange.
- Keep `1.8 m` human scale (standing player capsule height `1.8 m`, crouch `1.1 m`, radius `0.32 m`, doorway height ≥ `1.85 m`, Stalker zone clearance ≥ `3.1 m`).

## 5. Licensing Rule

- Runtime Cargo dependencies must be permissive (`MIT`, `Apache-2.0`, `Zlib`, `BSD`).
- GPL-3.0 tools (**Blender 5.2.6 LTS**, **Sculta 0.6.0**) remain strictly offline asset generators exporting `.glb` files; never link or bundle GPL code into the engine binary.
- Keep audio assets loaded dynamically via `AudioManifest` so prototype tracks can be replaced before commercial release.

## 6. Verification Commands

Run these before declaring any change done:

```bash
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo run -p uc-cli -- validate-world games/unquenched/worlds/phase0_greybox.ron
cargo run -p uc-cli -- validate-world games/unquenched/worlds/stage1_proving_ground.ron
cargo run -p uc-cli -- verify-skills games/unquenched/data/skills/base_gifts.ron
cargo run -p uc-cli -- sim games/unquenched/worlds/phase0_greybox.ron --seed 42 --ticks 300
cargo run -p uc-cli -- bot games/unquenched/worlds/stage1_proving_ground.ron --seed 42 --max-ticks 3600
cargo run -p uc-cli -- render-shots games/unquenched/worlds/stage1_proving_ground.ron --out /tmp/uc_stage1_shots --width 960 --height 540
```

When modifying shaders, geometry, or cameras, always visually inspect the generated PNGs in `/tmp/uc_stage1_shots/`.
