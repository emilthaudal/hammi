//! Seeded random tests of the pure logic. `FUZZ_CASES` multiplies the number of cases and `FUZZ_SEED` picks other ones:
//! `FUZZ_CASES=1000 FUZZ_SEED=2 cargo test --release fuzz_ -- --nocapture`

use std::collections::HashSet;

use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::{Tz, TZ_VARIANTS};
use rand::{rngs::StdRng, RngExt, SeedableRng};

use crate::game::{is_quiet_hours, Action, ActionKind, Ctx, Food, Game, Happening, Mood, Pet, SpecialDay, Stage};
use crate::notify::NotifyState;
use crate::{codes, friends, push};

/// Runs `case` `cases` times, each with its own seed, and names the seed of a case that fails.
fn fuzz(cases: u64, mut case: impl FnMut(&mut StdRng)) {
    let env = |key, default| std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (times, seed): (u64, u64) = (env("FUZZ_CASES", 1), env("FUZZ_SEED", 1));
    struct Name(u64);
    impl Drop for Name {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!("failing case seed: {}", self.0);
            }
        }
    }
    for i in 0..cases * times {
        let case_seed = seed.wrapping_mul(1 << 32).wrapping_add(i);
        let _name = Name(case_seed);
        case(&mut StdRng::seed_from_u64(case_seed));
    }
    println!("{} cases", cases * times);
}

fn pick<T: Copy>(rng: &mut StdRng, from: &[T]) -> T {
    from[rng.random_range(0..from.len())]
}

/// Text made of the pieces that trip up parsers.
fn text(rng: &mut StdRng) -> String {
    const PIECES: &[&str] = &[
        "a", "Z", "7", "0", "1", "é", "å", "ß", "İ", " ", "\t", "\n", "\0", "\u{7f}", "-", "|", ";", ":", "/", "\\", "@", ".", "%", "#", "?",
        "\u{301}", "\u{20d0}", "\u{200b}", "\u{200d}", "\u{fe0f}", "\u{202e}", "\u{2066}", "\u{ad}", "\u{2800}", "\u{3164}", "\u{e0041}",
        "🐹", "👩", "ש", "https://", "push.apple.com", "fcm.googleapis.com", "xn--", "[::1]", "02-29", "13-01", "ABCD",
    ];
    (0..rng.random_range(0..24)).map(|_| pick(rng, PIECES)).collect()
}

#[test]
fn fuzz_names() {
    let accent = |c| matches!(c, '\u{300}'..='\u{36F}' | '\u{20D0}'..='\u{20FF}');
    fuzz(5_000, |rng| {
        let raw = text(rng);
        let shown = friends::shown(&raw);
        let mut accents = 0;
        for c in shown.chars() {
            assert!(!crate::api::invisible(c) || matches!(c, ' ' | '\u{200D}' | '\u{FE0F}'), "{raw:?} -> {shown:?}");
            // The two invisible ones that stay don't end a tower of accents.
            accents = if accent(c) { accents + 1 } else if matches!(c, '\u{200D}' | '\u{FE0F}') { accents } else { 0 };
            assert!(accents <= 2, "{raw:?} -> {shown:?}");
        }
        assert_eq!(friends::shown(&shown), shown, "{raw:?}");

        let max = rng.random_range(1..=32);
        if let Ok(name) = crate::api::clean_name("name", &raw, max) {
            assert!(name == raw.trim() && (1..=max).contains(&name.chars().count()), "{raw:?}");
            assert!(!name.chars().any(char::is_control) && !name.chars().all(crate::api::invisible), "{raw:?}");
        }
    });
}

#[test]
fn fuzz_codes_and_push_addresses() {
    fuzz(5_000, |rng| {
        let raw = text(rng);
        if let Some(code) = codes::normalize(&raw) {
            assert_eq!(codes::normalize(&code).as_ref(), Some(&code), "{raw:?}");
            assert_eq!(code.len(), 9, "{raw:?}");
        }

        let host = pick(rng, &["push.apple.com", "a.push.apple.com", "evilpush.apple.com", "fcm.googleapis.com", "example.com", "127.0.0.1"]);
        let url = format!("{}{}{host}{}/{}", pick(rng, &["https://", "http://", "", "https:/", "HTTPS://"]), pick(rng, &["", "", "a@", "/"]), pick(rng, &["", "", ".", ":443", ":8443", ".evil.example"]), text(rng));
        for endpoint in [&raw, &url] {
            if push::known_service(endpoint, push::HOSTS) {
                let parsed = reqwest::Url::parse(endpoint).unwrap();
                let host = parsed.host_str().unwrap();
                assert!(parsed.scheme() == "https" && push::HOSTS.split(' ').any(|known| host == known || host.ends_with(&format!(".{known}"))), "{endpoint:?}");
                assert!(!endpoint.contains('\0'), "{endpoint:?}");
            }
        }
    });
}

