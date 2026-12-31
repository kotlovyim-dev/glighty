//! Composable skill blueprints, 5-beat VFX/feel timeline validation, and deterministic
//! hybrid Gift synthesis (`SkillForge`) for UniqueCore.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{GiftTier, HumanRank, PlaystyleAxis, SkillId, WalkthroughProfile};

/// Maximum particle count per skill cast to protect GTX 1660 Ti / Iris Xe frame budgets.
pub const MAX_SKILL_PARTICLES: u32 = 256;
/// Accessibility ceiling on full-screen flashes per second.
pub const MAX_FLASH_RATE_HZ: f32 = 3.0;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkillKind {
    Gift,
    Price,
    Hybrid,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkillTrigger {
    ActiveCast,
    OnLethalHit,
    OnDialogueFilter,
    OnFearHeartbeat,
    OnLightExposure,
    OnSightCheck,
}

/// Composable simulation atoms shared by Gifts, Prices, and synthesized Hybrids.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum SkillOp {
    EraseMemory { duration_s: f32 },
    SpawnTetherWeb { range_m: f32, hold_s: f32 },
    IssueCommand { max_target_intel: u8, duration_s: f32 },
    EmitRadiance { radius_m: f32, burn_dps: f32, lure_loudness: f32 },
    InterceptDeath { heal_ratio: f32 },
    IgniteSurface { radius_m: f32 },
    SeverSupport { range_m: f32 },
    EmitDecoySound { loudness: f32, radius_m: f32 },
    FlawFilterDialogue { forbid_deception: bool },
    FlawAmplifyHeartbeat { hear_radius_m: f32 },
    FlawLightExpose { exposure_mult: f32 },
    FlawDecayNotebook { erase_interval_s: f32 },
    FlawColdStaminaDrain { drain_per_s: f32 },
}

/// 5-beat VFX/feel timeline driven from a single `SkillBeatFired` event.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct BeatTimeline {
    pub charge_s: f32,
    pub build_s: f32,
    pub whiteout_s: f32,
    pub burst_s: f32,
    pub aftermath_s: f32,
    pub fullscreen_flashes: u8,
}

impl BeatTimeline {
    pub fn total_duration_secs(&self) -> f32 {
        self.charge_s + self.build_s + self.whiteout_s + self.burst_s + self.aftermath_s
    }

    pub fn flash_rate_hz(&self) -> f32 {
        let dur = self.total_duration_secs();
        if dur <= f32::EPSILON {
            if self.fullscreen_flashes > 0 {
                f32::INFINITY
            } else {
                0.0
            }
        } else {
            self.fullscreen_flashes as f32 / dur
        }
    }
}

/// Complete declarative definition of a Gift, Price (Flaw), or forged Hybrid skill.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SkillBlueprint {
    pub id: SkillId,
    pub name_key: String,
    pub kind: SkillKind,
    pub min_rank: HumanRank,
    pub gift_tier: GiftTier,
    pub stamina_cost: f32,
    pub cooldown_secs: f32,
    pub triggers: Vec<SkillTrigger>,
    pub ops: Vec<SkillOp>,
    pub beats: BeatTimeline,
    pub max_particles: u32,
}

#[derive(Error, Debug, Clone, PartialEq)]
pub enum SkillValidationError {
    #[error("skill '{0}' has an empty id")]
    EmptyId(String),
    #[error("skill '{0}' has no triggers")]
    NoTriggers(String),
    #[error("skill '{0}' has no simulation ops")]
    NoOps(String),
    #[error("skill '{0}' has negative stamina cost or cooldown")]
    NegativeCostOrCooldown(String),
    #[error("skill '{0}' exceeds particle cap ({1} > {MAX_SKILL_PARTICLES})")]
    ParticleBudgetExceeded(String, u32),
    #[error("skill '{0}' has negative beat duration")]
    NegativeBeatDuration(String),
    #[error("skill '{0}' violates flash safety ({1:.2} Hz >= {MAX_FLASH_RATE_HZ:.2} Hz)")]
    FlashRateUnsafe(String, f32),
    #[error("skill '{0}' contains invalid op parameter: {1}")]
    InvalidOpParameter(String, String),
}

