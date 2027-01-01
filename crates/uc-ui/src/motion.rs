//! Timing for the on-screen overlay: what is visible, how long it stays, and how it fades.
//!
//! Driven by the caller's frame time and [`HudState`] only, so it can be tested without a window.
//! Nothing here feeds back into the simulation.

use uc_core::{AlertState, GameOutcome, ItemKind};

use crate::{HudState, NoteCard, TutorialCard};

/// Seconds a chapter title card stays up, fades included.
pub const TITLE_CARD_SECS: f32 = 4.6;
/// Shortest time between two damage pulses, so repeated hits can never flash at 3 Hz.
const DAMAGE_PULSE_GAP_SECS: f32 = 0.5;
/// Full stamina and health stay up this long before fading away.
const VITALS_LINGER_SECS: f32 = 1.6;
/// Tutorial card: sliding in, resting after it is done, and leaving.
const CARD_ENTER_SECS: f32 = 0.26;
const CARD_DONE_SECS: f32 = 0.85;
const CARD_LEAVE_SECS: f32 = 0.2;
/// The strip of carried things stays this long after something changed.
const ITEMS_SHOWN_SECS: f32 = 4.0;
/// The name of a new thing stays long enough to be read.
const ITEM_NEWS_SECS: f32 = 2.4;
/// The check mark is drawn this fast.
const CARD_STROKE_SECS: f32 = 0.24;
/// A card taken away with at least this much progress counts as done.
const CARD_NEARLY_DONE: f32 = 0.85;

fn approach(value: &mut f32, target: f32, rate: f32, dt: f32) {
    *value += (target - *value) * (1.0 - (-rate * dt).exp());
    if (*value - target).abs() < 0.002 {
        *value = target;
    }
}

/// Fade in over `fade_in`, hold, fade out over `fade_out`, zero after `total`.
fn envelope(age: f32, total: f32, fade_in: f32, fade_out: f32) -> f32 {
    if !(0.0..total).contains(&age) {
        return 0.0;
    }
    (age / fade_in)
        .min((total - age) / fade_out)
        .clamp(0.0, 1.0)
}

/// Last notebook page seen, kept so it can fade out after the player stops observing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotebookPage {
    pub title_key: String,
    pub line_keys: Vec<String>,
    pub progress: f32,
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// The tutorial card on screen and where it is in its short life. All parts run from 0 to 1.
#[derive(Clone, Copy, Debug)]
pub struct CardView<'a> {
    pub card: &'a TutorialCard,
    /// Opacity, entrance and exit included.
    pub alpha: f32,
    /// 1 once the card has slid into place.
    pub enter: f32,
    pub progress: f32,
    /// How much of the check mark is drawn.
    pub done: f32,
}

/// Things that just happened on screen and deserve a sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HudEvents {
    pub card_done: bool,
    pub bars_moved: bool,
    /// A page was picked up or put down.
    pub paper: bool,
}

/// Shows one tutorial card at a time and always lets a finished one end properly.
#[derive(Clone, Debug, Default)]
struct CardMotion {
    card: Option<TutorialCard>,
    age: f32,
    progress: f32,
    done_age: Option<f32>,
    leave_age: Option<f32>,
    /// A finished card is not shown again while the simulation still sends it.
    finished_id: Option<String>,
}

impl CardMotion {
    /// Returns `true` on the frame the player finishes the card.
    fn update(&mut self, wanted: Option<&TutorialCard>, dt: f32) -> bool {
        let mut just_done = false;
        if let Some(card) = &mut self.card {
            self.age += dt;
            let same = wanted.filter(|w| w.id == card.id);
            if self.done_age.is_none() && self.leave_age.is_none() {
                let done = match same {
                    Some(now) => {
                        card.clone_from(now);
                        now.progress >= 1.0
                    }
                    None => card.progress >= CARD_NEARLY_DONE,
                };
                if done {
                    card.progress = 1.0;
                    self.done_age = Some(0.0);
                    self.finished_id = Some(card.id.clone());
                    just_done = true;
                } else if same.is_none() {
                    self.leave_age = Some(0.0);
                }
            }
            approach(&mut self.progress, card.progress, 16.0, dt);
            if let Some(age) = &mut self.done_age {
                *age += dt;
                if *age >= CARD_DONE_SECS && self.leave_age.is_none() {
                    self.leave_age = Some(0.0);
                }
            }
            if let Some(age) = &mut self.leave_age {
                *age += dt;
                if *age >= CARD_LEAVE_SECS {
                    self.card = None;
                }
            }
        }
        if wanted.map(|w| &w.id) != self.finished_id.as_ref() && self.done_age.is_none() {
            self.finished_id = None;
        }
        if self.card.is_none() {
            self.done_age = None;
            self.leave_age = None;
            if let Some(next) = wanted.filter(|w| self.finished_id.as_ref() != Some(&w.id)) {
                self.card = Some(next.clone());
                self.age = 0.0;
                self.progress = 0.0;
            }
        }
        just_done
    }

