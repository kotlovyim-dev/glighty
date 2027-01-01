# Graph Report - glighty  (2027-01-01)

## Corpus Check
- 88 files · ~272,433 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 21 file(s) not represented in the graph (top: .wgsl 10, .ron 9, (none) 2)

## Summary
- 3771 nodes · 10516 edges · 130 communities (120 shown, 10 thin omitted)
- Extraction: 94% EXTRACTED · 6% INFERRED · 0% AMBIGUOUS · INFERRED: 635 edges (avg confidence: 0.78)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `7ab274c4`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- KiraAudioEngine
- uc-anim/src/lib.rs
- uc-destruct/src/lib.rs
- PrologueSession
- uc-physics/src/lib.rs
- NavGrid
- WorldSpec
- HudMotion
- uc-verify/src/lib.rs
- WorldId
- uc-ai/src/lib.rs
- uc-ecs/src/lib.rs
- app.rs
- main.rs
- GameApp
- uc-loot/src/lib.rs
- Vec3
- tracks.rs
- uc-core
- uc-narrative/src/lib.rs
- guide.rs
- prologue.rs
- InkEmberPipeline
- PrologueSession
- DialogueBundle
- headless.rs
- Rgb
- SkillOp
- uc-core/src/lib.rs
- PlaystyleAxis
- step_monsters
- Actor
- FixedClock
- validate_skill
- HumanRank
- Stage1Session
- MonsterIntel
- .player_id
- WarpAim
- uc-skills/src/lib.rs
- scenery.rs
- AlertState
- KillMethod
- screens.rs
- Part
- Surface
- City<'_>
- pipeline.rs
- .prepare_frame
- Commands
- City
- overlay.rs
- text.rs
- City<'_>
- characters.rs
- uc-sim/src/lib.rs
- city_tests.rs
- Sculptor
- src/city.rs
- synthesize_cue
- beds.rs
- surfaces.rs
- camera.rs
- tests.rs
- InkEmberPipeline
- TaskDone
- AudioCue
- vfx.rs
- MeshAsset
- Glyph
- Rect
- mat
- Item
- moves.rs
- deserialize
- SkillTrigger
- input_lag.rs
- ImprintAxis
- main
- MenuItem
- MonsterKind
- Sense
- layers.rs
- overlay_shots.rs
- RiftCategory
- story_tests.rs
- uc-audio/src/lib.rs
- FrameWarp
- warp.rs
- GpuWindow
- Kind
- CityError
- Role
- BlockFill
- WorldLoadError
- src/life.rs
- btreemap
- animate.rs
- Look
- Pacer
- Kind
- .stride
- uc-nav/src/lib.rs
- pacing.rs
- CameraLayers
- City<'_>
- Gesture
- VisualEventKind
- items.rs
- window.rs
- senses.rs
- guided_bot.rs
- Activity
- Actor
- Offset
- LateLook
- bake_tile
- LatchWait
- SimEvent
- City<'_>
- Top
- warp_lab.rs
- HudMotion
- Mode
- VisualEvent
- caps
- Scratch
- FrameClock
- LowLag

## God Nodes (most connected - your core abstractions)
1. `World` - 100 edges
2. `Part` - 91 edges
3. `GameApp` - 85 edges
4. `WorldSpec` - 84 edges
5. `Surface` - 80 edges
6. `PrologueSession` - 75 edges
7. `EntityId` - 74 edges
8. `City` - 67 edges
9. `PrologueSession` - 67 edges
10. `v3()` - 62 edges

## Surprising Connections (you probably didn't know these)
- `main()` --calls--> `measure_input_lag()`  [INFERRED]
  crates/uc-render/examples/input_lag.rs → crates/uc-render/src/app.rs
- `barista()` --references--> `MeshAsset`  [INFERRED]
  crates/uc-anim/src/characters/people.rs → crates/uc-anim/src/lib.rs
- `behind_the_counter()` --references--> `MeshAsset`  [INFERRED]
  crates/uc-anim/src/characters/people.rs → crates/uc-anim/src/lib.rs
- `build()` --references--> `MeshAsset`  [INFERRED]
  crates/uc-anim/src/characters/people.rs → crates/uc-anim/src/lib.rs
- `builder()` --references--> `MeshAsset`  [INFERRED]
  crates/uc-anim/src/characters/people.rs → crates/uc-anim/src/lib.rs