/// Validates a [`SkillBlueprint`] against gameplay, budget, and photosensitivity rules.
pub fn validate_skill(skill: &SkillBlueprint) -> Result<(), Vec<SkillValidationError>> {
    let mut errs = Vec::new();
    let label = skill.id.0.clone();

    if skill.id.0.trim().is_empty() {
        errs.push(SkillValidationError::EmptyId(label.clone()));
    }
    if skill.triggers.is_empty() {
        errs.push(SkillValidationError::NoTriggers(label.clone()));
    }
    if skill.ops.is_empty() {
        errs.push(SkillValidationError::NoOps(label.clone()));
    }
    if skill.stamina_cost < 0.0 || skill.cooldown_secs < 0.0 {
        errs.push(SkillValidationError::NegativeCostOrCooldown(label.clone()));
    }
    if skill.max_particles > MAX_SKILL_PARTICLES {
        errs.push(SkillValidationError::ParticleBudgetExceeded(
            label.clone(),
            skill.max_particles,
        ));
    }
    let b = skill.beats;
    if b.charge_s < 0.0 || b.build_s < 0.0 || b.whiteout_s < 0.0 || b.burst_s < 0.0 || b.aftermath_s < 0.0 {
        errs.push(SkillValidationError::NegativeBeatDuration(label.clone()));
    }
    let flash_rate = b.flash_rate_hz();
    if flash_rate >= MAX_FLASH_RATE_HZ {
        errs.push(SkillValidationError::FlashRateUnsafe(label.clone(), flash_rate));
    }

    for op in &skill.ops {
        match op {
            SkillOp::EraseMemory { duration_s } if *duration_s <= 0.0 => {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "EraseMemory duration_s must be > 0".into(),
                ));
            }
            SkillOp::SpawnTetherWeb { range_m, hold_s } if *range_m <= 0.0 || *hold_s <= 0.0 => {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "SpawnTetherWeb range_m and hold_s must be > 0".into(),
                ));
            }
            SkillOp::IssueCommand {
                max_target_intel,
                duration_s,
            } if *max_target_intel == 0 || *max_target_intel > 7 || *duration_s <= 0.0 => {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "IssueCommand intel must be 1..=7 and duration_s > 0".into(),
                ));
            }
            SkillOp::EmitRadiance { radius_m, .. } if *radius_m <= 0.0 => {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "EmitRadiance radius_m must be > 0".into(),
                ));
            }
            SkillOp::InterceptDeath { heal_ratio } if *heal_ratio <= 0.0 || *heal_ratio > 1.0 => {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "InterceptDeath heal_ratio must be in (0, 1]".into(),
                ));
            }
            SkillOp::IgniteSurface { radius_m } if *radius_m <= 0.0 => {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "IgniteSurface radius_m must be > 0".into(),
                ));
            }
            SkillOp::SeverSupport { range_m } if *range_m <= 0.0 => {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "SeverSupport range_m must be > 0".into(),
                ));
            }
            SkillOp::EmitDecoySound { loudness, radius_m }
                if *loudness <= 0.0 || *radius_m <= 0.0 =>
            {
                errs.push(SkillValidationError::InvalidOpParameter(
                    label.clone(),
                    "EmitDecoySound loudness and radius_m must be > 0".into(),
                ));
            }
            _ => {}
        }
    }

    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

/// Deterministic hybrid skill synthesizer combining top-2 playstyle axes and death Cracks.
pub struct SkillForge;