    fn view(&self) -> Option<CardView<'_>> {
        let card = self.card.as_ref()?;
        let leave = self.leave_age.map_or(0.0, |a| a / CARD_LEAVE_SECS);
        Some(CardView {
            card,
            alpha: (self.age / CARD_ENTER_SECS).min(1.0 - leave).clamp(0.0, 1.0),
            enter: ease_out(self.age / CARD_ENTER_SECS),
            progress: self.progress.clamp(0.0, 1.0),
            done: self.done_age.map_or(0.0, |a| ease_out(a / CARD_STROKE_SECS)),
        })
    }
}

/// What the hero carries, and which thing is new.
#[derive(Clone, Copy, Debug)]
pub struct ItemStrip<'a> {
    pub items: &'a [(ItemKind, u32)],
    pub alpha: f32,
    pub news: Option<ItemKind>,
    /// 1 when the new thing has just come, fading to 0.
    pub freshness: f32,
}

/// Presentation state layered over [`HudState`]. Call [`HudMotion::update`] once per drawn frame.
#[derive(Clone, Debug, Default)]
pub struct HudMotion {
    primed: bool,
    toast_seq: u32,
    toast_key: Option<String>,
    toast_age: f32,
    beat_key: Option<String>,
    beat_age: f32,
    objective_key: Option<String>,
    objective_age: f32,
    dialogue_key: Option<String>,
    dialogue_age: f32,
    notebook: NotebookPage,
    notebook_alpha: f32,
    vitals_full_secs: f32,
    vitals_alpha: f32,
    last_health: f32,
    damage: f32,
    since_damage_pulse: f32,
    prompt_alpha: f32,
    prompt_key: Option<String>,
    outcome_age: f32,
    letterbox: f32,
    letterbox_target: f32,
    subtitle_key: Option<String>,
    subtitle_alpha: f32,
    slow_time: f32,
    everyday: f32,
    card: CardMotion,
    items: Vec<(ItemKind, u32)>,
    items_age: f32,
    /// The thing that was just picked up or used up.
    item_news: Option<ItemKind>,
    note: Option<NoteCard>,
    note_alpha: f32,
    reading: bool,
    hint_key: Option<String>,
    hint_alpha: f32,
    events: HudEvents,
}

impl HudMotion {
    /// State after everything in `hud` has finished fading in. Used for still pictures.
    pub fn settled(hud: &HudState) -> Self {
        let mut motion = Self::default();
        motion.update(hud, 0.0);
        for _ in 0..90 {
            motion.update(hud, 1.0 / 60.0);
        }
        motion.items_age = 0.5;
        motion.item_news = hud.items.last().map(|(kind, _)| *kind);
        // A finished card would have left by now; still pictures show its check mark instead.
        if let Some(card) = hud.tutorial.as_ref().filter(|card| card.progress >= 1.0) {
            motion.card = CardMotion {
                card: Some(card.clone()),
                age: 1.0,
                progress: 1.0,
                done_age: Some(CARD_STROKE_SECS),
                ..CardMotion::default()
            };
        }
        motion
    }

