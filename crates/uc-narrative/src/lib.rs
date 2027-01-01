//! Deterministic narrative facts store, branching dialogue evaluation, and
//! Stage 2 Edgewall Prologue state director for UniqueCore.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{
    FactKey, HeroBackground, KillMethod, PlaystyleAxis, PrologueBeat, RunSeed, WalkthroughProfile,
};

/// Base contagion progression rate per second during quarantine and threshold beats.
const BASE_CONTAGION_RATE: f32 = 0.028;
/// Contagion progression multiplier for the `Medic` background.
const MEDIC_CONTAGION_RESIST: f32 = 0.78;
/// Initial FNV-1a 64-bit offset basis.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime multiplier.
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// Errors raised while loading, validating, or stepping dialogue trees.
#[derive(Error, Debug)]
pub enum NarrativeError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("RON parse error: {0}")]
    Ron(#[from] ron::error::SpannedError),
    #[error("dialogue tree '{0}' not found")]
    MissingTree(String),
    #[error("dialogue node '{0}' not found")]
    MissingNode(String),
    #[error("invalid dialogue option index {0}")]
    InvalidOption(usize),
}

/// Typed value stored inside [`FactsStore`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FactValue {
    Bool(bool),
    Int(i64),
    Text(String),
}

impl FactValue {
    /// Returns the canonical string form used by dialogue condition checks.
    pub fn as_string(&self) -> String {
        match self {
            FactValue::Bool(v) => {
                if *v {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            FactValue::Int(v) => v.to_string(),
            FactValue::Text(v) => v.clone(),
        }
    }

    fn type_tag(&self) -> u8 {
        match self {
            FactValue::Bool(_) => 1,
            FactValue::Int(_) => 2,
            FactValue::Text(_) => 3,
        }
    }
}

/// Deterministic ordered map of narrative facts driving dialogue gating and canon export.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FactsStore {
    values: BTreeMap<FactKey, FactValue>,
}

impl FactsStore {
    pub fn new() -> Self {
        Self {
            values: BTreeMap::new(),
        }
    }

    pub fn set_bool(&mut self, key: &str, val: bool) {
        self.values.insert(FactKey::new(key), FactValue::Bool(val));
    }

    pub fn set_int(&mut self, key: &str, val: i64) {
        self.values.insert(FactKey::new(key), FactValue::Int(val));
    }

    pub fn set_text(&mut self, key: &str, val: impl Into<String>) {
        self.values
            .insert(FactKey::new(key), FactValue::Text(val.into()));
    }

    pub fn get_str(&self, key: &str) -> Option<String> {
        self.values
            .get(&FactKey::new(key))
            .map(FactValue::as_string)
    }

    pub fn has_flag(&self, key: &str) -> bool {
        match self.values.get(&FactKey::new(key)) {
            Some(FactValue::Bool(b)) => *b,
            Some(FactValue::Int(i)) => *i != 0,
            Some(FactValue::Text(s)) => s == "true" || s == "1",
            None => false,
        }
    }

    pub fn to_string_map(&self) -> BTreeMap<FactKey, String> {
        self.values
            .iter()
            .map(|(k, v)| (k.clone(), v.as_string()))
            .collect()
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = FNV_OFFSET_BASIS;
        fnv_write_u64(&mut h, self.values.len() as u64);
        for (k, v) in &self.values {
            fnv_write_str(&mut h, &k.0);
            fnv_write_u8(&mut h, v.type_tag());
            match v {
                FactValue::Bool(b) => fnv_write_u8(&mut h, u8::from(*b)),
                FactValue::Int(i) => fnv_write_u64(&mut h, *i as u64),
                FactValue::Text(s) => fnv_write_str(&mut h, s),
            }
        }
        h
    }
}

/// Predicate gating whether a [`DialogueOption`] is visible and selectable.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum DialogueCondition {
    RequireFact { key: String, expected: String },
    ForbidFact { key: String },
    RequireBackground(HeroBackground),
    ForbidFlaw(String),
}