## Import Cycles
- 2-file cycle: `crates/uc-render/src/app.rs -> crates/uc-render/src/app/senses.rs -> crates/uc-render/src/app.rs`
- 2-file cycle: `crates/uc-render/src/app.rs -> crates/uc-render/src/app/pacing.rs -> crates/uc-render/src/app.rs`
- 2-file cycle: `crates/uc-render/src/app.rs -> crates/uc-render/src/lib.rs -> crates/uc-render/src/app.rs`
- 2-file cycle: `crates/uc-audio/src/lib.rs -> crates/uc-audio/src/tracks.rs -> crates/uc-audio/src/lib.rs`
- 2-file cycle: `crates/uc-audio/src/beds.rs -> crates/uc-audio/src/lib.rs -> crates/uc-audio/src/beds.rs`
- 2-file cycle: `crates/uc-sim/src/lib.rs -> crates/uc-sim/src/prologue.rs -> crates/uc-sim/src/lib.rs`
- 2-file cycle: `crates/uc-sim/src/lib.rs -> crates/uc-sim/src/prologue/guided_bot.rs -> crates/uc-sim/src/lib.rs`
- 2-file cycle: `crates/uc-sim/src/prologue.rs -> crates/uc-sim/src/prologue/guide.rs -> crates/uc-sim/src/prologue.rs`
- 2-file cycle: `crates/uc-sim/src/prologue.rs -> crates/uc-sim/src/prologue/guided_bot.rs -> crates/uc-sim/src/prologue.rs`
- 2-file cycle: `crates/uc-anim/src/lib.rs -> crates/uc-anim/src/rig.rs -> crates/uc-anim/src/lib.rs`
- 2-file cycle: `crates/uc-render/src/camera.rs -> crates/uc-render/src/camera/layers.rs -> crates/uc-render/src/camera.rs`
- 2-file cycle: `crates/uc-render/src/animate.rs -> crates/uc-render/src/animate/moves.rs -> crates/uc-render/src/animate.rs`
- 2-file cycle: `crates/uc-render/src/animate.rs -> crates/uc-render/src/animate/acts.rs -> crates/uc-render/src/animate.rs`
- 2-file cycle: `crates/uc-render/src/lib.rs -> crates/uc-render/src/screens.rs -> crates/uc-render/src/lib.rs`
- 2-file cycle: `crates/uc-render/src/lib.rs -> crates/uc-render/src/overlay.rs -> crates/uc-render/src/lib.rs`
- 2-file cycle: `crates/uc-render/src/pipeline.rs -> crates/uc-render/src/warp.rs -> crates/uc-render/src/pipeline.rs`
- 2-file cycle: `crates/uc-render/src/overlay.rs -> crates/uc-render/src/screens.rs -> crates/uc-render/src/overlay.rs`
- 2-file cycle: `crates/uc-ui/src/lib.rs -> crates/uc-ui/src/motion.rs -> crates/uc-ui/src/lib.rs`
- 2-file cycle: `crates/uc-ui/src/lib.rs -> crates/uc-ui/src/settings.rs -> crates/uc-ui/src/lib.rs`
- 2-file cycle: `crates/uc-render/src/headless.rs -> crates/uc-render/src/lib.rs -> crates/uc-render/src/headless.rs`

## Communities (130 total, 10 thin omitted)

### Community 0 - "KiraAudioEngine"
Cohesion: 0.06
Nodes (26): is_place(), adaptive_music_crossfades_calm_to_chase(), ALL_MUSIC_STATES, AudioManifest, distance_attenuation_falls_off_monotonically(), HeadlessAudioSink, hush_silences_music_at_once_and_slots_have_stand_ins(), kira_engine_initializes_without_panicking_headless() (+18 more)

### Community 1 - "uc-anim/src/lib.rs"
Cohesion: 0.05
Nodes (50): AnimClip, AnimError, Gltf, InvalidMesh, Io, AnimState, Crouch, Idle (+42 more)

### Community 2 - "uc-destruct/src/lib.rs"
Cohesion: 0.08
Nodes (33): CausalSource, Fire, Gravity, MonsterSmash, PlayerTrap, CollapseEvent, DEBRIS_CHUNKS_PER_COLLAPSE, DEBRIS_GRAVITY (+25 more)

### Community 3 - "PrologueSession"
Cohesion: 0.12
Nodes (5): wake_monster(), AudioSink, bot_report(), Checkpoint, PrologueSession

### Community 4 - "uc-physics/src/lib.rs"
Cohesion: 0.05
Nodes (19): BRAKE, CROUCH_SPEED, GRAVITY, has_standing_headroom(), PhysicsBackend, player_cannot_stand_up_under_a_low_ceiling(), PLAYER_CROUCH_HEIGHT, PLAYER_RADIUS (+11 more)

### Community 5 - "NavGrid"
Cohesion: 0.18
Nodes (9): advance_with_nav_slide(), ALL_PROFILES, cell_to_world(), NavAgentProfile, Drone, Human, Stalker, NavGrid (+1 more)

### Community 6 - "WorldSpec"
Cohesion: 0.11
Nodes (23): ZoneId, AreaSpec, DestructiblePlacement, ExtractionGateSpec, full_size(), HidingSpotSpec, InspectableSpec, is_full_size() (+15 more)