    pub fn update(&mut self, hud: &HudState, dt: f32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if !self.primed {
            self.primed = true;
            self.last_health = hud.health_ratio;
            self.since_damage_pulse = DAMAGE_PULSE_GAP_SECS;
            self.vitals_full_secs = 0.0;
            // What the player starts with is no news.
            self.items.clone_from(&hud.items);
            self.items_age = ITEMS_SHOWN_SECS;
        }

        // Bars. The simulation moves them once per tick, so they are smoothed a little.
        let bars = hud.letterbox.clamp(0.0, 1.0);
        let last = std::mem::replace(&mut self.letterbox_target, bars);
        self.events.bars_moved |= (last <= 0.02 && bars > 0.02) || (last >= 0.98 && bars < 0.98);
        approach(&mut self.letterbox, bars, 28.0, dt);
        // Messages that would be hidden behind a cinematic moment wait for its end.
        let in_scene = bars > 0.5;

        let speaking = hud.subtitle_key.is_some() && hud.subtitle_key == self.subtitle_key;
        approach(
            &mut self.subtitle_alpha,
            if speaking { 1.0 } else { 0.0 },
            if speaking { 18.0 } else { 26.0 },
            dt,
        );
        if self.subtitle_alpha <= 0.05 || self.subtitle_key.is_none() {
            self.subtitle_key.clone_from(&hud.subtitle_key);
        }

        approach(&mut self.slow_time, 1.0 - hud.time_scale.clamp(0.0, 1.0), 10.0, dt);
        let everyday = hud.daylight > 0.5
            && matches!(hud.alert_state, AlertState::Calm | AlertState::Dead);
        approach(&mut self.everyday, if everyday { 1.0 } else { 0.0 }, 5.0, dt);
        self.events.card_done |= self.card.update(hud.tutorial.as_ref(), dt);

        // Toast: a new sequence number or a new text restarts the fade.
        let toast_changed = hud.toast_seq != self.toast_seq || hud.last_toast_key != self.toast_key;
        if toast_changed {
            self.toast_seq = hud.toast_seq;
            self.toast_key.clone_from(&hud.last_toast_key);
            self.toast_age = 0.0;
        } else if !in_scene {
            self.toast_age += dt;
        }

        // Title card waits while someone is talking or the player is being taught something.
        if hud.beat_label_key != self.beat_key {
            self.beat_key.clone_from(&hud.beat_label_key);
            self.beat_age = 0.0;
        } else if !hud.dialogue_active && !in_scene && hud.tutorial.is_none() {
            self.beat_age += dt;
        }

        if hud.objective_key != self.objective_key {
            self.objective_key.clone_from(&hud.objective_key);
            self.objective_age = 0.0;
        } else {
            self.objective_age += dt;
        }

        if hud.dialogue_text_key != self.dialogue_key {
            self.dialogue_key.clone_from(&hud.dialogue_text_key);
            self.dialogue_age = 0.0;
        } else {
            self.dialogue_age += dt;
        }

        let observing = match &hud.notebook_title_key {
            Some(title) if !hud.dialogue_active => {
                self.notebook.title_key.clone_from(title);
                self.notebook.line_keys.clone_from(&hud.notebook_line_keys);
                self.notebook.progress = hud.observe_progress;
                true
            }
            _ => false,
        };
        approach(
            &mut self.notebook_alpha,
            if observing { 1.0 } else { 0.0 },
            if observing { 12.0 } else { 5.0 },
            dt,
        );

        let full = hud.stamina_ratio >= 0.995 && hud.health_ratio >= 0.995;
        self.vitals_full_secs = if full {
            self.vitals_full_secs + dt
        } else {
            0.0
        };
        let show_vitals = self.vitals_full_secs < VITALS_LINGER_SECS;
        approach(
            &mut self.vitals_alpha,
            if show_vitals { 1.0 } else { 0.0 },
            if show_vitals { 14.0 } else { 3.0 },
            dt,
        );

        self.since_damage_pulse += dt;
        self.damage = (self.damage - dt * 1.4).max(0.0);
        let lost = self.last_health - hud.health_ratio;
        if lost > 0.004 && self.since_damage_pulse >= DAMAGE_PULSE_GAP_SECS {
            self.damage = (0.55 + lost * 1.5).min(1.0);
            self.since_damage_pulse = 0.0;
        }
        self.last_health = hud.health_ratio;

        let prompt = if hud.dialogue_active {
            None
        } else {
            hud.context_prompt_key.as_ref()
        };
        if let Some(key) = prompt {
            self.prompt_key = Some(key.clone());
        }
        approach(
            &mut self.prompt_alpha,
            if prompt.is_some() { 1.0 } else { 0.0 },
            if prompt.is_some() { 18.0 } else { 9.0 },
            dt,
        );

        if hud.items != self.items {
            let count = |list: &[(ItemKind, u32)], kind| list.iter().find(|i| i.0 == kind).map_or(0, |i| i.1);
            let kinds = hud.items.iter().chain(&self.items).map(|i| i.0);
            self.item_news = kinds
                .max_by_key(|k| count(&hud.items, *k).abs_diff(count(&self.items, *k)));
            self.items.clone_from(&hud.items);
            self.items_age = 0.0;
        } else if !in_scene && hud.note.is_none() {
            self.items_age += dt;
        }

        if let Some(note) = &hud.note {
            self.note = Some(note.clone());
        }
        let reading = hud.note.is_some();
        self.events.paper |= reading != self.reading;
        self.reading = reading;
        approach(&mut self.note_alpha, if reading { 1.0 } else { 0.0 }, 16.0, dt);

        let hinting = hud.hint_key.is_some() && hud.hint_key == self.hint_key && !in_scene;
        approach(&mut self.hint_alpha, if hinting { 1.0 } else { 0.0 }, 7.0, dt);
        if self.hint_alpha <= 0.05 || self.hint_key.is_none() {
            self.hint_key.clone_from(&hud.hint_key);
        }

        if hud.outcome == GameOutcome::Playing {
            self.outcome_age = 0.0;
        } else {
            self.outcome_age += dt;
        }
    }