impl DialogueCondition {
    fn is_met(
        &self,
        facts: &FactsStore,
        background: HeroBackground,
        active_flaws: &BTreeSet<String>,
    ) -> bool {
        match self {
            DialogueCondition::RequireFact { key, expected } => {
                facts.get_str(key).as_deref() == Some(expected.as_str())
            }
            DialogueCondition::ForbidFact { key } => match facts.get_str(key) {
                None => true,
                Some(v) => v == "false" || v == "0",
            },
            DialogueCondition::RequireBackground(req) => background == *req,
            DialogueCondition::ForbidFlaw(flaw) => !active_flaws.contains(flaw),
        }
    }
}

/// State mutation emitted when a player selects a [`DialogueOption`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum DialogueEffect {
    SetFact { key: String, value: String },
    RecordPlaystyle { axis: PlaystyleAxis, delta: u32 },
    AdvanceBeat(PrologueBeat),
}

/// Single selectable branch within a [`DialogueNode`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DialogueOption {
    pub label_key: String,
    pub next_node: Option<String>,
    #[serde(default)]
    pub conditions: Vec<DialogueCondition>,
    #[serde(default)]
    pub effects: Vec<DialogueEffect>,
}

/// One dialogue beat spoken by an NPC with branching player options.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DialogueNode {
    pub id: String,
    pub speaker_key: String,
    pub text_key: String,
    pub options: Vec<DialogueOption>,
}

/// Directed graph of dialogue nodes keyed deterministically by node ID.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DialogueTree {
    pub id: String,
    pub entry_node: String,
    /// Where a conversation starts once it has been played through before.
    #[serde(default)]
    pub repeat_node: Option<String>,
    pub nodes: BTreeMap<String, DialogueNode>,
}

/// Collection of named dialogue trees loaded from RON.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogueBundle {
    pub trees: BTreeMap<String, DialogueTree>,
}

impl DialogueBundle {
    pub fn from_ron_str(src: &str) -> Result<Self, NarrativeError> {
        Ok(ron::from_str(src)?)
    }

    pub fn load_ron(path: &Path) -> Result<Self, NarrativeError> {
        let src = std::fs::read_to_string(path)?;
        Self::from_ron_str(&src)
    }

    /// The story file plus `edgewall_townsfolk.ron` beside it, when there is one. A tree in the
    /// story file wins over one with the same id.
    pub fn load_for_prologue(path: &Path) -> Result<Self, NarrativeError> {
        let mut bundle = Self::load_ron(path)?;
        let townsfolk = path.with_file_name("edgewall_townsfolk.ron");
        if townsfolk.exists() {
            for (id, tree) in Self::load_ron(&townsfolk)?.trees {
                bundle.trees.entry(id).or_insert(tree);
            }
        }
        Ok(bundle)
    }

    /// Validates structural integrity of all trees, node links, and localization keys.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        for (tree_key, tree) in &self.trees {
            if tree_key.trim().is_empty() || tree.id.trim().is_empty() {
                errors.push(format!(
                    "tree key '{tree_key}' or id '{}' is empty",
                    tree.id
                ));
            }
            if tree_key != &tree.id {
                errors.push(format!(
                    "tree map key '{tree_key}' does not match tree.id '{}'",
                    tree.id
                ));
            }
            if tree.entry_node.trim().is_empty() {
                errors.push(format!("tree '{tree_key}' has empty entry_node"));
            } else if !tree.nodes.contains_key(&tree.entry_node) {
                errors.push(format!(
                    "tree '{tree_key}' entry_node '{}' not found in nodes",
                    tree.entry_node
                ));
            }

            if let Some(repeat) = &tree.repeat_node
                && !tree.nodes.contains_key(repeat)
            {
                errors.push(format!(
                    "tree '{tree_key}' repeat_node '{repeat}' not found in nodes"
                ));
            }

