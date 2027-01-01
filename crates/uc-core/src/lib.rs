//! UniqueCore foundational types, deterministic clock/RNG, capability traits,
//! event bus, domain scales for *The Unquenched*, and Remnant drop mathematics.

use std::collections::BTreeMap;

pub use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use rand::{RngCore, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

/// Fixed simulation timestep (60 Hz).
pub const FIXED_DT: f32 = 1.0 / 60.0;

/// Identifier for a simulation realm/world instance.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorldId(pub u32);

/// Generational entity handle scoped to a specific [`WorldId`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId {
    pub world: WorldId,
    pub index: u32,
    pub generation: u32,
}

/// Stable identifier for a named zone within a world.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ZoneId(pub String);

impl ZoneId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// Stable identifier for a skill blueprint.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillId(pub String);

impl SkillId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// Stable key for a narrative fact recorded in `SoulBridge` / Canon checks.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactKey(pub String);

impl FactKey {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// Deterministic root seed for a playthrough run.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunSeed(pub u64);

/// Explicit capability trait for reading simulation time without OS globals.
pub trait ClockService {
    fn tick(&self) -> u64;
    fn fixed_dt(&self) -> f32;
    fn elapsed_secs(&self) -> f64;
}

/// Explicit capability trait for deterministic randomness.
pub trait RngService {
    fn next_u64(&mut self) -> u64;
    fn next_f32(&mut self) -> f32;
}

/// Deterministic fixed-step simulation clock (60 Hz).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct FixedClock {
    pub tick: u64,
}

impl FixedClock {
    pub fn new() -> Self {
        Self { tick: 0 }
    }

    pub fn advance(&mut self) {
        self.tick = self.tick.saturating_add(1);
    }
}

impl Default for FixedClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockService for FixedClock {
    fn tick(&self) -> u64 {
        self.tick
    }

    fn fixed_dt(&self) -> f32 {
        FIXED_DT
    }

    fn elapsed_secs(&self) -> f64 {
        self.tick as f64 * (FIXED_DT as f64)
    }
}

/// Deterministic PRNG backed by ChaCha8 with reproducible substream derivation.
#[derive(Clone, Debug)]
pub struct DeterministicRng {
    seed: u64,
    rng: ChaCha8Rng,
}

impl DeterministicRng {
    pub fn new(seed: RunSeed) -> Self {
        Self {
            seed: seed.0,
            rng: ChaCha8Rng::seed_from_u64(seed.0),
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Derives an independent deterministic substream via SplitMix64 mixing.
    pub fn derive_stream(&self, salt: u64) -> Self {
        let mixed = splitmix64(self.seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        Self::new(RunSeed(mixed))
    }
}

impl RngService for DeterministicRng {
    fn next_u64(&mut self) -> u64 {
        self.rng.next_u64()
    }

    fn next_f32(&mut self) -> f32 {
        let bits = self.rng.next_u32() >> 8;
        bits as f32 / ((1u32 << 24) as f32)
    }
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Cross-system deterministic simulation event bus entry.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum SimEvent {
    SoundImpulse {
        world: WorldId,
        origin: Vec3,
        loudness: f32,
        source: Option<EntityId>,
    },
    DestructionOccurred {
        world: WorldId,
        node_id: String,
        origin: Vec3,
        cause: String,
    },
    SkillBeatFired {
        world: WorldId,
        skill: SkillId,
        beat: String,
        power: f32,
    },
    RealmTransition {
        from: WorldId,
        to: WorldId,
        reason: String,
    },
}

/// Rift severity category (I–VII).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum RiftCategory {
    Scratch = 1,
    Wound = 2,
    Rend = 3,
    Chasm = 4,
    Agony = 5,
    Eclipse = 6,
    TheEnd = 7,
}

impl RiftCategory {
    pub fn rank_value(self) -> u8 {
        self as u8
    }
}

/// Monster intelligence tier (I–VII), orthogonal to raw RiftCategory power.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum MonsterIntel {
    Drone = 1,
    Beast = 2,
    Stalker = 3,
    Deceiver = 4,
    Warlord = 5,
    Overlord = 6,
    TheNameless = 7,
}

impl MonsterIntel {
    pub fn rank_value(self) -> u8 {
        self as u8
    }
}

/// Human Awakened / Tailor rank (I–VII).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum HumanRank {
    Spark = 1,
    Ember = 2,
    Flame = 3,
    Crucible = 4,
    Dawn = 5,
    Star = 6,
    Sun = 7,
}

impl HumanRank {
    pub fn rank_value(self) -> u8 {
        self as u8
    }
}

/// Gift power tier (I–VII).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum GiftTier {
    Whisper = 1,
    Murmur = 2,
    Voice = 3,
    Call = 4,
    Hymn = 5,
    Testament = 6,
    Absolute = 7,
}