    pub fn toast_key(&self) -> Option<&str> {
        self.toast_key.as_deref()
    }

    /// Opacity of the toast. Longer texts stay longer, so pass the translated length in letters.
    pub fn toast_alpha(&self, letters: usize) -> f32 {
        if self.toast_key.is_none() {
            return 0.0;
        }
        envelope(self.toast_age, 2.4 + letters as f32 * 0.05, 0.15, 0.7)
    }

    /// Title card key, its opacity, and how far its rule has been drawn (0 to 1).
    pub fn title_card(&self) -> Option<(&str, f32, f32)> {
        let alpha = envelope(self.beat_age, TITLE_CARD_SECS, 0.7, 1.1);
        let drawn = (self.beat_age / 1.2).clamp(0.0, 1.0);
        let drawn = 1.0 - (1.0 - drawn).powi(3);
        self.beat_key
            .as_deref()
            .filter(|_| alpha > 0.0)
            .map(|k| (k, alpha, drawn))
    }

    /// 1 right after the goal changes, easing to 0 so a new goal draws the eye.
    pub fn objective_emphasis(&self) -> f32 {
        (1.0 - self.objective_age / 3.0).clamp(0.0, 1.0)
    }

    pub fn dialogue_alpha(&self) -> f32 {
        (0.25 + self.dialogue_age / 0.16).clamp(0.0, 1.0)
    }

    pub fn notebook(&self) -> Option<(&NotebookPage, f32)> {
        (self.notebook_alpha > 0.0).then_some((&self.notebook, self.notebook_alpha))
    }

    pub fn vitals_alpha(&self) -> f32 {
        self.vitals_alpha
    }

    /// Strength of the damage edge, 0 to 1.
    pub fn damage(&self) -> f32 {
        self.damage
    }

    pub fn prompt(&self) -> Option<(&str, f32)> {
        self.prompt_key
            .as_deref()
            .filter(|_| self.prompt_alpha > 0.0)
            .map(|k| (k, self.prompt_alpha))
    }

    pub fn outcome_age(&self) -> f32 {
        self.outcome_age
    }

    /// How far the black bars are in, 0 to 1.
    pub fn letterbox(&self) -> f32 {
        self.letterbox
    }

    pub fn subtitle(&self) -> Option<(&str, f32)> {
        self.subtitle_key
            .as_deref()
            .filter(|_| self.subtitle_alpha > 0.0)
            .map(|k| (k, self.subtitle_alpha))
    }

    /// 0 at normal speed, rising towards 1 as time slows down.
    pub fn slow_time(&self) -> f32 {
        self.slow_time
    }

    /// 1 on a calm day, when survival details have no place on screen.
    pub fn everyday(&self) -> f32 {
        self.everyday
    }

    pub fn card(&self) -> Option<CardView<'_>> {
        self.card.view()
    }

    /// The strip of carried things, while it is shown.
    pub fn items(&self) -> Option<ItemStrip<'_>> {
        let alpha = envelope(self.items_age, ITEMS_SHOWN_SECS, 0.2, 0.8);
        let news = (1.0 - self.items_age / ITEM_NEWS_SECS).clamp(0.0, 1.0);
        (alpha > 0.0).then_some(ItemStrip {
            items: &self.items,
            alpha,
            news: self.item_news,
            freshness: news,
        })
    }

    /// The page being read, and how far it has come up.
    pub fn note(&self) -> Option<(&NoteCard, f32)> {
        self.note.as_ref().filter(|_| self.note_alpha > 0.0).map(|n| (n, self.note_alpha))
    }

    pub fn hint(&self) -> Option<(&str, f32)> {
        self.hint_key
            .as_deref()
            .filter(|_| self.hint_alpha > 0.0)
            .map(|k| (k, self.hint_alpha))
    }

    /// What happened since the last call, so each event is heard once.
    pub fn take_events(&mut self) -> HudEvents {
        std::mem::take(&mut self.events)
    }
}

