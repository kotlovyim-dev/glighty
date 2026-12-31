//! Structural integrity, cycle-safe cascading `SupportGraph`, and persistent `DestructionJournal`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use uc_core::KillMethod;

/// Material classification governing monster smash thresholds and trap interactions.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MaterialClass {
    Wood,
    BrittleStone,
    RustedIron,
    Chain,
    RopeAnchor,
    OilBarrel,
}

/// Source tagged on every collapse event so loot/verdict systems know how a kill happened.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CausalSource {
    PlayerTrap,
    Fire,
    MonsterSmash,
    Gravity,
}

impl CausalSource {
    pub fn to_kill_method(self) -> KillMethod {
        match self {
            CausalSource::PlayerTrap => KillMethod::TrapCombo,
            CausalSource::Fire => KillMethod::Fire,
            CausalSource::MonsterSmash => KillMethod::Direct,
            CausalSource::Gravity => KillMethod::FallOrCrush,
        }
    }
}

/// Blueprint specification for a destructible prop or structural anchor.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DestructibleSpec {
    pub id: String,
    pub material: MaterialClass,
    pub structural_hp: f32,
    pub impulse_threshold: f32,
    pub flammability: f32,
}

/// Emitted whenever a node breaks directly or collapses from losing its support.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CollapseEvent {
    pub node_id: String,
    pub material: MaterialClass,
    pub cause: CausalSource,
    pub cascaded_from: Option<String>,
}

/// Persistent log of destroyed nodes for save/load and Abyssal zone snapshots.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DestructionJournal {
    pub events: Vec<CollapseEvent>,
    broken_ids: BTreeSet<String>,
}

impl DestructionJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, event: CollapseEvent) {
        self.broken_ids.insert(event.node_id.clone());
        self.events.push(event);
    }

    pub fn is_broken(&self, id: &str) -> bool {
        self.broken_ids.contains(id)
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct SupportNode {
    spec: DestructibleSpec,
    remaining_hp: f32,
    broken: bool,
    /// Nodes that collapse when this node breaks.
    supports: BTreeSet<String>,
}

/// Directed load-bearing dependency graph (`supporter -> supported`).
/// Handles cycles safely via explicit `broken` checks and a visited set.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SupportGraph {
    nodes: BTreeMap<String, SupportNode>,
}

impl SupportGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_node(&mut self, spec: DestructibleSpec) {
        let hp = spec.structural_hp.max(0.0);
        let id = spec.id.clone();
        self.nodes.insert(
            id,
            SupportNode {
                spec,
                remaining_hp: hp,
                broken: false,
                supports: BTreeSet::new(),
            },
        );
    }

    /// Declares that `supporter` holds up `supported`. Breaking `supporter` cascades to `supported`.
    pub fn add_support_edge(&mut self, supporter: &str, supported: &str) -> bool {
        if !self.nodes.contains_key(supporter) || !self.nodes.contains_key(supported) {
            return false;
        }
        if let Some(node) = self.nodes.get_mut(supporter) {
            node.supports.insert(supported.to_string());
            true
        } else {
            false
        }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_broken(&self, id: &str) -> bool {
        self.nodes.get(id).is_some_and(|n| n.broken)
    }

    /// Applies damage to `id`. If HP reaches 0, triggers a deterministic BFS cascade.
    pub fn apply_damage(
        &mut self,
        id: &str,
        damage: f32,
        cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        let should_break = match self.nodes.get_mut(id) {
            Some(node) if !node.broken => {
                node.remaining_hp = (node.remaining_hp - damage.max(0.0)).max(0.0);
                node.remaining_hp == 0.0
            }
            _ => return Vec::new(),
        };
        if should_break {
            self.cascade_break(id, cause, journal)
        } else {
            Vec::new()
        }
    }

    /// Immediately severs/breaks `id` (e.g., cutting a rope anchor) and cascades deterministically.
    pub fn sever_node(
        &mut self,
        id: &str,
        cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        match self.nodes.get(id) {
            Some(node) if !node.broken => self.cascade_break(id, cause, journal),
            _ => Vec::new(),
        }
    }

    fn cascade_break(
        &mut self,
        root_id: &str,
        root_cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        let mut emitted = Vec::new();
        let mut queue: VecDeque<(String, CausalSource, Option<String>)> = VecDeque::new();
        let mut queued: BTreeSet<String> = BTreeSet::new();

        queue.push_back((root_id.to_string(), root_cause, None));
        queued.insert(root_id.to_string());

        while let Some((current_id, cause, cascaded_from)) = queue.pop_front() {
            let (material, dependents) = match self.nodes.get_mut(&current_id) {
                Some(node) if !node.broken => {
                    node.remaining_hp = 0.0;
                    node.broken = true;
                    let deps: Vec<String> = node.supports.iter().cloned().collect();
                    (node.spec.material, deps)
                }
                _ => continue,
            };

            let ev = CollapseEvent {
                node_id: current_id.clone(),
                material,
                cause,
                cascaded_from,
            };
            journal.record(ev.clone());
            emitted.push(ev);

            for dep in dependents {
                if queued.insert(dep.clone()) {
                    queue.push_back((dep, CausalSource::Gravity, Some(current_id.clone())));
                }
            }
        }
        emitted
    }
}
