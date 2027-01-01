# Rework plan: Phases 0, 1 and 2

Goal: a game that is fun to play, not only one that passes its bots.
Setting: the **real world is a modern city** that has got used to living with monster invasions (concrete blocks patched with
scrap, sirens, checkpoints, a giant wall). **Only the Abyss looks ancient** (Kar-Velen and its fortress).
Each level says which one it is with `theme: ModernCity` or `theme: AncientAbyss`.

Pillar (from the design handoff): **observe → deceive → survive**, in the Ink & Ember look.

## What was wrong

| Problem | Effect on the player |
|---|---|
| No text renderer. Dialogue, prompts and goals went to the window title | The game looks like it has no story, goal or instructions |
| Mouse not captured, no interpolation between ticks | Looking around is awkward and movement stutters |
| Bare grey boxes; Stage 1 characters were boxes too | No place, no threat, no mood |
| Characters slide without moving their limbs | Monsters are not frightening |
| Only the first 8 lights were used, the lantern last | The lantern could silently switch off |
| Notebook knowledge was stored but never shown | Observing had no visible reward |

## Phase 0: engine feel

- On-screen text (English and Ukrainian) with word wrap.
- Captured mouse, pause on Esc, smooth motion at any refresh rate.
- Concrete, asphalt and metal (real world) or stone, cobble and timber (Abyss) drawn in the shader; hatching anchored to surfaces.
- Building fronts, roofs, windows and street furniture generated around walls (visual only, never in the simulation).
- Procedural walk, idle and strike motion for every character.
- The lantern always gets a light slot; the nearest lights win the others.

## Phase 1: stealth

- Real models for the hero, Drone and Stalker.
- A goal on screen for each part of the level, and controls shown at the start.
- Notebook page with a monster's senses, habits and weakness as they are learned.
- Clear warning when a monster notices, searches and chases.
- Defeat and victory screens that say what to do next.

## Phase 2: prologue

- Dialogue panel with speaker, text and numbered replies.
- A goal for each story beat and a title card when the beat changes.
- Replies that answer what was said instead of repeating a stock line.

## Rules that stay

- Simulation stays deterministic; all new visuals live outside it.
- Ember orange only on things that matter in play.
- Every new expensive pass gets a toggle.

## Not in this pass

Skeletal animation from Blender, recorded sound and Gemini music (each needs a download the user approves first),
Gifts in combat, saves, menus and gamepad.