### Community 7 - "HudMotion"
Cohesion: 0.11
Nodes (27): a_finished_card_is_ticked_once_and_then_makes_room_for_the_next(), a_new_card_waits_until_the_finished_one_has_left(), approach(), bars_are_heard_on_the_way_in_and_out_and_hold_messages_back(), card(), CARD_DONE_SECS, CARD_ENTER_SECS, CARD_LEAVE_SECS (+19 more)

### Community 8 - "uc-verify/src/lib.rs"
Cohesion: 0.09
Nodes (33): RunSeed, check_locale_parity(), locale_en_uk_parity_holds(), new_prologue(), press_e(), press_restart(), realm_snapshot_preserves_destruction_journal_and_soul_bridge(), remnant_roll_matches_plan_table() (+25 more)

### Community 9 - "WorldId"
Cohesion: 0.11
Nodes (21): FactKey, WorldId, RealmError, NotFound, RealmInstance, RealmKind, Abyss, Reality (+13 more)

### Community 10 - "uc-ai/src/lib.rs"
Cohesion: 0.03
Nodes (71): ATTACK_HALF_ARC_DEG, ATTACK_RECOVERY_S, can_see_player(), CHASE_LOST_LOS_GRACE_S, CORPSE_LINGER_S, DEAD_CORE_Y, DRONE_EYE_Y, DRONE_FIXATE_S (+63 more)

### Community 11 - "uc-ecs/src/lib.rs"
Cohesion: 0.08
Nodes (24): NpcRole, QuarantineMedic, TailorCaptain, TailorHeavy, Watchman, BellDecoy, DRONE_ATTACK_WINDUP_S, ExtractionGate (+16 more)

### Community 12 - "app.rs"
Cohesion: 0.06
Nodes (14): HeldKeys, LagTest, LOOK_RADIANS_PER_COUNT, MOUSE_SPEEDS, NOTICE_SECS, FrameSample, FrameStats, .KEPT (+6 more)

### Community 13 - "main.rs"
Cohesion: 0.08
Nodes (24): Cli, main(), parse_background(), parse_pace(), parse_preset(), print_story_report(), run(), HeroBackground (+16 more)

### Community 14 - "GameApp"
Cohesion: 0.10
Nodes (6): drive(), GameApp, Level, Prologue, measure_input_lag(), run()

### Community 15 - "uc-loot/src/lib.rs"
Cohesion: 0.13
Nodes (17): RemnantSlot, Armor, Charm, Weapon, RngService, RemnantPickup, CORE_GAIN_PER_RANK_PCT, deterministic_replay_matches_for_same_seed() (+9 more)

### Community 16 - "Vec3"
Cohesion: 0.12
Nodes (10): heard_loudness(), hearing_attenuated_by_wall_occlusion(), is_ray_blocked(), light_exposure(), MockPhysics, scent_trail_decays_and_bounds_nodes(), ScentNode, ScentTrail (+2 more)

### Community 17 - "tracks.rs"
Cohesion: 0.06
Nodes (39): long_stays_leave_quiet_gaps_only_in_calm_parts(), pace(), SAMPLE_RATE, a_real_file_streams_loops_and_hands_over(), BLOCK_SECS, CHANGE_SECS, ENDINGS, LONGEST_TRIM_SECS (+31 more)

### Community 18 - "uc-core"
Cohesion: 0.40
Nodes (18): uc-ai, uc-anim, uc-audio, uc-cli, uc-core, uc-destruct, uc-ecs, uc-loot (+10 more)

### Community 19 - "uc-narrative/src/lib.rs"
Cohesion: 0.06
Nodes (44): PrologueBeat, AbyssThreshold, OrdinaryDay, QuarantineContagion, RiftOpens, StalkerChase, TailorsArrive, available_options() (+36 more)

### Community 20 - "guide.rs"
Cohesion: 0.06
Nodes (32): hard_cut(), CinematicShot, Actor, along(), BARRICADE_HOLDS_S, CARD_DONE_S, CHASE_FROM_M, CLAW_DAMAGE (+24 more)

### Community 21 - "prologue.rs"
Cohesion: 0.07
Nodes (14): BotRoute, Main, Other, CHASE_HASTE, DRONE_AT_S, ENDING_S, HIDDEN_ENOUGH, HUNT_EVERY_S (+6 more)

### Community 22 - "InkEmberPipeline"
Cohesion: 0.14
Nodes (11): bind(), color_target(), flat_pipeline(), layout(), Layouts, MrtTargets, render_texture(), render_view() (+3 more)

### Community 23 - "PrologueSession"
Cohesion: 0.10
Nodes (3): flat_distance(), PrologueSession, StoryTask

### Community 24 - "DialogueBundle"
Cohesion: 0.19
Nodes (9): DialogueBundle, load_prologue_bundle(), NarrativeError, InvalidOption, Io, MissingNode, MissingTree, Ron (+1 more)

