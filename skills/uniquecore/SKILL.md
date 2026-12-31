---
name: uniquecore
description: Author worlds, realm links, destructibles, unique skills, and run verification/headless renders in the UniqueCore engine (kotlovyim-dev/glighty).
---

# UniqueCore Agent Skill

Use this skill when modifying or extending UniqueCore crates or *The Unquenched* RON/JSON data under `games/unquenched/`.

## Core Commands

```bash
# Tests & lint
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Validate a WorldSpec (reachability, 1.8m scale, Stalker clearances, hiding spots, cameras)
cargo run -p uc-cli -- validate-world games/unquenched/worlds/phase0_greybox.ron

# Validate a SkillBlueprint list (photosensitivity < 3 Hz, particle cap <= 256, valid ops)
cargo run -p uc-cli -- verify-skills games/unquenched/data/skills/base_gifts.ron

# Run deterministic headless simulation and print state_hash
cargo run -p uc-cli -- sim games/unquenched/worlds/phase0_greybox.ron --seed 42 --ticks 300

# Capture offscreen Style A (Ink & Ember) PNGs + RenderMetrics JSON
cargo run -p uc-cli -- render-shots games/unquenched/worlds/phase0_greybox.ron --out /tmp/uc_phase0_shots --width 960 --height 540
```

## Authoring Rules

### 1. Worlds (`WorldSpec` RON)
- Right-handed Y-up coordinate system in **meters**.
- Standing human height is `1.8 m`; crouch is `1.1 m`.
- Every `ZoneConnector` must have `height >= 1.85` and `width >= 0.75`. Zones flagged `has_stalker: true` should have connectors `height >= 3.1` (otherwise validator emits a warning).
- Keep `base_color` near-monochrome greys. Set `ember_intensity > 0.0` **only** on gameplay-critical objects (fire, monster cores, Rifts, Gifts, Tailor stitches).
- Every `HidingSpotSpec.zone` must match an existing `ZoneSpec.id`, and `objective_zone` must be reachable from the spawn zone via `connectors`.

### 2. Realm Links (`uc-realm`)
- Use `RealmRegistry::snapshot_to_abyss` when cloning a Reality zone into the Abyss; it preserves `DestructionJournal` scars automatically.
- Use `RealmRegistry::project_to_trial` to suspend Reality (`FrozenSnapshot`) while transferring a `SoulBridge`.

### 3. Destructibles & Traps (`uc-destruct`)
- Model hanging logs, beams, ropes, chains, and oil barrels as nodes in `SupportGraph` with directed `supporter -> supported` edges.
- Always tag collapses with `CausalSource` (`PlayerTrap`, `Fire`, `MonsterSmash`, `Gravity`) so `uc-loot` awards kill-method affixes accurately.

### 4. Unique Skills (`SkillBlueprint` RON)
- Define Gifts, Prices, and Hybrids using `SkillBlueprint`, `SkillTrigger`, `SkillOp`, and 5-beat `BeatTimeline`.
- Keep `fullscreen_flashes / total_duration_secs < 3.0` and `max_particles <= 256`.
- Procedural hybrids are generated deterministically via `SkillForge::synthesize(profile, tier, death_cracks)`.

### 5. Localization (`games/unquenched/locale/`)
- `en.json` is primary/fallback; `uk.json` must contain every key present in `en.json` with non-empty text. `uc-verify` fails on drift.