impl GiftTier {
    pub fn rank_value(self) -> u8 {
        self as u8
    }
}

/// How a monster died; determines the synthesized Remnant affix.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KillMethod {
    Direct,
    Fire,
    FallOrCrush,
    Unseen,
    TrapCombo,
    Gift,
}

impl KillMethod {
    pub fn affix_tag(self) -> &'static str {
        match self {
            KillMethod::Direct => "raw",
            KillMethod::Fire => "ember_burn",
            KillMethod::FallOrCrush => "weight",
            KillMethod::Unseen => "silence",
            KillMethod::TrapCombo => "snare",
            KillMethod::Gift => "ember_echo",
        }
    }
}

/// Playstyle behavioral axes tracked across a walkthrough.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaystyleAxis {
    Stealth,
    Trapcraft,
    Deception,
    Protection,
    Sacrifice,
}

impl PlaystyleAxis {
    pub const ALL: [PlaystyleAxis; 5] = [
        PlaystyleAxis::Stealth,
        PlaystyleAxis::Trapcraft,
        PlaystyleAxis::Deception,
        PlaystyleAxis::Protection,
        PlaystyleAxis::Sacrifice,
    ];
}

/// Supported localization codes (`En` is primary and fallback).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Locale {
    En,
    Uk,
}

/// Cumulative behavioral telemetry driving Verdict, SkillForge, and Director variance.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WalkthroughProfile {
    pub seed: RunSeed,
    pub scores: BTreeMap<PlaystyleAxis, u32>,
    pub kill_counts: BTreeMap<KillMethod, u32>,
}

impl WalkthroughProfile {
    pub fn new(seed: RunSeed) -> Self {
        let mut scores = BTreeMap::new();
        for axis in PlaystyleAxis::ALL {
            scores.insert(axis, 0);
        }
        Self {
            seed,
            scores,
            kill_counts: BTreeMap::new(),
        }
    }

    pub fn record_axis(&mut self, axis: PlaystyleAxis, delta: u32) {
        let entry = self.scores.entry(axis).or_insert(0);
        *entry = entry.saturating_add(delta);
    }

    pub fn record_kill(&mut self, method: KillMethod) {
        let entry = self.kill_counts.entry(method).or_insert(0);
        *entry = entry.saturating_add(1);
    }

    /// Returns the top-2 playstyle axes deterministically (tie-breaking by enum order).
    pub fn top_two_axes(&self) -> (PlaystyleAxis, PlaystyleAxis) {
        let mut ordered: Vec<(PlaystyleAxis, u32)> = PlaystyleAxis::ALL
            .into_iter()
            .map(|a| (a, *self.scores.get(&a).unwrap_or(&0)))
            .collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        (ordered[0].0, ordered[1].0)
    }
}

/// Deterministic Remnant loot computation matching *The Unquenched* design table.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RemnantRoll {
    pub rift_power: RiftCategory,
    pub intel: MonsterIntel,
    pub is_heart_of_rift: bool,
    pub consecutive_misses: u32,
    pub kill_method: KillMethod,
}