/// A prompt split into its words and the key that triggers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyHint<'a> {
    pub label: &'a str,
    /// Words before the key, such as "hold".
    pub qualifier: &'a str,
    pub key: &'a str,
}

/// Splits `"Cut Rope Anchor (E)"` or `"Observe Target (Hold Q)"` into label and key.
pub fn split_key_hint(text: &str) -> KeyHint<'_> {
    let text = text.trim();
    let plain = KeyHint {
        label: text,
        qualifier: "",
        key: "",
    };
    // "E  Open the door": a key, two spaces, what it does.
    if let Some((key, label)) = text.split_once("  ")
        && !key.is_empty()
        && key.chars().count() <= 6
        && !key.contains(' ')
    {
        return KeyHint { label: label.trim(), qualifier: "", key };
    }
    let Some(body) = text.strip_suffix(')') else {
        return plain;
    };
    let Some((label, hint)) = body.rsplit_once('(') else {
        return plain;
    };
    let hint = hint.trim();
    let (qualifier, key) = hint.rsplit_once(' ').unwrap_or(("", hint));
    // At most one word before the key ("Hold Q"); anything longer is an ordinary remark.
    if key.is_empty() || key.chars().count() > 6 || qualifier.contains(' ') {
        return plain;
    }
    KeyHint {
        label: label.trim(),
        qualifier: qualifier.trim(),
        key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn run(motion: &mut HudMotion, hud: &HudState, secs: f32) {
        for _ in 0..(secs / DT).round() as usize {
            motion.update(hud, DT);
        }
    }

    #[test]
    fn carried_things_show_only_after_a_change_and_pages_are_heard() {
        let mut hud = HudState { items: vec![(ItemKind::Bell, 3)], ..HudState::default() };
        let mut motion = HudMotion::default();
        motion.update(&hud, 0.1);
        assert!(motion.items().is_none(), "nothing has changed yet");
        hud.items.push((ItemKind::Fuse, 1));
        motion.update(&hud, 0.0);
        motion.update(&hud, 0.3);
        let strip = motion.items().expect("shown");
        assert_eq!((strip.items.len(), strip.alpha, strip.news), (2, 1.0, Some(ItemKind::Fuse)));
        motion.update(&hud, 5.0);
        assert!(motion.items().is_none());

        hud.note = Some(NoteCard { title_key: "a".into(), body_keys: vec!["b".into()] });
        motion.update(&hud, 0.5);
        assert!(motion.take_events().paper && motion.note().is_some());
        motion.update(&hud, 0.5);
        assert!(!motion.take_events().paper);
        hud.note = None;
        motion.update(&hud, 2.0);
        assert!(motion.take_events().paper && motion.note().is_none());
    }

    #[test]
    fn toast_fades_and_repeats_when_sequence_advances() {
        let mut motion = HudMotion::default();
        let mut hud = HudState {
            last_toast_key: Some("toast.rope_cut".into()),
            toast_seq: 1,
            ..HudState::default()
        };
        run(&mut motion, &hud, 1.0);
        assert_eq!(motion.toast_key(), Some("toast.rope_cut"));
        assert_eq!(motion.toast_alpha(12), 1.0);
        run(&mut motion, &hud, 6.0);
        assert_eq!(motion.toast_alpha(12), 0.0);
        hud.toast_seq = 2;
        run(&mut motion, &hud, 0.5);
        assert_eq!(motion.toast_alpha(12), 1.0);
    }

    #[test]
    fn vitals_fade_only_when_full() {
        let mut motion = HudMotion::default();
        let mut hud = HudState::default();
        run(&mut motion, &hud, 6.0);
        assert_eq!(motion.vitals_alpha(), 0.0);
        hud.stamina_ratio = 0.4;
        run(&mut motion, &hud, 0.5);
        assert!(motion.vitals_alpha() > 0.95);
    }

    #[test]
    fn damage_pulses_stay_below_three_per_second() {
        let mut motion = HudMotion::default();
        let mut hud = HudState::default();
        motion.update(&hud, DT);
        let mut pulses = 0;
        let mut last = 0.0;
        for _ in 0..60 {
            hud.health_ratio -= 0.01;
            motion.update(&hud, DT);
            if motion.damage() > last {
                pulses += 1;
            }
            last = motion.damage();
        }
        assert!((1..=2).contains(&pulses), "{pulses} pulses in one second");
    }

    #[test]
    fn title_card_waits_for_dialogue_to_close() {
        let mut motion = HudMotion::default();
        let mut hud = HudState {
            beat_label_key: Some("beat.rift_opens".into()),
            dialogue_active: true,
            ..HudState::default()
        };
        run(&mut motion, &hud, 10.0);
        hud.dialogue_active = false;
        run(&mut motion, &hud, 1.0);
        assert!(motion.title_card().is_some_and(|(_, alpha, _)| alpha > 0.9));
        run(&mut motion, &hud, TITLE_CARD_SECS);
        assert!(motion.title_card().is_none());
    }

    fn card(id: &str, progress: f32) -> Option<TutorialCard> {
        Some(TutorialCard {
            id: id.into(),
            progress,
            ..TutorialCard::default()
        })
    }

    #[test]
    fn a_finished_card_is_ticked_once_and_then_makes_room_for_the_next() {
        let mut motion = HudMotion::default();
        let mut hud = HudState {
            tutorial: card("look", 0.0),
            ..HudState::default()
        };
        run(&mut motion, &hud, 0.5);
        assert_eq!(motion.card().map(|v| (v.alpha, v.done)), Some((1.0, 0.0)));

        // The simulation keeps sending the finished card: one tick, then it stays away.
        hud.tutorial = card("look", 1.0);
        run(&mut motion, &hud, 0.4);
        assert!(motion.card().is_some_and(|v| v.done > 0.99));
        assert!(motion.take_events().card_done);
        run(&mut motion, &hud, 2.0);
        assert!(motion.card().is_none());
        assert!(!motion.take_events().card_done);

        hud.tutorial = card("walk", 0.0);
        run(&mut motion, &hud, 0.5);
        assert_eq!(motion.card().map(|v| v.card.id.as_str()), Some("walk"));

        // Taken away before the player did it: it leaves without a tick.
        hud.tutorial = None;
        run(&mut motion, &hud, 0.5);
        assert!(motion.card().is_none());
        assert!(!motion.take_events().card_done);
    }

    #[test]
    fn a_new_card_waits_until_the_finished_one_has_left() {
        let mut motion = HudMotion::default();
        let mut hud = HudState {
            tutorial: card("run", 0.9),
            ..HudState::default()
        };
        run(&mut motion, &hud, 0.5);
        hud.tutorial = card("hide", 0.0);
        run(&mut motion, &hud, 0.3);
        assert_eq!(motion.card().map(|v| v.card.id.as_str()), Some("run"));
        assert!(motion.take_events().card_done);
        run(&mut motion, &hud, 1.2);
        assert_eq!(motion.card().map(|v| v.card.id.as_str()), Some("hide"));
    }

    #[test]
    fn bars_are_heard_on_the_way_in_and_out_and_hold_messages_back() {
        let mut motion = HudMotion::default();
        let mut hud = HudState::default();
        motion.update(&hud, DT);
        assert!(!motion.take_events().bars_moved);
        hud.letterbox = 1.0;
        hud.last_toast_key = Some("toast.rope_cut".into());
        hud.toast_seq = 1;
        run(&mut motion, &hud, 9.0);
        assert!(motion.take_events().bars_moved);
        assert!(motion.letterbox() > 0.99);
        hud.letterbox = 0.0;
        run(&mut motion, &hud, 0.5);
        assert!(motion.take_events().bars_moved);
        assert_eq!(motion.toast_alpha(12), 1.0);
    }

    #[test]
    fn key_hints_split_in_both_languages() {
        let hint = split_key_hint("Cut Rope Anchor (E)");
        assert_eq!(
            (hint.label, hint.qualifier, hint.key),
            ("Cut Rope Anchor", "", "E")
        );
        let hint = split_key_hint("Спостерігати за ціллю (утрим. Q)");
        assert_eq!(
            (hint.label, hint.qualifier, hint.key),
            ("Спостерігати за ціллю", "утрим.", "Q")
        );
        let hint = split_key_hint("E  Open the door");
        assert_eq!((hint.label, hint.qualifier, hint.key), ("Open the door", "", "E"));
        assert_eq!(split_key_hint("No key here").key, "");
        assert_eq!(
            split_key_hint("A note (with a long aside)").label,
            "A note (with a long aside)"
        );
    }
}
