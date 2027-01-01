//! The Imprint: how the player played, on ten axes.
//!
//! Every axis is a share from 0 to 1 of the chances the player actually had, so a level full of
//! oil does not make everyone a fire-user. Only recorded and reported for now; Gifts will be
//! chosen from it later.

use serde::{Deserialize, Serialize};
use uc_core::KillMethod;

/// The ten Imprint axes in their canonical order.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImprintAxis {
    /// Kills won face to face, out of all kills.
    Openness,
    /// Kills made from a distance, out of all kills.
    Distance,
    /// Quick follow-up strikes, out of all strikes that could have been one. Low = rare blows.
    Rhythm,
    /// Oil lit and kills by fire, out of oil available and kills.
    Fire,
    /// Fights finished without a wound, out of all fights.
    Purity,
    /// Time near monsters without being noticed.
    Unseen,
    /// Traps that caught a monster, out of traps in reach.
    Traps,
    /// Persuasion and deception picked, out of dialogue moments that offered it.
    Word,
    /// Protecting others picked, out of moments that offered it.
    Protection,
    /// Time in danger spent close to death.
    Risk,
}

impl ImprintAxis {
    pub const ALL: [ImprintAxis; 10] = [
        ImprintAxis::Openness,
        ImprintAxis::Distance,
        ImprintAxis::Rhythm,
        ImprintAxis::Fire,
        ImprintAxis::Purity,
        ImprintAxis::Unseen,
        ImprintAxis::Traps,
        ImprintAxis::Word,
        ImprintAxis::Protection,
        ImprintAxis::Risk,
    ];
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Share {
    taken: u32,
    offered: u32,
}

/// One line of the Imprint as shown in reports.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ImprintReading {
    pub axis: ImprintAxis,
    /// `0..1`; meaningless while `chances` is 0.
    pub value: f32,
    /// How many chances the value is based on (ticks for the time-based axes).
    pub chances: u32,
}

/// Integer counters behind the Imprint, so replays stay bit-exact.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Imprint {
    shares: [Share; 10],
    last_strike_tick: Option<u64>,
    in_fight: bool,
    wounded_in_fight: bool,
}

/// Strikes closer together than this count as one flurry.
const FLURRY_TICKS: u64 = 72;
const FAR_KILL_M: f32 = 4.0;

impl Imprint {
    /// Notes `offered` chances on `axis`, of which `taken` were used.
    pub fn note(&mut self, axis: ImprintAxis, taken: u32, offered: u32) {
        let s = &mut self.shares[axis as usize];
        s.offered = s.offered.saturating_add(offered);
        s.taken = s.taken.saturating_add(taken).min(s.offered);
    }

    pub fn note_kill(&mut self, method: KillMethod, distance_m: f32) {
        self.note(
            ImprintAxis::Openness,
            u32::from(method == KillMethod::Direct),
            1,
        );
        self.note(
            ImprintAxis::Distance,
            u32::from(distance_m >= FAR_KILL_M),
            1,
        );
        self.note(ImprintAxis::Fire, u32::from(method == KillMethod::Fire), 1);
    }

    pub fn note_strike(&mut self, tick: u64) {
        if let Some(prev) = self.last_strike_tick {
            let quick = tick.saturating_sub(prev) <= FLURRY_TICKS;
            self.note(ImprintAxis::Rhythm, u32::from(quick), 1);
        }
        self.last_strike_tick = Some(tick);
    }

    /// Call every tick with whether a monster is chasing and whether the player was just wounded.
    pub fn note_fight(&mut self, chased: bool, wounded: bool, near_death: bool) {
        if chased {
            if !self.in_fight {
                self.in_fight = true;
                self.wounded_in_fight = false;
            }
            self.note(ImprintAxis::Risk, u32::from(near_death), 1);
        }
        self.wounded_in_fight |= wounded && self.in_fight;
        if !chased && self.in_fight {
            self.in_fight = false;
            self.note(ImprintAxis::Purity, u32::from(!self.wounded_in_fight), 1);
        }
    }

    pub fn readings(&self) -> Vec<ImprintReading> {
        ImprintAxis::ALL
            .into_iter()
            .map(|axis| {
                let s = self.shares[axis as usize];
                ImprintReading {
                    axis,
                    value: if s.offered == 0 {
                        0.0
                    } else {
                        s.taken as f32 / s.offered as f32
                    },
                    chances: s.offered,
                }
            })
            .collect()
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: u64| h = (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
        for s in &self.shares {
            mix(u64::from(s.taken) << 32 | u64::from(s.offered));
        }
        mix(self.last_strike_tick.map_or(0, |t| t + 1));
        mix(u64::from(self.in_fight) << 1 | u64::from(self.wounded_in_fight));
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_are_shares_of_the_chances_the_player_had() {
        let mut imprint = Imprint::default();
        assert!(
            imprint
                .readings()
                .iter()
                .all(|r| r.chances == 0 && r.value == 0.0)
        );

        imprint.note_kill(KillMethod::Fire, 6.0);
        imprint.note_kill(KillMethod::Direct, 1.0);
        for (tick, chased) in [(true, true), (false, true), (false, false)] {
            imprint.note_fight(chased, tick, false);
        }
        imprint.note_strike(10);
        imprint.note_strike(40);
        imprint.note_strike(400);

        let value = |axis| imprint.readings()[axis as usize].value;
        assert_eq!(value(ImprintAxis::Openness), 0.5);
        assert_eq!(value(ImprintAxis::Distance), 0.5);
        assert_eq!(value(ImprintAxis::Fire), 0.5);
        assert_eq!(value(ImprintAxis::Rhythm), 0.5);
        assert_eq!(
            value(ImprintAxis::Purity),
            0.0,
            "wounded during the only fight"
        );
        assert!(
            imprint
                .readings()
                .iter()
                .all(|r| (0.0..=1.0).contains(&r.value))
        );
    }
}