/// Computed outcome of a [`RemnantRoll`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RemnantOutcome {
    pub power: f32,
    pub trait_slots: u8,
    pub has_unique_trait: bool,
    pub drop_chance: f32,
    pub dropped: bool,
    pub affix_tag: &'static str,
}

impl RemnantRoll {
    /// Base power: `10 * P * (1 + 0.15 * (I - 1))`.
    pub fn power(&self) -> f32 {
        let p = self.rift_power.rank_value() as f32;
        let i = self.intel.rank_value() as f32;
        10.0 * p * (1.0 + 0.15 * (i - 1.0))
    }

    /// Trait slots: I-II -> 0, III-IV -> 1, V-VI -> 2, VII -> 3 (with 1 unique).
    pub fn trait_slots(&self) -> (u8, bool) {
        match self.intel.rank_value() {
            1..=2 => (0, false),
            3..=4 => (1, false),
            5..=6 => (2, false),
            _ => (3, true),
        }
    }

    /// Drop probability clamped to [0.0, 1.0]: `0.20 + 0.05 * I + 0.05 * misses` (`1.0` for Heart).
    pub fn drop_chance(&self) -> f32 {
        if self.is_heart_of_rift {
            return 1.0;
        }
        let base = 0.20 + 0.05 * (self.intel.rank_value() as f32);
        let pity = 0.05 * (self.consecutive_misses as f32);
        (base + pity).clamp(0.0, 1.0)
    }

    /// Evaluates the roll using an explicit deterministic RNG capability.
    pub fn evaluate(&self, rng: &mut impl RngService) -> RemnantOutcome {
        let chance = self.drop_chance();
        let dropped = self.is_heart_of_rift || rng.next_f32() < chance;
        let (trait_slots, has_unique_trait) = self.trait_slots();
        RemnantOutcome {
            power: self.power(),
            trait_slots,
            has_unique_trait,
            drop_chance: chance,
            dropped,
            affix_tag: self.kill_method.affix_tag(),
        }
    }
}

/// Phase 1 creature archetype distinguishing senses and AI behavior.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MonsterKind {
    Drone,
    Stalker,
}

/// High-level monster alertness state driving behavior and adaptive music.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertState {
    Calm,
    Suspicious,
    Searching,
    Chasing,
    Staggered,
    Dead,
}

/// Adaptive music state with smooth crossfading and proximity silence ducking.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MusicState {
    Calm,
    Suspicion,
    Chase,
    Relief,
    Death,
    /// Murmur, cups and a small radio in a café.
    Cafe,
    /// An ordinary street by day: birds, a far tram, people.
    Street,
    /// Almost nothing, right before something terrible.
    Hush,
    /// A crowd running and shouting.
    Panic,
}

/// The part of the prologue that is playing, as music. Each slot may have its own track.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MusicSlot {
    Cafe,
    SmallOne,
    Rift,
    Run,
    Hide,
    SafeRoom,
    Trap,
    Chase,
    Tailors,
    Threshold,
}

impl MusicSlot {
    pub const ALL: [MusicSlot; 10] = [
        MusicSlot::Cafe,
        MusicSlot::SmallOne,
        MusicSlot::Rift,
        MusicSlot::Run,
        MusicSlot::Hide,
        MusicSlot::SafeRoom,
        MusicSlot::Trap,
        MusicSlot::Chase,
        MusicSlot::Tailors,
        MusicSlot::Threshold,
    ];

    /// Name of the track without its ending, such as `01_cafe`.
    pub fn file_stem(self) -> &'static str {
        match self {
            MusicSlot::Cafe => "01_cafe",
            MusicSlot::SmallOne => "02_small_one",
            MusicSlot::Rift => "03_rift",
            MusicSlot::Run => "04_run",
            MusicSlot::Hide => "05_hide",
            MusicSlot::SafeRoom => "06_safe_room",
            MusicSlot::Trap => "07_trap",
            MusicSlot::Chase => "08_chase",
            MusicSlot::Tailors => "09_tailors",
            MusicSlot::Threshold => "10_threshold",
        }
    }
}

