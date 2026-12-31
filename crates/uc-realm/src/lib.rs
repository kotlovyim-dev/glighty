//! Multi-world realm registry, Rift snapshots into the Abyss, Trial consciousness
//! projection, and persistent `SoulBridge` transfer state.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{FactKey, RiftCategory, SkillId, Vec3, WalkthroughProfile, WorldId};
use uc_destruct::DestructionJournal;
use uc_ecs::World;

/// Lifecycle state of a simulation realm.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RealmState {
    Active,
    BackgroundLowHz,
    FrozenSnapshot,
}

/// Narrative/cosmological category of a realm.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RealmKind {
    Reality,
    Abyss,
    Trial,
}

/// Typed links connecting worlds inside UniqueCore.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum WorldLink {
    RiftPortal {
        from: WorldId,
        to: WorldId,
        category: RiftCategory,
        anchor: Vec3,
    },
    TrialLink {
        host: WorldId,
        trial: WorldId,
        package_id: String,
    },
    CanonOverlayLink {
        active_world: WorldId,
        replay_id: String,
    },
    SeamGate {
        a: WorldId,
        b: WorldId,
        bidirectional: bool,
    },
}

/// Persistent player identity/state bridged across Reality, Trials, and Abyss fortresses.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SoulBridge {
    pub facts: BTreeMap<FactKey, String>,
    pub death_cracks: u32,
    pub cores_absorbed: u32,
    pub profile: WalkthroughProfile,
    pub active_skills: Vec<SkillId>,
}

/// Hosted realm instance pairing ECS state with its persistent destruction scars.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RealmInstance {
    pub state: RealmState,
    pub kind: RealmKind,
    pub spec_name: String,
    pub world: World,
    pub journal: DestructionJournal,
}

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum RealmError {
    #[error("realm {0:?} not found")]
    NotFound(WorldId),
}

/// Kernel registry hosting multiple concurrent `RealmInstance`s and their inter-world links.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RealmRegistry {
    next_id: u32,
    pub realms: BTreeMap<WorldId, RealmInstance>,
    pub links: Vec<WorldLink>,
    pub soul_bridge: Option<SoulBridge>,
}

impl RealmRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            realms: BTreeMap::new(),
            links: Vec::new(),
            soul_bridge: None,
        }
    }

    pub fn allocate_id(&mut self) -> WorldId {
        let id = WorldId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub fn register(&mut self, mut instance: RealmInstance) -> WorldId {
        let id = instance.world.id;
        if id.0 >= self.next_id {
            self.next_id = id.0.saturating_add(1);
        }
        instance.world.id = id;
        self.realms.insert(id, instance);
        id
    }

    pub fn get(&self, id: WorldId) -> Option<&RealmInstance> {
        self.realms.get(&id)
    }

    pub fn get_mut(&mut self, id: WorldId) -> Option<&mut RealmInstance> {
        self.realms.get_mut(&id)
    }

    /// Clones a Reality zone and its `DestructionJournal` scars into a newly spawned Abyss realm.
    pub fn snapshot_to_abyss(
        &mut self,
        source: WorldId,
        new_name: &str,
        category: RiftCategory,
        anchor: Vec3,
    ) -> Result<WorldId, RealmError> {
        let cloned = {
            let src = self.realms.get(&source).ok_or(RealmError::NotFound(source))?;
            let new_id = WorldId(self.next_id);
            self.next_id = self.next_id.saturating_add(1);
            let instance = RealmInstance {
                state: RealmState::FrozenSnapshot,
                kind: RealmKind::Abyss,
                spec_name: new_name.to_string(),
                world: src.world.clone_as_world(new_id),
                journal: src.journal.clone(),
            };
            (new_id, instance)
        };
        let (new_id, instance) = cloned;
        self.realms.insert(new_id, instance);
        self.links.push(WorldLink::RiftPortal {
            from: source,
            to: new_id,
            category,
            anchor,
        });
        Ok(new_id)
    }

    /// Suspends `host` (`FrozenSnapshot`) and activates an isolated Trial world with `SoulBridge`.
    pub fn project_to_trial(
        &mut self,
        host: WorldId,
        mut trial_world: RealmInstance,
        package_id: &str,
        soul_bridge: SoulBridge,
    ) -> Result<WorldId, RealmError> {
        if let Some(host_realm) = self.realms.get_mut(&host) {
            host_realm.state = RealmState::FrozenSnapshot;
        } else {
            return Err(RealmError::NotFound(host));
        }

        let trial_id = self.allocate_id();
        trial_world.world = trial_world.world.clone_as_world(trial_id);
        trial_world.kind = RealmKind::Trial;
        trial_world.state = RealmState::Active;
        self.realms.insert(trial_id, trial_world);
        self.soul_bridge = Some(soul_bridge);
        self.links.push(WorldLink::TrialLink {
            host,
            trial: trial_id,
            package_id: package_id.to_string(),
        });
        Ok(trial_id)
    }
}

impl Default for RealmRegistry {
    fn default() -> Self {
        Self::new()
    }
}
