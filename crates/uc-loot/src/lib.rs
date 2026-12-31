//! Cores, Remnant inventory, pity counter, and kill-method item synthesis.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uc_core::{KillMethod, MonsterIntel, RemnantRoll, RemnantSlot, RiftCategory, RngService};

/// Core saturation gained per Rift category rank when absorbing a monster Core.
const CORE_GAIN_PER_RANK_PCT: f32 = 8.0;

/// Synthesized Remnant equipment piece dropped by a defeated monster.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RemnantItem {
    pub id: String,
    pub name_key: String,
    pub slot: RemnantSlot,
    pub power: f32,
    pub trait_slots: u8,
    pub has_unique_trait: bool,
    pub affix_tag: String,
    pub kill_method: KillMethod,
}

/// Loot outcome resolved immediately upon defeating a monster.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KillLootResult {
    pub core_gain_pct: f32,
    pub remnant: Option<RemnantItem>,
}

/// Player Core absorption state, pity counter, and Remnant equipment inventory.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct LootInventory {
    pub cores_absorbed: u32,
    pub core_saturation_pct: f32,
    pub consecutive_misses: u32,
    pub equipped: BTreeMap<RemnantSlot, RemnantItem>,
    pub backpack: Vec<RemnantItem>,
    next_item_seq: u32,
}

impl LootInventory {
    /// Creates an empty loot inventory with zero absorbed Cores and zero pity misses.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves Core absorption and deterministic Remnant drop synthesis for a monster kill.
    pub fn resolve_monster_kill(
        &mut self,
        rift_power: RiftCategory,
        intel: MonsterIntel,
        is_heart_of_rift: bool,
        kill_method: KillMethod,
        rng: &mut impl RngService,
    ) -> KillLootResult {
        self.cores_absorbed = self.cores_absorbed.saturating_add(1);
        let prev_saturation = self.core_saturation_pct;
        let raw_gain = CORE_GAIN_PER_RANK_PCT * (rift_power.rank_value() as f32);
        self.core_saturation_pct = (prev_saturation + raw_gain).clamp(0.0, 100.0);
        let core_gain_pct = self.core_saturation_pct - prev_saturation;

        let outcome = RemnantRoll {
            rift_power,
            intel,
            is_heart_of_rift,
            consecutive_misses: self.consecutive_misses,
            kill_method,
        }
        .evaluate(rng);

        let remnant = if outcome.dropped {
            self.consecutive_misses = 0;
            let slot = match rng.next_u64() % 3 {
                0 => RemnantSlot::Weapon,
                1 => RemnantSlot::Armor,
                _ => RemnantSlot::Charm,
            };
            let seq = self.next_item_seq;
            self.next_item_seq = self.next_item_seq.saturating_add(1);
            Some(RemnantItem {
                id: format!("remnant_{seq:04}"),
                name_key: slot_name_key(slot).to_string(),
                slot,
                power: outcome.power,
                trait_slots: outcome.trait_slots,
                has_unique_trait: outcome.has_unique_trait,
                affix_tag: outcome.affix_tag.to_string(),
                kill_method,
            })
        } else {
            self.consecutive_misses = self.consecutive_misses.saturating_add(1);
            None
        };

        KillLootResult {
            core_gain_pct,
            remnant,
        }
    }

    /// Equips a Remnant into its slot, moving any displaced item into the backpack and returning it.
    pub fn equip(&mut self, item: RemnantItem) -> Option<RemnantItem> {
        let displaced = self.equipped.insert(item.slot, item);
        if let Some(ref prev) = displaced {
            self.backpack.push(prev.clone());
        }
        displaced
    }

    /// Returns the total number of Remnants held across equipped slots and backpack.
    pub fn total_collected(&self) -> usize {
        self.equipped.len() + self.backpack.len()
    }
}

fn slot_name_key(slot: RemnantSlot) -> &'static str {
    match slot {
        RemnantSlot::Weapon => "remnant.slot.weapon",
        RemnantSlot::Armor => "remnant.slot.armor",
        RemnantSlot::Charm => "remnant.slot.charm",
    }
}

#[cfg(test)]
mod tests {
    use uc_core::{DeterministicRng, RunSeed};

    use super::*;

    struct FixedRng {
        next_f32_val: f32,
        next_u64_val: u64,
    }

    impl RngService for FixedRng {
        fn next_u64(&mut self) -> u64 {
            let v = self.next_u64_val;
            self.next_u64_val = self.next_u64_val.wrapping_add(1);
            v
        }

        fn next_f32(&mut self) -> f32 {
            self.next_f32_val
        }
    }