### Community 25 - "headless.rs"
Cohesion: 0.08
Nodes (23): HeadlessRenderer, warp_aim(), BenchEntry, custom_render_mesh_renders_headless_png_and_bench_matrix(), mesh_asset_to_render_mesh(), PostEffectsState, quality_preset_flags_match_targets(), RenderError (+15 more)

### Community 26 - "Rgb"
Cohesion: 0.17
Nodes (12): Rgb, ASH, BONE, contrast(), EMBER, EMBER_TEXT, INK, luminance() (+4 more)

### Community 27 - "SkillOp"
Cohesion: 0.14
Nodes (14): SkillOp, EmitDecoySound, EmitRadiance, EraseMemory, FlawAmplifyHeartbeat, FlawColdStaminaDrain, FlawDecayNotebook, FlawFilterDialogue (+6 more)

### Community 28 - "uc-core/src/lib.rs"
Cohesion: 0.12
Nodes (8): DeterministicRng, FIXED_DT, splitmix64(), SurfaceKind, Oil, Puddle, Stone, Wood

### Community 29 - "PlaystyleAxis"
Cohesion: 0.20
Nodes (8): PlaystyleAxis, .ALL, Deception, Protection, Sacrifice, Stealth, Trapcraft, WalkthroughProfile

### Community 30 - "step_monsters"
Cohesion: 0.18
Nodes (24): AiStepOutput, attacks_wind_up_and_can_be_dodged(), being_seen_builds_up_before_a_chase(), bell_sound_lures_drone(), blow_lands_on_the_tick_the_windup_reaches_zero(), body_stays_where_it_fell_then_disappears(), fire_hazard_damages_and_dynamic_barricade_emits_smash_request(), horizontal_distance() (+16 more)

### Community 31 - "Actor"
Cohesion: 0.18
Nodes (7): Actor, ArmPose, Foot, mix(), Pose, solve_limb(), turn_yxz()

### Community 33 - "validate_skill"
Cohesion: 0.33
Nodes (11): SkillValidationError, EmptyId, FlashRateUnsafe, InvalidOpParameter, NegativeBeatDuration, NegativeCostOrCooldown, NoOps, NoTriggers (+3 more)

### Community 34 - "HumanRank"
Cohesion: 0.22
Nodes (8): HumanRank, Crucible, Dawn, Ember, Flame, Spark, Star, Sun

### Community 35 - "Stage1Session"
Cohesion: 0.13
Nodes (6): SoundEvent, Stage1Session, compute_world_bounds(), oil_light_tag(), run_stage1_bot(), Stage1Session

### Community 36 - "MonsterIntel"
Cohesion: 0.22
Nodes (8): MonsterIntel, Beast, Deceiver, Drone, Overlord, Stalker, TheNameless, Warlord

### Community 37 - ".player_id"
Cohesion: 0.23
Nodes (4): InputFrame, GuideRetry, hold_presses(), run_prologue_bot_via()

### Community 38 - "WarpAim"
Cohesion: 0.29
Nodes (9): AimGpu, drawn_clip(), fit(), Pose, rays(), rays_of_every_turn_agree_with_a_real_camera(), screen_rect(), shown_at() (+1 more)

### Community 39 - "uc-skills/src/lib.rs"
Cohesion: 0.11
Nodes (21): GiftTier, Absolute, Call, Hymn, Murmur, Testament, Voice, Whisper (+13 more)

### Community 40 - "scenery.rs"
Cohesion: 0.09
Nodes (52): b_shade(), b_tone(), barred_window(), bounds(), bricked_arch(), build_scenery(), Builder, cart_trim() (+44 more)

### Community 41 - "AlertState"
Cohesion: 0.22
Nodes (8): alert_rank(), AlertState, Calm, Chasing, Dead, Searching, Staggered, Suspicious

### Community 42 - "KillMethod"
Cohesion: 0.19
Nodes (9): KillMethod, Direct, FallOrCrush, Fire, Gift, TrapCombo, Unseen, RemnantOutcome (+1 more)

### Community 43 - "screens.rs"
Cohesion: 0.14
Nodes (55): Canvas, Notice, OverlayFrame, Translator, alert(), bar(), bar_height(), big_cap() (+47 more)

### Community 44 - "Part"
Cohesion: 0.02
Nodes (78): Part, Backdrop, Barrier, Bed, Bin, Block, Bridge, Bunk (+70 more)

### Community 45 - "Surface"
Cohesion: 0.04
Nodes (54): Surface, Asphalt, Ballast, Barrel, Beacon, BlastDoor, Bulwark, CarPaint (+46 more)

### Community 47 - "pipeline.rs"
Cohesion: 0.05
Nodes (45): BODY_ATTRS, CAMERA_VIEW, CHUNK, COMMON, CUBE_INDICES, CUBE_TILE, CUBE_VERTICES, CUTAWAY_HEIGHT (+37 more)