#[test]
fn fuzz_special_days() {
    fuzz(5_000, |rng| {
        let raw: String = (0..4).map(|_| text(rng)).collect::<Vec<_>>().join(pick(rng, &[";", "|", "-", ""]));
        for day in SpecialDay::parse_list(&raw) {
            assert!(chrono::NaiveDate::from_ymd_opt(2024, day.month, day.day).is_some(), "{raw:?}");
            assert_eq!(day.text, day.text.trim(), "{raw:?}");
        }
        let (month, day) = (rng.random_range(1..=12), rng.random_range(1..=28));
        let parsed = SpecialDay::parse_list(&format!("{raw};{month:02}-{day}| hi ;{raw}"));
        assert!(parsed.iter().any(|d| (d.month, d.day, d.text.as_str()) == (month, day, "hi")), "{raw:?}");
    });
}

fn action(rng: &mut StdRng) -> Action {
    use ActionKind::*;
    Action {
        kind: pick(rng, &[Meal, Snack, Play, Clean, Pet, Lights]),
        won: rng.random(),
        game: pick(rng, &[Game::Leftright, Game::Catch, Game::Jump]),
        food: rng.random_bool(0.5).then(|| pick(rng, &Food::ALL)),
    }
}

/// How long until the next thing happens: seconds, hours, weeks, or a clock that went back.
fn jump(rng: &mut StdRng) -> Duration {
    match rng.random_range(0..20) {
        0 => Duration::days(rng.random_range(1..90)),
        1 => -Duration::seconds(rng.random_range(0..100_000)),
        2..=6 => Duration::hours(rng.random_range(1..30)),
        _ => Duration::milliseconds(rng.random_range(0..2_000_000)),
    }
}

/// A time zone, often one with unusual changes of its clocks.
fn zone(rng: &mut StdRng) -> Tz {
    use chrono_tz::{Africa, America, Antarctica, Australia, Europe, Pacific};
    if rng.random_bool(0.5) {
        pick(rng, &[Europe::Copenhagen, Europe::Dublin, America::Santiago, America::Havana, Australia::Lord_Howe, Pacific::Apia, Pacific::Kiritimati, Africa::Casablanca, Antarctica::Troll])
    } else {
        pick(rng, &TZ_VARIANTS)
    }
}

fn care(pet: &mut Pet, kind: ActionKind, now: DateTime<Utc>) {
    pet.act(Action { kind, won: 5, game: Game::Catch, food: None }, 90, now);
}