            for (node_key, node) in &tree.nodes {
                if !node.options.iter().any(|o| o.conditions.is_empty()) {
                    errors.push(format!(
                        "tree '{tree_key}' node '{node_key}' has no reply that is always available"
                    ));
                }
                if node_key.trim().is_empty() || node.id.trim().is_empty() {
                    errors.push(format!(
                        "tree '{tree_key}' has node with empty key '{node_key}' or id '{}'",
                        node.id
                    ));
                }
                if node_key != &node.id {
                    errors.push(format!(
                        "tree '{tree_key}' node map key '{node_key}' does not match node.id '{}'",
                        node.id
                    ));
                }
                if node.speaker_key.trim().is_empty() {
                    errors.push(format!(
                        "tree '{tree_key}' node '{node_key}' has empty speaker_key"
                    ));
                }
                if node.text_key.trim().is_empty() {
                    errors.push(format!(
                        "tree '{tree_key}' node '{node_key}' has empty text_key"
                    ));
                }

                for (idx, opt) in node.options.iter().enumerate() {
                    if opt.label_key.trim().is_empty() {
                        errors.push(format!(
                            "tree '{tree_key}' node '{node_key}' option {idx} has empty label_key"
                        ));
                    }
                    if let Some(next) = &opt.next_node
                        && !tree.nodes.contains_key(next)
                    {
                        errors.push(format!(
                            "tree '{tree_key}' node '{node_key}' option {idx} links to missing node '{next}'"
                        ));
                    }
                    for cond in &opt.conditions {
                        match cond {
                            DialogueCondition::RequireFact { key, .. }
                            | DialogueCondition::ForbidFact { key }
                                if key.trim().is_empty() =>
                            {
                                errors.push(format!(
                                    "tree '{tree_key}' node '{node_key}' option {idx} has condition with empty fact key"
                                ));
                            }
                            DialogueCondition::ForbidFlaw(flaw) if flaw.trim().is_empty() => {
                                errors.push(format!(
                                    "tree '{tree_key}' node '{node_key}' option {idx} has ForbidFlaw with empty flaw id"
                                ));
                            }
                            _ => {}
                        }
                    }
                    for effect in &opt.effects {
                        if let DialogueEffect::SetFact { key, .. } = effect
                            && key.trim().is_empty()
                        {
                            errors.push(format!(
                                "tree '{tree_key}' node '{node_key}' option {idx} has SetFact with empty fact key"
                            ));
                        }
                    }
                }
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Returns all unique locale keys (`speaker_key`, `text_key`, `label_key`) in sorted order.
    pub fn collect_locale_keys(&self) -> Vec<String> {
        let mut keys = BTreeSet::new();
        for tree in self.trees.values() {
            for node in tree.nodes.values() {
                keys.insert(node.speaker_key.clone());
                keys.insert(node.text_key.clone());
                for opt in &node.options {
                    keys.insert(opt.label_key.clone());
                }
            }
        }
        keys.into_iter().collect()
    }
}

/// Returns the ordered list of options currently unlocked for `node`.
pub fn available_options<'a>(
    node: &'a DialogueNode,
    facts: &FactsStore,
    background: HeroBackground,
    active_flaws: &BTreeSet<String>,
) -> Vec<&'a DialogueOption> {
    node.options
        .iter()
        .filter(|opt| {
            opt.conditions
                .iter()
                .all(|c| c.is_met(facts, background, active_flaws))
        })
        .collect()
}

/// Selects `choice_idx` from the currently available options on `node`.
pub fn choose_option(
    node: &DialogueNode,
    facts: &FactsStore,
    background: HeroBackground,
    active_flaws: &BTreeSet<String>,
    choice_idx: usize,
) -> Result<(Option<String>, Vec<DialogueEffect>), NarrativeError> {
    let available = available_options(node, facts, background, active_flaws);
    let opt = available
        .get(choice_idx)
        .ok_or(NarrativeError::InvalidOption(choice_idx))?;
    Ok((opt.next_node.clone(), opt.effects.clone()))
}

/// Deterministic state machine tracking the six Stage 2 Edgewall Prologue beats.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PrologueDirector {
    pub beat: PrologueBeat,
    pub background: HeroBackground,
    pub facts: FactsStore,
    pub active_flaws: BTreeSet<String>,
    pub contagion_intensity: f32,
    pub rift_active: bool,
    pub rift_escalation: f32,
    pub abyss_snapshot_taken: bool,
    pub projected_to_trial: bool,
    pub profile: WalkthroughProfile,
}