### Community 48 - ".prepare_frame"
Cohesion: 0.14
Nodes (5): Drawn, is_seated(), wait_until(), PreparedFrame, VolumeSink

### Community 49 - "Commands"
Cohesion: 0.15
Nodes (13): Commands, Bench, Bot, BuildCity, GenerateAssets, ImportGlb, Play, PrologueBot (+5 more)

### Community 50 - "City"
Cohesion: 0.10
Nodes (7): build(), City, is_whole_city(), sides(), Face, faces(), luma()

### Community 51 - "overlay.rs"
Cohesion: 0.08
Nodes (10): DESIGN_HEIGHT, DESIGN_MIN_WIDTH, ElementGpu, load_catalog(), MIN_UI_SCALE, Overlay, OverlayDrawn, Translator<'a> (+2 more)

### Community 52 - "text.rs"
Cohesion: 0.05
Nodes (38): Canvas<'a>, Shape, Bell, Check, Diamond, Eye, FadeRight, Ink (+30 more)

### Community 54 - "characters.rs"
Cohesion: 0.16
Nodes (31): build_all(), carbine(), drone(), Face, face_front(), Grip, Fist, Open (+23 more)

### Community 55 - "uc-sim/src/lib.rs"
Cohesion: 0.05
Nodes (28): BLOW_EVERY_S, BLOWS_TO_BREAK, Door, DOOR_REACH_M, OPEN_S, SLAM_S, BELL_WINDUP_S, CRUSH_DAMAGE (+20 more)

### Community 56 - "city_tests.rs"
Cohesion: 0.15
Nodes (18): PrologueBotReport, run_prologue_bot(), chase(), city_bot_finishes_with_every_background_on_both_routes(), city_file_matches_its_plan(), city_is_valid_open_everywhere_and_closed_at_the_edge(), city_world(), data() (+10 more)

### Community 57 - "Sculptor"
Cohesion: 0.13
Nodes (10): Geo, hash(), sample(), Sculptor, Side, Cloth, Out, Station (+2 more)

### Community 58 - "src/city.rs"
Cohesion: 0.08
Nodes (26): BLOCK_TOP, CityGatePlan, CityPlan, CROSS_STREET_TOP, DIAGONAL_TOP, DiagonalPlan, MIN_BUILDING, PropPlan (+18 more)

### Community 59 - "synthesize_cue"
Cohesion: 0.20
Nodes (39): fade_edge(), frame_count(), hump(), sketch(), synth_bars_whoosh(), synth_bell_ring(), synth_breath(), synth_crate_smash() (+31 more)

### Community 60 - "beds.rs"
Cohesion: 0.11
Nodes (32): ALL_LAYERS, babble(), bird(), clink(), Crowd, Layer, City, Heart (+24 more)

### Community 61 - "surfaces.rs"
Cohesion: 0.13
Nodes (17): MeshKey, Body, Custom, Shape, Whole, out_of_play(), box_surface(), entity_surface() (+9 more)

### Community 62 - "camera.rs"
Cohesion: 0.06
Nodes (51): ARM_LENGTH, BASE_FOV, camera_is_never_inside_a_wall_in_a_real_level(), camera_pulls_in_at_once_and_eases_out_slowly(), camera_stays_inside_a_corridor_whatever_the_layers_do(), CameraState, CameraSubject, CameraView (+43 more)

### Community 63 - "tests.rs"
Cohesion: 0.07
Nodes (51): BROWS, CAPE, character_rig(), CORE, COUNT, EYES, FOOT, FOREARM (+43 more)

### Community 64 - "InkEmberPipeline"
Cohesion: 0.11
Nodes (14): BodyData, BodyPass, box_seen(), cube_matrices(), Draw, FIGURE_ROOM, GpuMesh, InkEmberPipeline (+6 more)

### Community 65 - "TaskDone"
Cohesion: 0.17
Nodes (12): facts_of(), TaskDone, Count, Facts, Hide, Kill, LanternOut, Look (+4 more)

### Community 66 - "AudioCue"
Cohesion: 0.06
Nodes (36): ALL_AUDIO_CUES, AudioCue, BarsWhoosh, BellRing, Breath, CrateSmash, CupRattle, DialogueClick (+28 more)

### Community 67 - "vfx.rs"
Cohesion: 0.11
Nodes (43): OilPool, .SPENT, PointLight, RiftPortalComponent, seed_of(), a_rift_opens_on_screen_while_the_simulation_holds_its_clock(), burnt_out_oil_gives_no_light_and_no_flames(), city_lamps_are_pale_and_rifts_stay_ember() (+35 more)

### Community 68 - "MeshAsset"
Cohesion: 0.31
Nodes (9): MeshAsset, beam(), build_all(), market_stall(), radio_post(), rift_wound(), sculptor(), siren_tower() (+1 more)