    #[test]
    fn pity_counter_increments_on_miss_and_resets_on_drop() {
        let mut inv = LootInventory::new();
        let mut miss_rng = FixedRng {
            next_f32_val: 0.99,
            next_u64_val: 0,
        };

        let first = inv.resolve_monster_kill(
            RiftCategory::Scratch,
            MonsterIntel::Drone,
            false,
            KillMethod::Direct,
            &mut miss_rng,
        );
        assert!(first.remnant.is_none());
        assert_eq!(inv.consecutive_misses, 1);
        assert_eq!(inv.cores_absorbed, 1);
        assert!((inv.core_saturation_pct - 8.0).abs() < 1e-5);
        assert!((first.core_gain_pct - 8.0).abs() < 1e-5);

        let second = inv.resolve_monster_kill(
            RiftCategory::Wound,
            MonsterIntel::Stalker,
            false,
            KillMethod::Direct,
            &mut miss_rng,
        );
        assert!(second.remnant.is_none());
        assert_eq!(inv.consecutive_misses, 2);
        assert_eq!(inv.cores_absorbed, 2);
        assert!((inv.core_saturation_pct - 24.0).abs() < 1e-5);

        let mut drop_rng = FixedRng {
            next_f32_val: 0.01,
            next_u64_val: 1,
        };
        let third = inv.resolve_monster_kill(
            RiftCategory::Scratch,
            MonsterIntel::Drone,
            false,
            KillMethod::Direct,
            &mut drop_rng,
        );
        let item = third.remnant.expect("drop should succeed");
        assert_eq!(inv.consecutive_misses, 0);
        assert_eq!(item.slot, RemnantSlot::Armor);
        assert_eq!(item.name_key, "remnant.slot.armor");
        assert_eq!(item.id, "remnant_0000");
    }

    #[test]
    fn heart_of_rift_always_drops_and_saturates_clamped() {
        let mut inv = LootInventory::new();
        inv.core_saturation_pct = 96.0;
        let mut rng = FixedRng {
            next_f32_val: 0.9999,
            next_u64_val: 2,
        };

        let result = inv.resolve_monster_kill(
            RiftCategory::Eclipse,
            MonsterIntel::TheNameless,
            true,
            KillMethod::Gift,
            &mut rng,
        );
        let item = result.remnant.expect("heart of rift must always drop");
        assert_eq!(item.slot, RemnantSlot::Charm);
        assert_eq!(item.name_key, "remnant.slot.charm");
        assert_eq!(item.trait_slots, 3);
        assert!(item.has_unique_trait);
        assert_eq!(inv.consecutive_misses, 0);
        assert!((inv.core_saturation_pct - 100.0).abs() < 1e-5);
        assert!((result.core_gain_pct - 4.0).abs() < 1e-5);
    }

    #[test]
    fn kill_methods_map_to_expected_affix_tags() {
        let mut inv = LootInventory::new();
        let mut rng = FixedRng {
            next_f32_val: 0.0,
            next_u64_val: 0,
        };

        let fire = inv
            .resolve_monster_kill(
                RiftCategory::Scratch,
                MonsterIntel::Drone,
                true,
                KillMethod::Fire,
                &mut rng,
            )
            .remnant
            .unwrap();
        assert_eq!(fire.affix_tag, "ember_burn");
        assert_eq!(fire.kill_method, KillMethod::Fire);
        assert_eq!(fire.slot, RemnantSlot::Weapon);
        assert_eq!(fire.name_key, "remnant.slot.weapon");

        let crush = inv
            .resolve_monster_kill(
                RiftCategory::Scratch,
                MonsterIntel::Beast,
                true,
                KillMethod::FallOrCrush,
                &mut rng,
            )
            .remnant
            .unwrap();
        assert_eq!(crush.affix_tag, "weight");
        assert_eq!(crush.kill_method, KillMethod::FallOrCrush);

        let unseen = inv
            .resolve_monster_kill(
                RiftCategory::Scratch,
                MonsterIntel::Stalker,
                true,
                KillMethod::Unseen,
                &mut rng,
            )
            .remnant
            .unwrap();
        assert_eq!(unseen.affix_tag, "silence");
        assert_eq!(unseen.kill_method, KillMethod::Unseen);
    }

    #[test]
    fn equip_swaps_previous_item_into_backpack() {
        let mut inv = LootInventory::new();
        let first = RemnantItem {
            id: "remnant_0000".to_string(),
            name_key: "remnant.slot.weapon".to_string(),
            slot: RemnantSlot::Weapon,
            power: 10.0,
            trait_slots: 0,
            has_unique_trait: false,
            affix_tag: "ember_burn".to_string(),
            kill_method: KillMethod::Fire,
        };
        let second = RemnantItem {
            id: "remnant_0001".to_string(),
            name_key: "remnant.slot.weapon".to_string(),
            slot: RemnantSlot::Weapon,
            power: 23.0,
            trait_slots: 1,
            has_unique_trait: false,
            affix_tag: "silence".to_string(),
            kill_method: KillMethod::Unseen,
        };

        assert_eq!(inv.equip(first.clone()), None);
        assert_eq!(inv.total_collected(), 1);
        assert_eq!(inv.equipped.get(&RemnantSlot::Weapon), Some(&first));
        assert!(inv.backpack.is_empty());

        let displaced = inv.equip(second.clone());
        assert_eq!(displaced, Some(first.clone()));
        assert_eq!(inv.equipped.get(&RemnantSlot::Weapon), Some(&second));
        assert_eq!(inv.backpack, vec![first]);
        assert_eq!(inv.total_collected(), 2);
    }

    #[test]
    fn deterministic_replay_matches_for_same_seed() {
        let run = || {
            let mut inv = LootInventory::new();
            let mut rng = DeterministicRng::new(RunSeed(777));
            let mut results = Vec::new();
            for step in 0..10 {
                let method = match step % 3 {
                    0 => KillMethod::Fire,
                    1 => KillMethod::FallOrCrush,
                    _ => KillMethod::Unseen,
                };
                results.push(inv.resolve_monster_kill(
                    RiftCategory::Wound,
                    MonsterIntel::Stalker,
                    false,
                    method,
                    &mut rng,
                ));
            }
            (inv, results)
        };

        assert_eq!(run(), run());
    }
}
