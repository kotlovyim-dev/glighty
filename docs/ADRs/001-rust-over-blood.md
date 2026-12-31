# ADR-001: Choose Rust (1.100.0) Over Blood for UniqueCore

- **Date**: 2026-12-31
- **Status**: Accepted

## Context

The user asked us to evaluate the new **Blood** programming language before committing UniqueCore to Rust, falling back to Rust if Blood is not ready for a 3D code-only game engine.

Research identified two distinct projects named **Blood**:
1. **`anomalyco/blood`** (`blood-lang.org`, v0.0.28, released Dec 22, 2026 by Anomaly/OpenCode) — MIT-licensed systems language built for coding agents, featuring ~0.2 s incremental checks, lifetime-free ownership, typed `needs`/`fails` effects, `provide` test injection, and built-in `verify` model checking.
2. **`jkindrix/blood`** — an independent research compiler exploring algebraic effects and generational references (pre-release, no version tags).

## Comparison

| Criterion | `anomalyco/blood` (v0.0.28) | Rust (`1.100.0`, Edition 2024) |
|---|---|---|
| Release stability | Pre-alpha; v0.0.19 → v0.0.28 in 8 days, no backwards compatibility before 1.0 | Stable toolchain, long-term API stability |
| Memory safety | `SECURITY.md` notes known gaps in the ownership checker | Proven compile-time borrow checker, zero GC |
| Target platforms | Windows x86-64 explicitly experimental throughout 0.x; Linux GPU UI requires manual Clang 19+ & `wgpu-native v29` | Tier-1 Linux and Windows (`x86_64-pc-windows-msvc`) via `cargo` |
| 3D game ecosystem | No mature 3D rigid-body/fracture physics, tiled Recast navmesh, real-time glTF skeletal animation, or 3D spatial streaming audio mixer | `wgpu`, `rapier3d`, Recast/Detour, `gltf`/`meshopt`, `kira` |
| Performance | Faster fresh/incremental compiles (2×–7.1×), but ~45% slower peak offscreen FPS and slightly higher RAM in published Blood-vs-Rust game benchmark | Peak native runtime speed; fast incremental checks via fine-grained workspace crates |

## Decision

Build **UniqueCore in Rust (`1.100.0`, Edition 2024)**, and intentionally import Blood's strongest AI-first engineering patterns:
1. **Explicit Capability Services (`needs`/`provide` equivalent)**: Simulation code depends on explicit trait services (`ClockService`, `RngService`, and future `WorldStore`/`AudioSink`/`VfxSink`), keeping headless tests deterministic and isolated.
2. **Built-in Property Testing & Model Checking (`uc-verify`)**: Use `proptest` and finite-state checks to validate worlds, Canon paths, `SupportGraph` cascades, and forged skills.
3. **Fine-Grained Workspace Crates**: Split into small `uc-*` crates so `cargo check -p <crate>` gives sub-second LLM iteration loops.
4. **First-Class Agent Skill & Contract**: Ship `AGENTS.md` and `skills/uniquecore/SKILL.md` alongside the codebase.

## Consequences

- Reliable Linux + Windows builds, battle-tested `wgpu` headless rendering, and permissive runtime dependencies.
- Revisit `anomalyco/blood` after it reaches 1.0 with stable Windows support, a complete ownership checker, and mature 3D libraries.