### Community 69 - "Glyph"
Cohesion: 0.07
Nodes (24): BAY, Glyph, Ahead, Bus, Claws, Cross, Danger, Drill (+16 more)

### Community 70 - "Rect"
Cohesion: 0.33
Nodes (4): BlockPlan, build_city(), Builder, Rect

### Community 71 - "mat"
Cohesion: 0.29
Nodes (45): arms(), head(), human_pivots(), bag(), barista(), beard(), behind_the_counter(), belongings() (+37 more)

### Community 72 - "Item"
Cohesion: 0.07
Nodes (25): ACTS, EARSHOT, Folk, hand_out_looks(), hold_conversations(), is_seat(), is_talk(), Item (+17 more)

### Community 73 - "moves.rs"
Cohesion: 0.11
Nodes (13): Arms, Carried, Fuse, Key, curve(), Ground, Motion, Room (+5 more)

### Community 74 - "deserialize"
Cohesion: 0.14
Nodes (11): DoorSpec, FixtureSpec, GoalPoint, Fixture, Marker, Monster, Person, PowerLine (+3 more)

### Community 75 - "SkillTrigger"
Cohesion: 0.29
Nodes (7): SkillTrigger, ActiveCast, OnDialogueFilter, OnFearHeartbeat, OnLethalHit, OnLightExposure, OnSightCheck

### Community 77 - "ImprintAxis"
Cohesion: 0.11
Nodes (19): axes_are_shares_of_the_chances_the_player_had(), FAR_KILL_M, FLURRY_TICKS, Imprint, ImprintAxis, .ALL, Distance, Fire (+11 more)

### Community 78 - "main"
Cohesion: 0.22
Nodes (17): MeshAssetRef, Velocity, Act, acts(), crowd(), furnish(), level_cast(), main() (+9 more)

### Community 79 - "MenuItem"
Cohesion: 0.09
Nodes (21): Click, Menu, Reply, menu_hit_areas_include_their_edges_once(), MenuItem, .ALL, CameraMotion, EffectsVolume (+13 more)

### Community 80 - "MonsterKind"
Cohesion: 0.12
Nodes (18): ambush_from_behind_hurts_far_more_and_knowledge_adds_to_it(), drones_in_front(), forward_from_yaw(), is_unaware_from_behind(), MonsterKnowledge, MonsterNotebook, nav_profile_for_kind(), place_monster() (+10 more)

### Community 81 - "Sense"
Cohesion: 0.18
Nodes (3): Actor, m_rot(), Sense

### Community 82 - "layers.rs"
Cohesion: 0.06
Nodes (30): BOB, BREATH, CREEP, CROUCH, DOOR, DREAD, DT, FOOTFALL (+22 more)

### Community 83 - "overlay_shots.rs"
Cohesion: 0.18
Nodes (19): corridor(), keys(), lesson(), live(), long_dialogue(), long_hud(), main(), opening() (+11 more)

### Community 84 - "RiftCategory"
Cohesion: 0.20
Nodes (9): RiftCategory, Agony, Chasm, Eclipse, Rend, Scratch, TheEnd, Wound (+1 more)

### Community 85 - "story_tests.rs"
Cohesion: 0.21
Nodes (24): all_backgrounds_finish_skipping_and_hurrying(), at_most_two_of_the_pack_strike_at_once(), careless_player_is_caught_in_the_yard_the_laundry_and_the_chase(), data(), death_restarts_at_the_last_checkpoint_with_everything_done_before(), dialogue(), every_text_of_the_story_exists_in_both_languages(), first_time_player_needs_about_a_quarter_of_an_hour_and_gets_hurt() (+16 more)

### Community 86 - "uc-audio/src/lib.rs"
Cohesion: 0.08
Nodes (19): BASE_MUSIC_GAIN, DISTANCE_ATTENUATION_FACTOR, DUCK_SMOOTH_RATE, INDOOR_CUTOFF, INDOOR_LEVEL, LayerVoice, MIN_DUCK_GAIN, MUSIC_CROSSFADE_RATE (+11 more)

### Community 87 - "FrameWarp"
Cohesion: 0.10
Nodes (5): color_pass(), geometry_pass(), FrameWarp, Shared, Targets

### Community 88 - "warp.rs"
Cohesion: 0.05
Nodes (30): one_percent_low_is_the_mean_of_the_slowest_frames(), FAR_PLANE, RAW_FLOAT, SMOOTH_FLOAT, a_turn_never_leaves_the_hidden_border(), asking_the_camera_changes_nothing_and_walls_stop_the_warp(), border(), frame_cap_keeps_its_beat() (+22 more)

### Community 90 - "Kind"
Cohesion: 0.10
Nodes (21): Kind, Ash, Bird, Drip, Dust, Ember, Flame, Flare (+13 more)

### Community 91 - "CityError"
Cohesion: 0.29
Nodes (5): CityError, Io, Parse, Write, world_to_ron()