/// Ground/prop surface material controlling footstep audio and flammability cues.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SurfaceKind {
    Stone,
    Wood,
    Oil,
    Puddle,
}

/// Something that just happened, for the camera and the effects. Never read by the simulation.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum VisualEventKind {
    StrikeSwing,
    StrikeHit,
    Kill,
    /// `from` is where the blow came from.
    PlayerHurt {
        from: Vec3,
    },
    BellThrown,
    PickUp,
    Pour,
    Ignite,
    DoorOpened,
    DoorSlam,
    DoorSmashed,
    MonsterNoticed,
    StalkerStep,
    /// A key turned in a lock or a switch thrown.
    TurnKey,
    /// Something heavy shoved across the floor.
    PushHeavy,
    /// Somebody on the ground is helped up.
    HelpUp,
    /// Somebody says thank you; the position is that person's.
    Thank,
}

/// One entry of `Stage1Session::visual_events`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct VisualEvent {
    /// Grows by one with every event, so a reader knows which ones are new.
    pub seq: u32,
    pub kind: VisualEventKind,
    pub position: Vec3,
    /// 0 to 1: how hard it should be felt.
    pub strength: f32,
}

/// Something the player can carry in the prologue. There is no inventory screen.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKind {
    Key,
    Fuse,
    OilCan,
    Cloth,
    Bell,
    Bandage,
}

/// What a person is doing with their body right now. The simulation sets it, animation shows it.
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum Activity {
    /// Standing or walking, whichever the speed says.
    #[default]
    Free,
    /// Sitting on a chair, resting or eating.
    Sit,
    /// Sitting and lifting a cup now and then.
    SitDrink,
    /// Sitting and talking with the hands.
    SitTalk,
    /// Behind a counter: wiping, pouring.
    Serve,
    /// Standing and talking to somebody.
    Chat,
    /// Sweeping with a broom.
    Sweep,
    /// Frozen, looking at the danger.
    Stare,
    /// Running for their life, arms up at times.
    Panic,
    /// Crouched with the head covered.
    Cower,
    /// Aiming and firing or thrusting at a monster.
    Fight,
    /// Knocked down.
    Down,
}

/// Run outcome state for a playable stage.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GameOutcome {
    Playing,
    Victory,
    Defeated,
}

/// Equipment slot for synthesized Remnants.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RemnantSlot {
    Weapon,
    Armor,
    Charm,
}

/// Discrete 3D sound cue emitted by simulation systems into `AudioSink`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AudioCue {
    FootstepStone,
    FootstepWood,
    BellRing,
    OilIgnite,
    FireCrackle,
    RopeSnap,
    LogCrash,
    CrateSmash,
    MonsterSniff,
    MonsterGrowl,
    PlayerStrike,
    PlayerHit,
    RemnantStitch,
    GateOpen,
    RadioLullaby,
    SirenAlarm,
    RiftTearOpen,
    TailorStitch,
    HeartbeatContagion,
    DialogueClick,
    /// Cups trembling on their saucers.
    CupRattle,
    /// A burning street or a big fire, about 2.6 s; repeat it every 2 s for a steady blaze.
    FireRoar,
    /// The player has done what a tutorial card asked. Played by the window, not the simulation.
    TutorialDone,
    /// Black bars of a cinematic moment sliding. Played by the window, not the simulation.
    BarsWhoosh,
    /// A foot on glazed tiles or lino.
    FootstepTile,
    /// A foot on sheet steel.
    FootstepMetal,
    /// Straps, buckles and tools knocking about on a running person.
    GearRattle,
    /// One tired breath out and in.
    Breath,
    DoorOpen,
    DoorSlam,
    PaperTurn,
    /// A drop falling into water.
    Drip,
    FarThud,
    FarScream,
}