impl PrologueDirector {
    /// Initializes the director at [`PrologueBeat::OrdinaryDay`] and records `bg_selected`.
    pub fn new(seed: RunSeed, background: HeroBackground) -> Self {
        let mut facts = FactsStore::new();
        facts.set_text("bg_selected", background.id_str());
        Self {
            beat: PrologueBeat::OrdinaryDay,
            background,
            facts,
            active_flaws: BTreeSet::new(),
            contagion_intensity: 0.0,
            rift_active: false,
            rift_escalation: 0.0,
            abyss_snapshot_taken: false,
            projected_to_trial: false,
            profile: WalkthroughProfile::new(seed),
        }
    }

    /// Advances monotonically forward to `next`, returning `true` if the beat changed.
    pub fn advance_to(&mut self, next: PrologueBeat) -> bool {
        if next.ordinal() <= self.beat.ordinal() {
            return false;
        }
        self.beat = next;
        if next.ordinal() >= PrologueBeat::RiftOpens.ordinal() {
            self.rift_active = true;
        }
        true
    }

    /// Smoothly ramps contagion during `QuarantineContagion` and `AbyssThreshold`.
    pub fn step_contagion(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if !matches!(
            self.beat,
            PrologueBeat::QuarantineContagion | PrologueBeat::AbyssThreshold
        ) {
            return;
        }
        let resist = if self.background == HeroBackground::Medic {
            MEDIC_CONTAGION_RESIST
        } else {
            1.0
        };
        self.contagion_intensity =
            (self.contagion_intensity + BASE_CONTAGION_RATE * resist * dt).clamp(0.0, 1.0);
    }

    /// Applies dialogue effects sequentially and deterministically.
    pub fn apply_effects(&mut self, effects: &[DialogueEffect]) {
        for effect in effects {
            match effect {
                DialogueEffect::SetFact { key, value } => match value.as_str() {
                    "true" => self.facts.set_bool(key, true),
                    "false" => self.facts.set_bool(key, false),
                    _ => self.facts.set_text(key, value.clone()),
                },
                DialogueEffect::RecordPlaystyle { axis, delta } => {
                    self.profile.record_axis(*axis, *delta);
                }
                DialogueEffect::AdvanceBeat(next) => {
                    let _ = self.advance_to(*next);
                }
            }
        }
    }

    /// Computes a deterministic FNV-1a 64-bit hash over all prologue director state.
    pub fn state_hash(&self) -> u64 {
        let mut h = FNV_OFFSET_BASIS;
        fnv_write_u8(&mut h, self.beat.ordinal());
        fnv_write_str(&mut h, self.background.id_str());
        fnv_write_u64(&mut h, self.facts.state_hash());

        fnv_write_u64(&mut h, self.active_flaws.len() as u64);
        for flaw in &self.active_flaws {
            fnv_write_str(&mut h, flaw);
        }

        fnv_write_f32(&mut h, self.contagion_intensity);
        fnv_write_u8(&mut h, u8::from(self.rift_active));
        fnv_write_f32(&mut h, self.rift_escalation);
        fnv_write_u8(&mut h, u8::from(self.abyss_snapshot_taken));
        fnv_write_u8(&mut h, u8::from(self.projected_to_trial));

        fnv_write_u64(&mut h, self.profile.seed.0);
        fnv_write_u64(&mut h, self.profile.scores.len() as u64);
        for (axis, score) in &self.profile.scores {
            fnv_write_u8(&mut h, playstyle_axis_tag(*axis));
            fnv_write_u32(&mut h, *score);
        }
        fnv_write_u64(&mut h, self.profile.kill_counts.len() as u64);
        for (method, count) in &self.profile.kill_counts {
            fnv_write_u8(&mut h, kill_method_tag(*method));
            fnv_write_u32(&mut h, *count);
        }
        h
    }
}

fn playstyle_axis_tag(axis: PlaystyleAxis) -> u8 {
    match axis {
        PlaystyleAxis::Stealth => 1,
        PlaystyleAxis::Trapcraft => 2,
        PlaystyleAxis::Deception => 3,
        PlaystyleAxis::Protection => 4,
        PlaystyleAxis::Sacrifice => 5,
    }
}

