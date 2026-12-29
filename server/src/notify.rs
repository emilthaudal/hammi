//! Deciding when to send a push. Sending lives in push.rs.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::game::{birthday_text, is_quiet_hours, ActionKind, Happening, Pet, Stage};

const MIN_GAP: Duration = Duration::minutes(90);
const KIND_COOLDOWN: Duration = Duration::hours(4);
/// Only nudge about a wish with at least this long left to grant it.
const WISH_STILL_FRESH: Duration = Duration::minutes(60);

fn wish_text(pet: &Pet) -> String {
    let name = &pet.name;
    match pet.wish.map(|w| w.kind) {
        Some(ActionKind::Meal) => format!("{name} is daydreaming about a big bowl of food 💭"),
        Some(ActionKind::Snack) => format!("{name} is daydreaming about a sunflower seed 💭"),
        Some(ActionKind::Play) => format!("{name} would love to play a game with you 💭"),
        Some(ActionKind::Clean) => format!("{name} is dreaming of a sparkly clean cage 💭"),
        Some(ActionKind::Pet) => format!("{name} could really use a cuddle 💭"),
        _ => String::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct NotifyState {
    last_sent: Option<DateTime<Utc>>,
    last_by_kind: HashMap<String, DateTime<Utc>>,
    /// Milestones waiting for quiet hours to end.
    pending: Vec<Note>,
}

impl NotifyState {
    pub fn record(&mut self, pet: &Pet, happenings: &[Happening]) {
        let name = &pet.name;
        for h in happenings {
            let body = match h {
                Happening::Hatched => format!("{name} hatched! 🐣"),
                Happening::Grew(Stage::Adult) => format!("{name} is all grown up! 🎉"),
                Happening::Grew(_) => format!("{name} grew up a little! 🎉"),
                // The second birthday comes in the same minute; one push says both.
                Happening::Birthday(2) if happenings.contains(&Happening::NewEgg) => continue,
                Happening::NewEgg => format!("{} There's a new egg too, whenever you like 🥚", birthday_text(name, 2)),
                Happening::Birthday(weeks) => birthday_text(name, *weeks),
                Happening::SpecialDay(text) => text.clone(),
                _ => continue,
            };
            self.pending.push(Note { title: name.clone(), body });
        }
        // Old news by the time someone is back.
        if pet.sitter_since.is_some() {
            self.pending.clear();
        }
    }

    /// Notes to send right now, if any.
    pub fn due(&mut self, pet: &Pet, now: DateTime<Utc>, tz: Tz) -> Vec<Note> {
        if pet.sitter_since.is_some() || is_quiet_hours(now, tz) {
            return Vec::new();
        }
        if !self.pending.is_empty() {
            self.last_sent = Some(now);
            return std::mem::take(&mut self.pending);
        }
        if pet.asleep || pet.stage == Stage::Egg || self.last_sent.is_some_and(|t| now - t < MIN_GAP) {
            return Vec::new();
        }

        let name = &pet.name;
        let needs = [
            ("hungry", pet.fullness < 25.0, format!("{name}'s tummy is rumbling 🌻")),
            ("bored", pet.fun < 25.0, format!("{name} wants to play with you!")),
            ("tidy", pet.poops >= 3, format!("{name}'s cage could use a little tidy 🧹")),
            ("wish", pet.wish.is_some_and(|w| w.until - now > WISH_STILL_FRESH), wish_text(pet)),
        ];
        for (kind, active, body) in needs {
            let cooled = self.last_by_kind.get(kind).is_none_or(|t| now - *t >= KIND_COOLDOWN);
            if active && cooled {
                self.last_sent = Some(now);
                self.last_by_kind.insert(kind.into(), now);
                return vec![Note { title: name.clone(), body }];
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const TZ: Tz = chrono_tz::Europe::Copenhagen;

    fn at(hour: u32) -> DateTime<Utc> {
        TZ.with_ymd_and_hms(2026, 6, 1, hour, 0, 0).unwrap().with_timezone(&Utc)
    }

    fn hungry_pet() -> Pet {
        let mut p = Pet::new(at(9), 0.0);
        p.stage = Stage::Baby;
        p.fullness = 10.0;
        p
    }

    #[test]
    fn nags_gently_with_gaps_and_cooldowns() {
        let mut n = NotifyState::default();
        let p = hungry_pet();
        assert_eq!(n.due(&p, at(12), TZ).len(), 1);
        assert!(n.due(&p, at(13), TZ).is_empty(), "90 minute gap");
        assert!(n.due(&p, at(14), TZ).is_empty(), "hungry is on its 4h cooldown");
        assert_eq!(n.due(&p, at(16), TZ).len(), 1);
    }

    #[test]
    fn says_nothing_while_the_sitter_is_here() {
        let mut n = NotifyState::default();
        let mut p = hungry_pet();
        n.record(&p, &[Happening::Birthday(1)]);
        p.sitter_since = Some(at(9));
        n.record(&p, &[Happening::SitterCame]);
        assert!(n.due(&p, at(12), TZ).is_empty());
        p.sitter_since = None;
        assert_eq!(n.due(&p, at(12), TZ)[0].body, "Hammi's tummy is rumbling 🌻", "and no old birthday afterwards");
    }

    #[test]
    fn the_new_egg_and_the_second_birthday_are_one_push() {
        let mut n = NotifyState::default();
        n.record(&hungry_pet(), &[Happening::Birthday(2), Happening::NewEgg]);
        let bodies: Vec<String> = n.due(&hungry_pet(), at(12), TZ).into_iter().map(|note| note.body).collect();
        assert_eq!(bodies, ["Hammi is 2 weeks old today! 🎂 There's a new egg too, whenever you like 🥚"]);
    }

    #[test]
    fn a_later_birthday_in_the_same_catch_up_keeps_its_push() {
        let mut n = NotifyState::default();
        n.record(&hungry_pet(), &[Happening::Birthday(2), Happening::NewEgg, Happening::Birthday(3)]);
        let bodies: Vec<String> = n.due(&hungry_pet(), at(12), TZ).into_iter().map(|note| note.body).collect();
        assert_eq!(bodies[1..], ["Hammi is 3 weeks old today! 🎂"]);
    }

    #[test]
    fn holds_milestones_through_quiet_hours() {
        let mut n = NotifyState::default();
        let p = hungry_pet();
        n.record(&p, &[Happening::Hatched]);
        assert!(n.due(&p, at(23), TZ).is_empty());
        let notes = n.due(&p, at(8), TZ);
        assert_eq!(notes[0].body, "Hammi hatched! 🐣");
    }
}