### Community 92 - "Role"
Cohesion: 0.33
Nodes (6): Role, Building, NoShadow, Player, Solid, Stump

### Community 93 - "BlockFill"
Cohesion: 0.40
Nodes (5): BlockFill, Courtyard, Open, Rows, Scatter

### Community 94 - "WorldLoadError"
Cohesion: 0.40
Nodes (3): WorldLoadError, Io, Ron

### Community 95 - "src/life.rs"
Cohesion: 0.09
Nodes (21): AWAKE_M, CARRIED_BODY_AGE_S, COWER_S, GONE_M, HOLD_S, Life, Mood, Calm (+13 more)

### Community 96 - "btreemap"
Cohesion: 0.09
Nodes (17): GameOutcome, Defeated, Playing, Victory, Locale, En, Uk, HudQuad (+9 more)

### Community 97 - "animate.rs"
Cohesion: 0.10
Nodes (13): ActorAnimator, ActorPoses, ATTACK_RECOVERY_S, CRUMBLE, NEVER, OUT_OF_PLAY_Y, POSE_REACH, rift_pose() (+5 more)

### Community 98 - "Look"
Cohesion: 0.18
Nodes (10): Look, Cafe, Flat, Kitchen, Laundry, Passage, Stair, Store (+2 more)

### Community 99 - "Pacer"
Cohesion: 0.14
Nodes (6): frame_warp_reads_the_mouse_when_the_card_is_nearly_done(), Pacer, Recent, .ENOUGH, .KEPT, repeated_late_frames_widen_the_margin_and_then_switch_it_off()

### Community 100 - "Kind"
Cohesion: 0.08
Nodes (23): Kind, Builder, Captain, Child, Citizen, Drone, Guard, Heavy (+15 more)

### Community 101 - ".stride"
Cohesion: 0.18
Nodes (3): approach(), Gait, wrap_angle()

### Community 102 - "uc-nav/src/lib.rs"
Cohesion: 0.14
Nodes (12): blocked_doorway_carves_open_after_remove_and_dirty_processing(), blocking_dynamic_obstacle_detects_nearest_dynamic_barricade(), CELL_SIZE, cell_to_tile(), dirty_tile_budget_processes_deterministically(), FLOOR_IGNORE_MAX_Y, MAX_PROFILE_RADIUS, multi_agent_clearance_respects_drone_vs_stalker_radius() (+4 more)

### Community 103 - "pacing.rs"
Cohesion: 0.22
Nodes (18): a_busy_card_gives_less_lag_at_the_same_rate(), a_slow_processor_is_never_held_back(), LEAST_MARGIN, limit_below(), LONGEST_WAIT, Machine, machine(), MARGIN_DECAY (+10 more)

### Community 104 - "CameraLayers"
Cohesion: 0.20
Nodes (9): a_blow_throws_the_lens_away_from_the_attacker(), CameraLayers, event(), Motion, Spring, sprint(), sprint_widens_quickly_and_settles_slowly(), steps_follow_the_ground_covered() (+1 more)

### Community 106 - "Gesture"
Cohesion: 0.10
Nodes (16): ActorAnimator, Gesture, HelpUp, Ignite, LookBack, OpenDoor, PickUp, PourOil (+8 more)

### Community 107 - "VisualEventKind"
Cohesion: 0.11
Nodes (18): VisualEventKind, BellThrown, DoorOpened, DoorSlam, DoorSmashed, HelpUp, Ignite, Kill (+10 more)

### Community 108 - "items.rs"
Cohesion: 0.29
Nodes (7): a_core_is_a_small_stone_that_glows_through_a_dark_shell(), Bit, core(), item(), items_keep_their_place_and_are_never_orange(), Maker, SQUIGGLES

### Community 109 - "window.rs"
Cohesion: 0.13
Nodes (7): present_mode(), present_modes_follow_what_the_card_offers(), FAILED, FREE, READY, SLOTS, WAITING

### Community 110 - "senses.rs"
Cohesion: 0.20
Nodes (8): a_wall_dulls_what_is_behind_it(), footstep(), places_are_told_apart_by_their_names(), Scene, Senses, Spot, walled(), VolumeSink<'a>

### Community 111 - "guided_bot.rs"
Cohesion: 0.13
Nodes (12): main(), LOOK_AROUND_S, Pace, Careless, Fast, FirstTime, Skipper, part_of() (+4 more)

### Community 112 - "Activity"
Cohesion: 0.14
Nodes (14): Activity, Chat, Cower, Down, Fight, Free, Panic, Serve (+6 more)

### Community 113 - "Actor"
Cohesion: 0.24
Nodes (5): keys(), Actor, Pose, sprint_of(), smooth()

### Community 114 - "Offset"
Cohesion: 0.23
Nodes (9): by(), Hold, hold(), HOLDS, Kick, kick(), KICKS, LIMITS (+1 more)