fn kill_method_tag(method: KillMethod) -> u8 {
    match method {
        KillMethod::Direct => 1,
        KillMethod::Fire => 2,
        KillMethod::FallOrCrush => 3,
        KillMethod::Unseen => 4,
        KillMethod::TrapCombo => 5,
        KillMethod::Gift => 6,
    }
}

fn fnv_write_u8(hash: &mut u64, byte: u8) {
    *hash ^= u64::from(byte);
    *hash = hash.wrapping_mul(FNV_PRIME);
}

fn fnv_write_u32(hash: &mut u64, val: u32) {
    for b in val.to_le_bytes() {
        fnv_write_u8(hash, b);
    }
}

fn fnv_write_u64(hash: &mut u64, val: u64) {
    for b in val.to_le_bytes() {
        fnv_write_u8(hash, b);
    }
}

fn fnv_write_f32(hash: &mut u64, val: f32) {
    let normalized = if val == 0.0 { 0.0 } else { val };
    fnv_write_u32(hash, normalized.to_bits());
}

fn fnv_write_str(hash: &mut u64, s: &str) {
    fnv_write_u64(hash, s.len() as u64);
    for &b in s.as_bytes() {
        fnv_write_u8(hash, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED_STAGE2_CONTRACT_KEYS: &[&str] = &[
        "dlg.heavy.again",
        "dlg.heavy.greeting",
        "dlg.heavy.opt_again",
        "dlg.heavy.opt_nod",
        "dlg.heavy.opt_shears",
        "dlg.heavy.opt_thread",
        "dlg.heavy.reply_shears",
        "dlg.heavy.reply_thread",
        "dlg.medic.again",
        "dlg.medic.greeting",
        "dlg.medic.opt_again",
        "dlg.medic.opt_and_now",
        "dlg.medic.opt_come_back",
        "dlg.medic.opt_courier_run",
        "dlg.medic.opt_good_enough",
        "dlg.medic.opt_how_long",
        "dlg.medic.opt_kar_velen",
        "dlg.medic.opt_medic_consult",
        "dlg.medic.opt_others",
        "dlg.medic.opt_own_feet",
        "dlg.medic.opt_scavenger_boots",
        "dlg.medic.opt_steady",
        "dlg.medic.opt_thanks",
        "dlg.medic.reply_collapse",
        "dlg.medic.reply_come_back",
        "dlg.medic.reply_courier",
        "dlg.medic.reply_farewell",
        "dlg.medic.reply_farewell_others",
        "dlg.medic.reply_how_long",
        "dlg.medic.reply_kar_velen",
        "dlg.medic.reply_medic",
        "dlg.medic.reply_scavenger",
        "dlg.medic.reply_steady",
        "dlg.tailor.again",
        "dlg.tailor.greeting",
        "dlg.tailor.opt_accept_quarantine",
        "dlg.tailor.opt_again",
        "dlg.tailor.opt_and_me",
        "dlg.tailor.opt_ask_rift",
        "dlg.tailor.opt_bye_ok",
        "dlg.tailor.opt_courier_corners",
        "dlg.tailor.opt_killed_stalker",
        "dlg.tailor.opt_lie_unhurt",
        "dlg.tailor.opt_medic_glove",
        "dlg.tailor.opt_people",
        "dlg.tailor.opt_refuse",
        "dlg.tailor.opt_refuse_ok",
        "dlg.tailor.opt_scavenger_salvage",
        "dlg.tailor.opt_what_now",
        "dlg.tailor.reply_bye",
        "dlg.tailor.reply_courier",
        "dlg.tailor.reply_killed",
        "dlg.tailor.reply_lie",
        "dlg.tailor.reply_medic",
        "dlg.tailor.reply_order",
        "dlg.tailor.reply_people",
        "dlg.tailor.reply_refuse",
        "dlg.tailor.reply_rift",
        "dlg.tailor.reply_scavenger",
        "dlg.watchman.again",
        "dlg.watchman.greeting",
        "dlg.watchman.opt_again",
        "dlg.watchman.opt_courier",
        "dlg.watchman.opt_default",
        "dlg.watchman.opt_leave",
        "dlg.watchman.opt_medic",
        "dlg.watchman.opt_route_ok",
        "dlg.watchman.opt_scavenger",
        "dlg.watchman.opt_song",
        "dlg.watchman.opt_stay_ok",
        "dlg.watchman.opt_turn_down",
        "dlg.watchman.opt_wall_hums",
        "dlg.watchman.opt_what_do_i_do",
        "dlg.watchman.opt_what_do_you_do",
        "dlg.watchman.opt_whistle",
        "dlg.watchman.reply_courier",
        "dlg.watchman.reply_default",
        "dlg.watchman.reply_medic",
        "dlg.watchman.reply_route",
        "dlg.watchman.reply_scavenger",
        "dlg.watchman.reply_siren",
        "dlg.watchman.reply_song",
        "dlg.watchman.reply_stay",
        "dlg.watchman.reply_wall_hums",
        "dlg.watchman.reply_whistle",
        "npc.quarantine_medic.name",
        "npc.tailor_captain.name",
        "npc.tailor_heavy.name",
        "npc.watchman.name",
    ];

    fn load_prologue_bundle() -> DialogueBundle {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/unquenched/data/dialogue/prologue_edgewall.ron");
        DialogueBundle::load_ron(&path).expect("prologue_edgewall.ron must parse")
    }

    #[test]
    fn prologue_ron_parses_and_validates() {
        let bundle = load_prologue_bundle();
        assert_eq!(bundle.validate(), Ok(()));
        assert!(bundle.trees.contains_key("watchman_intro"));
        assert!(bundle.trees.contains_key("tailor_captain_arrival"));
        assert!(bundle.trees.contains_key("quarantine_medic_exam"));
        assert!(bundle.trees.contains_key("tailor_heavy_banter"));
        assert_eq!(bundle.trees.len(), 4);

        let keys = bundle.collect_locale_keys();
        assert!(!keys.is_empty());
        let contract: BTreeSet<&str> = EXPECTED_STAGE2_CONTRACT_KEYS.iter().copied().collect();
        for key in &keys {
            assert!(!key.trim().is_empty(), "empty locale key collected");
            assert!(
                contract.contains(key.as_str()),
                "unexpected locale key outside contract: {key}"
            );
        }
        // Every dialogue key in the contract must be actively used in the bundle.
        for &required in EXPECTED_STAGE2_CONTRACT_KEYS {
            if required.starts_with("dlg.") {
                assert!(
                    keys.iter().any(|k| k == required),
                    "missing required dialogue locale key: {required}"
                );
            }
        }
    }

    #[test]
    fn background_options_filter_correctly() {
        let bundle = load_prologue_bundle();
        let watchman = &bundle.trees["watchman_intro"];
        let entry = &watchman.nodes["start"];
        let flaws = BTreeSet::new();

        for (bg, expected_special) in [
            (HeroBackground::Scavenger, "dlg.watchman.opt_scavenger"),
            (HeroBackground::Medic, "dlg.watchman.opt_medic"),
            (HeroBackground::Courier, "dlg.watchman.opt_courier"),
        ] {
            let director = PrologueDirector::new(RunSeed(7), bg);
            let opts = available_options(entry, &director.facts, bg, &flaws);
            let labels: Vec<&str> = opts.iter().map(|o| o.label_key.as_str()).collect();
            assert_eq!(
                labels,
                vec![
                    expected_special,
                    "dlg.watchman.opt_whistle",
                    "dlg.watchman.opt_default"
                ]
            );

            let (next, effects) =
                choose_option(entry, &director.facts, bg, &flaws, 0).expect("valid choice");
            assert_eq!(
                next,
                Some(format!("r_{}", bg.id_str())),
                "own answer for each past"
            );
            assert!(effects.iter().any(|e| matches!(
                e,
                DialogueEffect::SetFact { key, value }
                    if key == "met_watchman" && value == "true"
            )));
            assert!(effects.iter().any(|e| matches!(
                e,
                DialogueEffect::SetFact { key, value }
                    if key == "heard_radio_lullaby" && value == "true"
            )));
            assert!(matches!(
                choose_option(entry, &director.facts, bg, &flaws, 3),
                Err(NarrativeError::InvalidOption(3))
            ));
        }
    }

    #[test]
    fn debtor_flaw_forbids_lie_option() {
        let bundle = load_prologue_bundle();
        let tailor = &bundle.trees["tailor_captain_arrival"];
        let entry = &tailor.nodes["start"];
        let facts = FactsStore::new();

        let no_flaws = BTreeSet::new();
        let labels_unflawed: Vec<&str> =
            available_options(entry, &facts, HeroBackground::Scavenger, &no_flaws)
                .into_iter()
                .map(|o| o.label_key.as_str())
                .collect();
        assert!(labels_unflawed.contains(&"dlg.tailor.opt_lie_unhurt"));
        assert!(labels_unflawed.contains(&"dlg.tailor.opt_scavenger_salvage"));

        let mut debtor = BTreeSet::new();
        debtor.insert("price_debtor".to_string());
        let labels_flawed: Vec<&str> =
            available_options(entry, &facts, HeroBackground::Scavenger, &debtor)
                .into_iter()
                .map(|o| o.label_key.as_str())
                .collect();
        assert!(!labels_flawed.contains(&"dlg.tailor.opt_lie_unhurt"));
        assert!(labels_flawed.contains(&"dlg.tailor.opt_ask_rift"));
        assert!(labels_flawed.contains(&"dlg.tailor.opt_scavenger_salvage"));
    }

    #[test]
    fn prologue_director_monotonic_beats_and_medic_contagion_resistance() {
        let mut scavenger = PrologueDirector::new(RunSeed(42), HeroBackground::Scavenger);
        let mut medic = PrologueDirector::new(RunSeed(42), HeroBackground::Medic);

        assert_eq!(
            scavenger.facts.get_str("bg_selected").as_deref(),
            Some("scavenger")
        );
        assert_eq!(medic.facts.get_str("bg_selected").as_deref(), Some("medic"));
        assert_eq!(scavenger.beat, PrologueBeat::OrdinaryDay);
        assert!(!scavenger.rift_active);

        // No contagion ramp before QuarantineContagion.
        scavenger.step_contagion(5.0);
        assert_eq!(scavenger.contagion_intensity, 0.0);

        // Forward transition succeeds; same or backward transitions are rejected.
        assert!(scavenger.advance_to(PrologueBeat::RiftOpens));
        assert!(scavenger.rift_active);
        assert!(!scavenger.advance_to(PrologueBeat::RiftOpens));
        assert!(!scavenger.advance_to(PrologueBeat::OrdinaryDay));
        assert_eq!(scavenger.beat, PrologueBeat::RiftOpens);

        assert!(scavenger.advance_to(PrologueBeat::QuarantineContagion));
        assert!(medic.advance_to(PrologueBeat::QuarantineContagion));

        scavenger.step_contagion(1.0);
        medic.step_contagion(1.0);
        assert!((scavenger.contagion_intensity - BASE_CONTAGION_RATE).abs() < 1e-6);
        assert!(
            (medic.contagion_intensity - BASE_CONTAGION_RATE * MEDIC_CONTAGION_RESIST).abs() < 1e-6
        );
        assert!(medic.contagion_intensity < scavenger.contagion_intensity);

        // Continues ramping in AbyssThreshold and clamps at 1.0.
        assert!(scavenger.advance_to(PrologueBeat::AbyssThreshold));
        scavenger.step_contagion(100.0);
        assert_eq!(scavenger.contagion_intensity, 1.0);

        // Deterministic hash equality across identical runs.
        let mut a = PrologueDirector::new(RunSeed(99), HeroBackground::Courier);
        let mut b = PrologueDirector::new(RunSeed(99), HeroBackground::Courier);
        let effects = [
            DialogueEffect::SetFact {
                key: "met_watchman".to_string(),
                value: "true".to_string(),
            },
            DialogueEffect::RecordPlaystyle {
                axis: PlaystyleAxis::Stealth,
                delta: 2,
            },
            DialogueEffect::AdvanceBeat(PrologueBeat::RiftOpens),
        ];
        a.apply_effects(&effects);
        b.apply_effects(&effects);
        assert_eq!(a.state_hash(), b.state_hash());
        assert!(a.facts.has_flag("met_watchman"));
        assert_eq!(a.profile.scores.get(&PlaystyleAxis::Stealth), Some(&2));
    }

    #[test]
    fn facts_store_and_dialogue_end_to_end() {
        let mut facts = FactsStore::new();
        facts.set_bool("flag_on", true);
        facts.set_bool("flag_off", false);
        facts.set_int("count", 3);
        facts.set_text("label", "edgewall");

        assert!(facts.has_flag("flag_on"));
        assert!(!facts.has_flag("flag_off"));
        assert!(facts.has_flag("count"));
        assert!(!facts.has_flag("label"));
        assert_eq!(facts.get_str("flag_on").as_deref(), Some("true"));
        assert_eq!(facts.get_str("flag_off").as_deref(), Some("false"));
        assert_eq!(facts.get_str("count").as_deref(), Some("3"));
        assert_eq!(facts.get_str("label").as_deref(), Some("edgewall"));

        let str_map = facts.to_string_map();
        assert_eq!(str_map.len(), 4);

        let bundle = load_prologue_bundle();
        let mut dir = PrologueDirector::new(RunSeed(123), HeroBackground::Medic);

        // Step through all 3 dialogue trees cleanly to AbyssThreshold.
        let flow = [
            ("watchman_intro", PrologueBeat::RiftOpens),
            ("tailor_captain_arrival", PrologueBeat::QuarantineContagion),
            ("quarantine_medic_exam", PrologueBeat::AbyssThreshold),
        ];
        for (tree_id, expected_beat) in flow {
            let tree = &bundle.trees[tree_id];
            let mut node_id = tree.entry_node.clone();
            let mut lines = 0;
            loop {
                let node = &tree.nodes[&node_id];
                let (next, effects) =
                    choose_option(node, &dir.facts, dir.background, &dir.active_flaws, 0)
                        .expect("first reply valid");
                dir.apply_effects(&effects);
                lines += 1;
                assert!(lines < 12, "{tree_id} does not end");
                match next {
                    Some(id) => node_id = id,
                    None => break,
                }
            }
            assert!(lines >= 3, "{tree_id} ends without a proper exchange");
            assert_eq!(dir.beat, expected_beat);
        }

        assert!(dir.facts.has_flag("met_watchman"));
        assert!(dir.facts.has_flag("heard_radio_lullaby"));
        assert!(dir.facts.has_flag("asked_about_rift"));
        assert!(dir.facts.has_flag("met_tailors"));
        assert!(dir.facts.has_flag("contagion_diagnosed"));
        assert!(dir.facts.has_flag("ready_for_abyss"));
    }

    #[test]
    fn every_path_through_every_scene_ends_and_shows_at_most_four_replies() {
        let bundle = load_prologue_bundle();
        for bg in HeroBackground::ALL {
            let mut facts = FactsStore::new();
            // Everything the player could have noticed or done, so all replies are visible.
            facts.set_bool("saw_market_wall", true);
            facts.set_bool("killed_stalker", true);
            let flaws = BTreeSet::new();
            for tree in bundle.trees.values() {
                let mut open: Vec<(String, u32)> = vec![(tree.entry_node.clone(), 0)];
                open.extend(tree.repeat_node.clone().map(|n| (n, 0)));
                let mut reached = BTreeSet::new();
                while let Some((id, depth)) = open.pop() {
                    assert!(depth < 12, "{} loops at {id}", tree.id);
                    reached.insert(id.clone());
                    let options = available_options(&tree.nodes[&id], &facts, bg, &flaws);
                    assert!((1..=4).contains(&options.len()), "{}/{id}", tree.id);
                    open.extend(
                        options
                            .iter()
                            .filter_map(|o| o.next_node.clone())
                            .map(|n| (n, depth + 1)),
                    );
                }
                let other_pasts = tree
                    .nodes
                    .keys()
                    .filter(|id| !reached.contains(*id))
                    .all(|id| ["r_scavenger", "r_medic", "r_courier"].contains(&id.as_str()));
                assert!(other_pasts, "{} has an unreachable line", tree.id);
            }
        }
    }
}