/// A life of random care and neglect, checked after every step.
#[test]
fn fuzz_life() {
    fuzz(20, |rng| {
        let tz = zone(rng);
        let mut now = Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap() + Duration::seconds(rng.random_range(0..10 * 365 * 86_400));
        // Days close by, so that they are reached.
        let special: Vec<SpecialDay> = (0..3)
            .flat_map(|i| {
                let date = (now + Duration::days(i * 9)).with_timezone(&tz).date_naive();
                SpecialDay::parse_list(&date.format("%m-%d|hooray").to_string())
            })
            .collect();
        let mut pet = Pet::new(now, rng.random());
        pet.find_egg(now);
        let mut notify = NotifyState::default();
        let mut once = HashSet::new();

        for step in 0..rng.random_range(1..100) {
            now += jump(rng);
            let before = (pet.stage, pet.hatched_at, pet.birthdays, pet.last_tick);
            let mut chance = StdRng::seed_from_u64(rng.random());
            let happenings = pet.tick(now, &mut Ctx { tz, special_days: &special, meadow: &[7], friends: &[8], roll: &mut || chance.random() });
            let what = format!("step {step} in {tz} at {now}");
            assert_eq!(pet.last_tick, now.max(before.3), "{what}");
            assert!(pet.stage as u8 >= before.0 as u8 && pet.birthdays >= before.2, "{what}");
            assert!(before.1.is_none() || pet.hatched_at == before.1, "{what}");
            for h in &happenings {
                match h {
                    Happening::Hatched | Happening::Grew(_) | Happening::NewEgg => assert!(once.insert(format!("{h:?}")), "{what}: {h:?} again"),
                    Happening::Birthday(n) => assert!(once.insert(format!("birthday {n}")), "{what}"),
                    _ => {}
                }
            }

            // A special day is marked once for each time it is that date.
            let (from, to) = (before.3.with_timezone(&tz).date_naive(), pet.last_tick.with_timezone(&tz).date_naive());
            let dates = from.iter_days().take_while(|d| *d <= to).filter(|d| SpecialDay::on(&special, *d).is_some()).count();
            assert!(happenings.iter().filter(|h| matches!(h, Happening::SpecialDay(_))).count() <= dates, "{what}");

            notify.record(&pet, &happenings);
            assert!(notify.due(&pet, now, tz).is_empty() || !is_quiet_hours(now, tz), "{what}");

            if rng.random_bool(0.6) {
                let a = action(rng);
                if matches!(a.kind, ActionKind::Meal | ActionKind::Snack) {
                    pet.ensure_favourite(rng.random());
                }
                pet.act(a, rng.random_range(60..=120), now);
            }
            if rng.random_bool(0.05) {
                pet.hug(now);
                pet.open_present(now);
            }
            for stat in [pet.fullness, pet.fun, pet.energy] {
                assert!((0.0..=100.0).contains(&stat), "{what}: {stat}");
            }
            assert!(pet.poops <= 4, "{what}");
            pet.celebration(now, tz, &special);

            // What is saved loads again as it was.
            let saved = serde_json::to_string(&pet).unwrap();
            let mut loaded: Pet = serde_json::from_str(&saved).unwrap();
            loaded.friend_visit = pet.friend_visit.clone();
            assert_eq!(serde_json::to_string(&loaded).unwrap(), saved, "{what}");
            pet = loaded;
        }

        // However long it was left alone, a few hours of care cheer it up again.
        now = now.max(pet.last_tick) + Duration::days(rng.random_range(0..60));
        for minutes in 0..48 * 60 {
            now += Duration::minutes(1);
            pet.tick(now, &mut Ctx { tz, special_days: &[], meadow: &[], friends: &[], roll: &mut || 1.0 });
            if minutes % 60 == 0 && pet.stage != Stage::Egg && !pet.asleep {
                for kind in [ActionKind::Clean, ActionKind::Meal, ActionKind::Play, ActionKind::Snack] {
                    care(&mut pet, kind, now);
                }
                if pet.mood() != Mood::Sad {
                    return;
                }
            }
        }
        assert_eq!(pet.stage, Stage::Egg, "still sad after two days of care in {tz} at {now}");
    });
}

/// The ticker saves every minute and a look reads in between, so it must not matter in how many goes the minutes pass.
#[test]
fn fuzz_time_in_pieces() {
    fuzz(100, |rng| {
        let tz = zone(rng);
        let start = Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap() + Duration::seconds(rng.random_range(0..10 * 365 * 86_400));
        let mut pet = Pet::new(start, rng.random());
        pet.find_egg(start);
        let mut pieces = pet.clone();
        let end = start + Duration::minutes(rng.random_range(1..20_000));
        let mut at_once = Vec::new();
        let mut in_pieces = Vec::new();
        let tick = |pet: &mut Pet, to| pet.tick(to, &mut Ctx { tz, special_days: &[], meadow: &[], friends: &[], roll: &mut || 1.0 });
        at_once.extend(tick(&mut pet, end));
        while pieces.last_tick < end {
            let to = (pieces.last_tick + Duration::minutes(rng.random_range(1..500))).min(end);
            in_pieces.extend(tick(&mut pieces, to));
        }
        assert_eq!(at_once, in_pieces, "{tz} from {start} to {end}");
        assert_eq!(serde_json::to_value(&pet).unwrap(), serde_json::to_value(&pieces).unwrap(), "{tz} from {start} to {end}");
    });
}