impl SkillForge {
    pub fn synthesize(
        profile: &WalkthroughProfile,
        tier: GiftTier,
        death_cracks: u32,
    ) -> SkillBlueprint {
        let (primary, secondary) = profile.top_two_axes();
        let tier_scale = tier.rank_value() as f32;
        let crack_bonus = (death_cracks.min(6) as f32) * 0.12;
        let power_mult = 1.0 + 0.15 * (tier_scale - 1.0) + crack_bonus;

        let slug = format!(
            "hybrid_{}_{}_t{}_c{}",
            axis_slug(primary),
            axis_slug(secondary),
            tier.rank_value(),
            death_cracks.min(99)
        );
        let name_key = format!(
            "skill.hybrid.{}_{}",
            axis_slug(primary),
            axis_slug(secondary)
        );

        let mut ops = vec![primary_op(primary, power_mult, tier)];
        let secondary_op_val = secondary_op(secondary, power_mult);
        if secondary_op_val != ops[0] {
            ops.push(secondary_op_val);
        }

        // High death crack counts imprint a volatile ember resonance side effect.
        if death_cracks >= 2 {
            ops.push(SkillOp::FlawAmplifyHeartbeat {
                hear_radius_m: 6.0 + (death_cracks.min(6) as f32) * 1.5,
            });
        }

        let triggers = if matches!(primary, PlaystyleAxis::Sacrifice) {
            vec![SkillTrigger::ActiveCast, SkillTrigger::OnLethalHit]
        } else {
            vec![SkillTrigger::ActiveCast]
        };

        let particles = (48 + (tier.rank_value() as u32) * 20 + death_cracks.min(6) * 8)
            .min(MAX_SKILL_PARTICLES);

        SkillBlueprint {
            id: SkillId::new(slug),
            name_key,
            kind: SkillKind::Hybrid,
            min_rank: HumanRank::Spark,
            gift_tier: tier,
            stamina_cost: (18.0 + tier_scale * 2.5 - crack_bonus * 2.0).max(8.0),
            cooldown_secs: (12.0 - (tier_scale * 0.6)).max(4.0),
            triggers,
            ops,
            beats: BeatTimeline {
                charge_s: 0.18,
                build_s: 0.22,
                whiteout_s: 0.06,
                burst_s: 0.24,
                aftermath_s: 0.90,
                fullscreen_flashes: 1,
            },
            max_particles: particles,
        }
    }
}

fn axis_slug(axis: PlaystyleAxis) -> &'static str {
    match axis {
        PlaystyleAxis::Stealth => "stealth",
        PlaystyleAxis::Trapcraft => "trapcraft",
        PlaystyleAxis::Deception => "deception",
        PlaystyleAxis::Protection => "protection",
        PlaystyleAxis::Sacrifice => "sacrifice",
    }
}

fn primary_op(axis: PlaystyleAxis, mult: f32, tier: GiftTier) -> SkillOp {
    match axis {
        PlaystyleAxis::Stealth => SkillOp::EraseMemory {
            duration_s: 3.0 * mult,
        },
        PlaystyleAxis::Trapcraft => SkillOp::SpawnTetherWeb {
            range_m: 8.0 + 1.5 * mult,
            hold_s: 2.5 * mult,
        },
        PlaystyleAxis::Deception => SkillOp::IssueCommand {
            max_target_intel: tier.rank_value().clamp(1, 7),
            duration_s: 3.5 * mult,
        },
        PlaystyleAxis::Protection => SkillOp::EmitRadiance {
            radius_m: 5.0 * mult,
            burn_dps: 12.0 * mult,
            lure_loudness: 0.6,
        },
        PlaystyleAxis::Sacrifice => SkillOp::InterceptDeath {
            heal_ratio: (0.20 + 0.05 * mult).clamp(0.15, 0.75),
        },
    }
}

fn secondary_op(axis: PlaystyleAxis, mult: f32) -> SkillOp {
    match axis {
        PlaystyleAxis::Stealth => SkillOp::EmitDecoySound {
            loudness: 0.45 * mult,
            radius_m: 7.0,
        },
        PlaystyleAxis::Trapcraft => SkillOp::SeverSupport {
            range_m: 7.0 + mult,
        },
        PlaystyleAxis::Deception => SkillOp::EmitDecoySound {
            loudness: 0.75 * mult,
            radius_m: 12.0,
        },
        PlaystyleAxis::Protection => SkillOp::IgniteSurface {
            radius_m: 2.5 * mult,
        },
        PlaystyleAxis::Sacrifice => SkillOp::IgniteSurface {
            radius_m: 3.0 * mult,
        },
    }
}