/// Playable prologue background determining starting perk and dialogue choices.
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum HeroBackground {
    #[default]
    Scavenger,
    Medic,
    Courier,
}

impl HeroBackground {
    pub const ALL: [HeroBackground; 3] = [
        HeroBackground::Scavenger,
        HeroBackground::Medic,
        HeroBackground::Courier,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            HeroBackground::Scavenger => "scavenger",
            HeroBackground::Medic => "medic",
            HeroBackground::Courier => "courier",
        }
    }

    pub fn from_id_str(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "scavenger" => Some(HeroBackground::Scavenger),
            "medic" => Some(HeroBackground::Medic),
            "courier" => Some(HeroBackground::Courier),
            _ => None,
        }
    }

    pub fn locale_name_key(self) -> &'static str {
        match self {
            HeroBackground::Scavenger => "bg.scavenger.name",
            HeroBackground::Medic => "bg.medic.name",
            HeroBackground::Courier => "bg.courier.name",
        }
    }

    pub fn locale_desc_key(self) -> &'static str {
        match self {
            HeroBackground::Scavenger => "bg.scavenger.desc",
            HeroBackground::Medic => "bg.medic.desc",
            HeroBackground::Courier => "bg.courier.desc",
        }
    }
}

/// Six sequential narrative beats of the Edgewall Prologue (Stage 2).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrologueBeat {
    OrdinaryDay,
    RiftOpens,
    StalkerChase,
    TailorsArrive,
    QuarantineContagion,
    AbyssThreshold,
}

impl PrologueBeat {
    pub fn ordinal(self) -> u8 {
        match self {
            PrologueBeat::OrdinaryDay => 0,
            PrologueBeat::RiftOpens => 1,
            PrologueBeat::StalkerChase => 2,
            PrologueBeat::TailorsArrive => 3,
            PrologueBeat::QuarantineContagion => 4,
            PrologueBeat::AbyssThreshold => 5,
        }
    }

    pub fn locale_key(self) -> &'static str {
        match self {
            PrologueBeat::OrdinaryDay => "beat.ordinary_day",
            PrologueBeat::RiftOpens => "beat.rift_opens",
            PrologueBeat::StalkerChase => "beat.stalker_chase",
            PrologueBeat::TailorsArrive => "beat.tailors_arrive",
            PrologueBeat::QuarantineContagion => "beat.quarantine_contagion",
            PrologueBeat::AbyssThreshold => "beat.abyss_threshold",
        }
    }
}

/// Named NPC archetypes appearing in Stage 2 Edgewall Prologue.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NpcRole {
    Watchman,
    TailorCaptain,
    TailorHeavy,
    QuarantineMedic,
}

impl NpcRole {
    pub fn default_mesh_asset(self) -> &'static str {
        match self {
            NpcRole::Watchman => "watchman",
            NpcRole::TailorCaptain => "tailor_captain",
            NpcRole::TailorHeavy => "tailor_heavy",
            NpcRole::QuarantineMedic => "quarantine_medic",
        }
    }

    pub fn locale_name_key(self) -> &'static str {
        match self {
            NpcRole::Watchman => "npc.watchman.name",
            NpcRole::TailorCaptain => "npc.tailor_captain.name",
            NpcRole::TailorHeavy => "npc.tailor_heavy.name",
            NpcRole::QuarantineMedic => "npc.quarantine_medic.name",
        }
    }
}

/// Accessibility preferences gating flash intensity and camera shake.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessibilityConfig {
    pub reduced_flash: bool,
    pub screen_shake: bool,
}

impl Default for AccessibilityConfig {
    fn default() -> Self {
        Self {
            reduced_flash: false,
            screen_shake: true,
        }
    }
}