### Community 115 - "LateLook"
Cohesion: 0.33
Nodes (5): LateLook, LookMark, missing_reports_switch_early_reading_off(), mouse_counts_reach_every_reader_exactly_once(), reports_of_early_packets_are_only_ticked_off()

### Community 116 - "bake_tile"
Cohesion: 0.27
Nodes (5): bake_tile(), circle_intersects_aabb_xz(), is_obstacle_blocking(), NavTile, ObstacleAabb

### Community 118 - "SimEvent"
Cohesion: 0.40
Nodes (5): SimEvent, DestructionOccurred, RealmTransition, SkillBeatFired, SoundImpulse

### Community 120 - "Top"
Cohesion: 0.20
Nodes (10): Top, Balding, Beanie, Bob, Bun, Crop, FlatCap, Long (+2 more)

### Community 121 - "warp_lab.rs"
Cohesion: 0.38
Nodes (6): compare(), main(), orbit(), place_hero(), save(), sheet()

### Community 122 - "HudMotion"
Cohesion: 0.07
Nodes (14): ItemKind, Bandage, Bell, Cloth, Fuse, Key, OilCan, item_key() (+6 more)

### Community 123 - "Mode"
Cohesion: 0.50
Nodes (4): Mode, Paused, Playing, Start

### Community 125 - "VisualEvent"
Cohesion: 0.29
Nodes (6): VisualEvent, all_events(), assert_within(), every_kick_is_felt_and_returns_to_zero(), everything_at_once_stays_within_the_limits_at_any_frame_rate(), size()

### Community 126 - "caps"
Cohesion: 0.47
Nodes (5): Cap, Key, Mouse, Walk, caps()

### Community 129 - "FrameClock"
Cohesion: 0.50
Nodes (3): FrameClock, .LONGEST, the_frame_clock_hides_jitter_but_loses_no_time()

### Community 130 - "LowLag"
Cohesion: 0.40
Nodes (4): LowLag, Boost, Off, On

## Knowledge Gaps
- **613 isolated node(s):** `Cafe`, `Calm`, `Chase`, `Death`, `Hush` (+608 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 1316 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **10 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `WorldSpec` connect `WorldSpec` to `PrologueSession`, `uc-verify/src/lib.rs`, `app.rs`, `main.rs`, `GameApp`, `prologue.rs`, `headless.rs`, `Stage1Session`, `.player_id`, `scenery.rs`, `pipeline.rs`, `uc-sim/src/lib.rs`, `city_tests.rs`, `src/city.rs`, `InkEmberPipeline`, `Rect`, `deserialize`, `story_tests.rs`, `GpuWindow`, `CityError`, `WorldLoadError`, `src/life.rs`, `window.rs`, `senses.rs`, `guided_bot.rs`?**
  _High betweenness centrality (0.064) - this node is a cross-community bridge._
- **Are the 8 inferred relationships involving `Surface` (e.g. with `GpuWindow` and `.glyph()`) actually correct?**
  _`Surface` has 8 INFERRED edges - model-reasoned connections that need verification._
- **What connects `Cafe`, `Calm`, `Chase` to the rest of the system?**
  _613 weakly-connected nodes found - possible missing edges._
- **Should `KiraAudioEngine` be split into smaller, more focused modules?**
  _Cohesion score 0.06384180790960452 - nodes in this community are weakly interconnected._
- **Why does `World` connect `uc-ecs/src/lib.rs` to `PrologueSession`, `uc-physics/src/lib.rs`, `WorldSpec`, `uc-verify/src/lib.rs`, `WorldId`, `uc-ai/src/lib.rs`, `uc-loot/src/lib.rs`, `Vec3`, `headless.rs`, `step_monsters`, `Stage1Session`, `pipeline.rs`, `uc-sim/src/lib.rs`, `surfaces.rs`, `camera.rs`, `InkEmberPipeline`, `vfx.rs`, `main`, `MonsterKind`, `src/life.rs`, `animate.rs`, `.stride`, `Activity`, `warp_lab.rs`?**
  _High betweenness centrality (0.055) - this node is a cross-community bridge._
- **Should `uc-anim/src/lib.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.04842105263157895 - nodes in this community are weakly interconnected._
- **Why does `EntityId` connect `MonsterKind` to `PrologueSession`, `uc-physics/src/lib.rs`, `WorldId`, `uc-ai/src/lib.rs`, `uc-ecs/src/lib.rs`, `guide.rs`, `prologue.rs`, `PrologueSession`, `uc-core/src/lib.rs`, `step_monsters`, `Stage1Session`, `.player_id`, `WarpAim`, `pipeline.rs`, `uc-sim/src/lib.rs`, `surfaces.rs`, `camera.rs`, `main`, `src/life.rs`, `animate.rs`, `.stride`, `SimEvent`?**
  _High betweenness centrality (0.048) - this node is a cross-community bridge._