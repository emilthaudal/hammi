//! The pet simulation. Pure logic: no I/O, all time passed in explicitly.
//! Rules are documented in docs/DESIGN.md.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Timelike, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

const HATCH_AFTER: Duration = Duration::minutes(5);
const KID_AT_HOURS: i64 = 24;
const ADULT_AT_HOURS: i64 = 96;
const MAX_POOPS: u8 = 4;
const PET_CARE_COOLDOWN: Duration = Duration::minutes(10);
/// Fun from each cuddle within one cuddle window; later cuddles give none.
const CUDDLE_FUN: [f64; 3] = [5.0, 3.0, 1.0];
const SNACK_WINDOW: Duration = Duration::hours(1);
const SNACKS_PER_WINDOW: usize = 3;
const SNACK_CARE_COOLDOWN: Duration = Duration::minutes(30);
const FAVOURITE_BONUS_FUN: f64 = 8.0;
const WISH_CHANCE_PER_MINUTE: f64 = 1.0 / 240.0;
const WISH_LASTS: Duration = Duration::hours(2);
const WISH_BONUS_FUN: f64 = 15.0;
const STARRY_WISHES: u32 = 7;
const BLOSSOM_LEAST: u32 = 4;
const DREAMY_NIGHTS: u32 = 3;
/// Dreamy also takes this much food, and this many plays and cuddles together.
const DREAMY_CARE: u32 = 4;
/// From this age on the household may start a new egg.
const NEW_EGG_AFTER: Duration = Duration::days(14);
/// How long a woken-up Hammi stays awake with nobody doing anything, by lights on / off.
const DOZE_OFF_LIGHTS_ON: Duration = Duration::minutes(10);
const DOZE_OFF_LIGHTS_OFF: Duration = Duration::minutes(5);
/// How often a new egg takes after someone in the Meadow.
const TRAIT_CHANCE: f64 = 0.6;
const VISIT_LASTS: Duration = Duration::hours(2);
/// At least this long between two visits; with the chance below that makes about one a week.
const VISIT_GAP: Duration = Duration::days(4);
const VISIT_CHANCE_PER_MINUTE: f64 = 1.0 / 1500.0;
/// Who looks after the pet while everyone is away.
pub const SITTER: &str = "Granny Hazel";
/// How long nobody has done anything when she comes. More than a day, so someone who drops by once a day never meets her.
const SITTER_AFTER: Duration = Duration::hours(30);
/// Every stat while she is here. Well cared for, with room for a meal from whoever comes back.
const SITTER_STATS: f64 = 90.0;
/// The start of the clock minute that `t` is in.
fn whole_minute(t: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp(t.timestamp().div_euclid(60) * 60, 0).unwrap_or(t)
}

/// Fun from the first hug of a visit, for both pets.
const HUG_FUN: f64 = 10.0;

/// A configured date to celebrate every year, e.g. a birthday.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecialDay {
    pub month: u32,
    pub day: u32,
    pub text: String,
}

impl SpecialDay {
    /// Parse `MM-DD|message;MM-DD|message`. Malformed entries are skipped.
    pub fn parse_list(raw: &str) -> Vec<SpecialDay> {
        raw.split(';')
            .filter_map(|entry| {
                let (date, text) = entry.split_once('|')?;
                let (m, d) = date.trim().split_once('-')?;
                let (month, day) = (m.parse().ok()?, d.parse().ok()?);
                NaiveDate::from_ymd_opt(2024, month, day)?;
                Some(SpecialDay { month, day, text: text.trim().to_string() })
            })
            .collect()
    }

    pub fn on(days: &[SpecialDay], date: NaiveDate) -> Option<&SpecialDay> {
        days.iter().find(|d| d.month == date.month() && d.day == date.day())
    }
}

/// Everything a tick needs from the outside world.
pub struct Ctx<'a> {
    pub tz: Tz,
    pub special_days: &'a [SpecialDay],
    /// The ids of the household's pets in the Meadow, who may come to visit.
    pub meadow: &'a [i64],
    /// The ids of the pets of its friends, who may come too.
    pub friends: &'a [i64],
    /// Uniform random number in [0, 1).
    pub roll: &'a mut dyn FnMut() -> f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    pub kind: ActionKind,
    pub until: DateTime<Utc>,
}

/// The latest visit from the Meadow, or from a friend's pet. There is only ever one, and the next has to wait until its
/// present is opened, so neither visits nor presents pile up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visit {
    /// The visiting pet's id.
    pub visitor: i64,
    pub until: DateTime<Utc>,
    /// The present it leaves behind has been opened.
    pub opened: bool,
    /// The two have hugged. Only the first hug of a visit does something.
    #[serde(default)]
    pub hugged: bool,
}

impl Visit {
    fn is_on(&self, now: DateTime<Utc>) -> bool {
        self.until > now
    }
}

/// One small way in which a pet is like someone in the Meadow. Only for looks and fun, never a stat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trait {
    Food(Food),
    /// A patch in the elder's colour over one ear. The pet's own `fur` stays what it is.
    Patch(Fur),
    /// The little habit that goes with the elder's form.
    Habit(Form),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakesAfter {
    pub name: String,
    pub what: Trait,
    /// The patch is the grey of an elder without a colour. `what` then says honey, which older versions of the server can read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grey: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Game {
    #[default]
    Leftright,
    Catch,
    Jump,
}

impl Game {
    fn title(self) -> &'static str {
        match self {
            Game::Leftright => "Left or Right",
            Game::Catch => "Seed Catch",
            Game::Jump => "Wheel Run",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Egg,
    Baby,
    Kid,
    Adult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    Chonky,
    Zoomy,
    Fluffy,
    Snuggly,
}

/// Grown into instead of the usual form after a particular, kind way of caring. See docs/DESIGN.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecretForm {
    Starry,
    Curious,
    Blossom,
    Dreamy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fur {
    Honey,
    Snow,
    Cocoa,
    Marmalade,
    Cookie,
    Midnight,
}

impl Fur {
    /// Each colour with its chance in percent. None is the original look, from before there were colours.
    const CHANCES: [(Option<Fur>, f64); 7] = [
        (Some(Fur::Honey), 25.0),
        (None, 1.0),
        (Some(Fur::Snow), 22.0),
        (Some(Fur::Cocoa), 22.0),
        (Some(Fur::Marmalade), 18.0),
        (Some(Fur::Cookie), 8.0),
        (Some(Fur::Midnight), 4.0),
    ];

    /// `roll` is uniform in [0, 1).
    fn pick(roll: f64) -> Option<Fur> {
        let mut left = roll * 100.0;
        for (fur, chance) in Fur::CHANCES {
            if left < chance {
                return fur;
            }
            left -= chance;
        }
        Some(Fur::Honey)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mood {
    Happy,
    Okay,
    Sad,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Care {
    pub meals: u32,
    pub snacks: u32,
    pub plays: u32,
    pub cleans: u32,
    pub pets: u32,
    #[serde(default)]
    pub wishes: u32,
    /// Nights with the lights off from midnight or earlier until the morning.
    #[serde(default)]
    pub cosy_nights: u32,
    /// Every different food eaten and game played.
    #[serde(default)]
    pub foods: Vec<Food>,
    #[serde(default)]
    pub games: Vec<Game>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pet {
    pub name: String,
    pub created_at: DateTime<Utc>,
    /// When someone first logged in and found the egg. The egg only starts hatching then.
    #[serde(default)]
    pub egg_found_at: Option<DateTime<Utc>>,
    pub hatched_at: Option<DateTime<Utc>>,
    pub stage: Stage,
    pub form: Option<Form>,
    /// Shown instead of `form`, which stays what it would have been for older versions of the app.
    #[serde(default)]
    pub secret_form: Option<SecretForm>,
    /// None for the original look: a pet from before there were colours, or a very lucky egg.
    #[serde(default)]
    pub fur: Option<Fur>,
    pub fullness: f64,
    pub fun: f64,
    pub energy: f64,
    pub poops: u8,
    pub poops_due: Vec<DateTime<Utc>>,
    pub asleep: bool,
    pub napping: bool,
    pub lights_off: bool,
    /// Whether the lights were off at the last midnight.
    #[serde(default)]
    pub tucked_in: bool,
    pub care: Care,
    pub last_counted_pet: Option<DateTime<Utc>>,
    pub last_tick: DateTime<Utc>,
    #[serde(default)]
    pub wish: Option<Wish>,
    /// How many weekly birthdays have been celebrated.
    #[serde(default)]
    pub birthdays: u32,
    /// Local date of the last tick, to notice when a new day starts.
    #[serde(default)]
    pub last_local_date: Option<NaiveDate>,
    /// Snacks eaten in the last hour.
    #[serde(default)]
    pub recent_snacks: Vec<DateTime<Utc>>,
    #[serde(default)]
    pub last_counted_snack: Option<DateTime<Utc>>,
    /// Start of the current cuddle window and how many cuddles it has had.
    #[serde(default)]
    pub cuddle_window: Option<(DateTime<Utc>, u32)>,
    /// Secret until someone feeds it and `favourite_known` flips.
    #[serde(default)]
    pub favourite_food: Option<Food>,
    #[serde(default)]
    pub favourite_known: bool,
    /// Set while Hammi is up past its sleep because someone woke it: when anyone last did something.
    /// Hammi dozes off again after a quiet spell.
    #[serde(default)]
    pub groggy_since: Option<DateTime<Utc>>,
    /// None for a pet that takes after nobody, and for every pet from before family traits.
    #[serde(default)]
    pub takes_after: Option<TakesAfter>,
    #[serde(default)]
    pub visit: Option<Visit>,
    /// The latest visit from a friend's pet. Stored in a table of its own, see `friend_visits`.
    #[serde(skip)]
    pub friend_visit: Option<Visit>,
    /// When anyone last did something. None for a pet from before there was a sitter.
    #[serde(default)]
    pub tended_at: Option<DateTime<Utc>>,
    /// Since when the sitter is here. Time stands still for the pet until someone is back.
    #[serde(default)]
    pub sitter_since: Option<DateTime<Utc>>,
    /// How long time stood still during earlier stays, which doesn't count towards its age.
    #[serde(default)]
    pub paused_ms: i64,
}

/// Something that happened during a tick, for the event log and notifications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happening {
    Hatched,
    Grew(Stage),
    FellAsleep,
    WokeUp,
    Pooped,
    Wished(ActionKind),
    Birthday(u32),
    SpecialDay(String),
    NewEgg,
    /// A family trait shows for the first time; the line for the diary.
    TookAfter(String),
    /// The pet with this id came by from the Meadow.
    Visited(i64),
    /// The pet with this id came by from a friend's home, in this clock minute.
    FriendVisited(i64, DateTime<Utc>),
    /// The sitter came to look after the pet.
    SitterCame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    Meal,
    Snack,
    Play,
    Clean,
    Pet,
    Lights,
}

#[derive(Debug, Clone, Copy)]
pub struct Action {
    pub kind: ActionKind,
    /// Mini-game score 0–5, only for `Play`.
    pub won: u8,
    pub game: Game,
    /// Only for `Meal` and `Snack`; defaults to seed mix / sunflower seed.
    pub food: Option<Food>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Food {
    Seeds,
    Carrot,
    Corn,
    Sunflower,
    Strawberry,
    Peanut,
}

impl Food {
    pub const ALL: [Food; 6] = [Food::Seeds, Food::Carrot, Food::Corn, Food::Sunflower, Food::Strawberry, Food::Peanut];

    pub fn is_meal(self) -> bool {
        matches!(self, Food::Seeds | Food::Carrot | Food::Corn)
    }

    /// As in "fed Hammi a carrot" / "gave Hammi a strawberry".
    fn serving(self) -> &'static str {
        match self {
            Food::Seeds => "a bowl of seed mix",
            Food::Carrot => "a carrot",
            Food::Corn => "some corn",
            Food::Sunflower => "a sunflower seed",
            Food::Strawberry => "a strawberry",
            Food::Peanut => "a peanut",
        }
    }

    /// As in "Hammi's favourite food is strawberries".
    fn plural(self) -> &'static str {
        match self {
            Food::Seeds => "seed mix",
            Food::Carrot => "carrots",
            Food::Corn => "corn",
            Food::Sunflower => "sunflower seeds",
            Food::Strawberry => "strawberries",
            Food::Peanut => "peanuts",
        }
    }
}

pub fn birthday_text(name: &str, weeks: u32) -> String {
    match weeks {
        1 => format!("{name} is 1 week old today! 🎂"),
        n => format!("{name} is {n} weeks old today! 🎂"),
    }
}

impl ActionKind {
    /// "a snack", as in "granted Hammi's wish for a snack".
    pub fn wish_noun(self) -> &'static str {
        match self {
            ActionKind::Meal => "a meal",
            ActionKind::Snack => "a snack",
            ActionKind::Play => "a game",
            ActionKind::Clean => "a tidy cage",
            ActionKind::Pet => "a cuddle",
            ActionKind::Lights => "the lights",
        }
    }
}

pub struct Outcome {
    pub reaction: &'static str,
    /// Log line describing what the player did, without the player's name ("fed Hammi a meal").
    pub log: Option<String>,
    /// A second diary line for a discovery, e.g. finding out the favourite food.
    pub discovery: Option<String>,
}

impl Outcome {
    fn quiet(reaction: &'static str) -> Self {
        Outcome { reaction, log: None, discovery: None }
    }

    fn logged(reaction: &'static str, log: String) -> Self {
        Outcome { reaction, log: Some(log), discovery: None }
    }
}

fn is_night(at: DateTime<Utc>, tz: Tz) -> bool {
    let t = at.with_timezone(&tz).time();
    let sleep = NaiveTime::from_hms_opt(21, 30, 0).unwrap();
    let wake = NaiveTime::from_hms_opt(7, 30, 0).unwrap();
    t >= sleep || t < wake
}

pub fn is_quiet_hours(at: DateTime<Utc>, tz: Tz) -> bool {
    let t = at.with_timezone(&tz).time();
    t >= NaiveTime::from_hms_opt(22, 0, 0).unwrap() || t < NaiveTime::from_hms_opt(8, 0, 0).unwrap()
}

fn add_new<T: PartialEq>(seen: &mut Vec<T>, item: T) {
    if !seen.contains(&item) {
        seen.push(item);
    }
}

impl Care {
    /// The first one that fits, the hardest to come by first.
    fn secret_form(&self) -> Option<SecretForm> {
        let kinds = [self.meals + self.snacks, self.plays, self.cleans, self.pets];
        let (least, most) = (*kinds.iter().min().unwrap(), *kinds.iter().max().unwrap());
        if self.wishes >= STARRY_WISHES {
            Some(SecretForm::Starry)
        } else if self.foods.len() == Food::ALL.len() && self.games.len() == 3 {
            Some(SecretForm::Curious)
        } else if least >= BLOSSOM_LEAST && 2 * least >= most {
            Some(SecretForm::Blossom)
        } else if self.cosy_nights >= DREAMY_NIGHTS
            && self.meals + self.snacks >= DREAMY_CARE
            && self.plays + self.pets >= DREAMY_CARE
        {
            Some(SecretForm::Dreamy)
        } else {
            None
        }
    }
}

impl Pet {
    /// A new egg. `roll` is uniform in [0, 1) and decides its colour.
    pub fn new(now: DateTime<Utc>, roll: f64) -> Self {
        Pet {
            name: "Hammi".into(),
            created_at: now,
            egg_found_at: None,
            hatched_at: None,
            stage: Stage::Egg,
            form: None,
            secret_form: None,
            fur: Fur::pick(roll),
            fullness: 70.0,
            fun: 70.0,
            energy: 100.0,
            poops: 0,
            poops_due: Vec::new(),
            asleep: false,
            napping: false,
            lights_off: false,
            tucked_in: false,
            care: Care::default(),
            last_counted_pet: None,
            last_tick: now,
            wish: None,
            birthdays: 0,
            last_local_date: None,
            recent_snacks: Vec::new(),
            last_counted_snack: None,
            cuddle_window: None,
            favourite_food: None,
            favourite_known: false,
            groggy_since: None,
            takes_after: None,
            visit: None,
            friend_visit: None,
            tended_at: None,
            sitter_since: None,
            paused_ms: 0,
        }
    }

    /// When the egg hatches, once someone has found it.
    pub fn hatches_at(&self) -> Option<DateTime<Utc>> {
        (self.stage == Stage::Egg).then_some(self.egg_found_at? + HATCH_AFTER)
    }

    /// Start the hatching countdown on the first login. Returns true if this login found the egg.
    pub fn find_egg(&mut self, now: DateTime<Utc>) -> bool {
        let found = self.stage == Stage::Egg && self.egg_found_at.is_none();
        if found {
            self.egg_found_at = Some(now);
            self.tended_at = Some(now);
        }
        found
    }

    /// Time since it hatched, without the time that stood still.
    pub fn age(&self, at: DateTime<Utc>) -> Option<Duration> {
        let until = self.sitter_since.map_or(at, |since| since.min(at));
        Some(until - self.hatched_at? - Duration::milliseconds(self.paused_ms))
    }

    /// An adult that has been around for two weeks may move to the Meadow and make room for a new egg.
    pub fn offers_egg(&self, at: DateTime<Utc>) -> bool {
        self.stage == Stage::Adult && self.age(at).is_some_and(|age| age >= NEW_EGG_AFTER)
    }

    /// The egg that takes this pet's place, found by whoever accepted it.
    pub fn successor(&self, name: String, now: DateTime<Utc>, roll: f64) -> Pet {
        // This pet already marked today's special day, if there is one. A visitor's present waits for the new pet.
        let mut egg = Pet {
            name,
            egg_found_at: Some(now),
            tended_at: Some(now),
            last_local_date: self.last_local_date,
            visit: self.visit.clone(),
            friend_visit: self.friend_visit.clone(),
            ..Pet::new(now, roll)
        };
        egg.end_visit(now);
        egg
    }

    /// Perhaps take after `elder`, from the Meadow, in one small way. `roll` yields uniform numbers in [0, 1).
    pub fn take_after(&mut self, elder: &Pet, roll: &mut dyn FnMut() -> f64) {
        if roll() >= TRAIT_CHANCE {
            return;
        }
        let patch = elder.fur.unwrap_or(Fur::Honey);
        let ways: Vec<Trait> = [
            elder.favourite_food.filter(|_| elder.favourite_known).map(Trait::Food),
            (self.fur != elder.fur).then_some(Trait::Patch(patch)),
            elder.form.map(Trait::Habit),
        ]
        .into_iter()
        .flatten()
        .collect();
        let Some(&what) = ways.get((roll() * ways.len() as f64) as usize) else { return };
        if let Trait::Food(food) = what {
            self.favourite_food = Some(food);
        }
        let grey = matches!(what, Trait::Patch(_)) && elder.fur.is_none();
        self.takes_after = Some(TakesAfter { name: elder.name.clone(), what, grey });
    }

    /// The patch over its ear, once hatched.
    pub fn patch(&self) -> Option<Fur> {
        match self.takes_after.as_ref()?.what {
            Trait::Patch(fur) if self.stage != Stage::Egg => Some(fur),
            _ => None,
        }
    }

    /// Whether that patch is the grey of the original look.
    pub fn grey_patch(&self) -> bool {
        self.patch().is_some() && self.takes_after.as_ref().is_some_and(|t| t.grey)
    }

    /// The habit it has from someone in the Meadow, once it is old enough.
    pub fn habit(&self) -> Option<Form> {
        match self.takes_after.as_ref()?.what {
            Trait::Habit(form) if matches!(self.stage, Stage::Kid | Stage::Adult) => Some(form),
            _ => None,
        }
    }

    /// The one line about a patch or a habit, for the moment it starts to show.
    fn trait_line(&self) -> Option<String> {
        let (name, elder) = (&self.name, &self.takes_after.as_ref()?.name);
        if let Some(fur) = self.patch() {
            let colour = match fur {
                _ if self.grey_patch() => "soft grey",
                Fur::Honey => "honey-coloured",
                Fur::Snow => "snow white",
                Fur::Cocoa => "cocoa brown",
                Fur::Marmalade => "marmalade orange",
                Fur::Cookie => "cookie grey",
                Fur::Midnight => "midnight blue",
            };
            return Some(format!("{name} has a {colour} patch over one ear, the colour of {elder} 💛"));
        }
        let habit = match self.habit()? {
            Form::Chonky => "stuffs its cheeks now and then",
            Form::Zoomy => "loves a sudden little dash",
            Form::Fluffy => "likes to wash its face",
            Form::Snuggly => "blows a little heart now and then",
        };
        Some(format!("{name} {habit}, just like {elder} 💛"))
    }

    /// Who is here from the Meadow right now.
    pub fn visitor(&self, now: DateTime<Utc>) -> Option<i64> {
        self.visit.as_ref().filter(|v| v.is_on(now)).map(|v| v.visitor)
    }

    /// Whether a friend's pet is here right now.
    pub fn friend_is_here(&self, now: DateTime<Utc>) -> bool {
        self.friend_visit.as_ref().is_some_and(|v| v.is_on(now))
    }

    /// Who left a present that nobody has opened yet.
    pub fn present_from(&self, now: DateTime<Utc>) -> Option<i64> {
        self.left_present(&self.visit, now).map(|v| v.visitor)
    }

    pub fn has_friends_present(&self, now: DateTime<Utc>) -> bool {
        self.left_present(&self.friend_visit, now).is_some()
    }

    fn left_present<'a>(&self, visit: &'a Option<Visit>, now: DateTime<Utc>) -> Option<&'a Visit> {
        visit.as_ref().filter(|v| !v.is_on(now) && !v.opened && self.stage != Stage::Egg)
    }

    pub fn end_visit(&mut self, at: DateTime<Utc>) {
        for visit in [&mut self.visit, &mut self.friend_visit].into_iter().flatten() {
            visit.until = visit.until.min(at);
        }
    }

    pub fn open_present(&mut self, now: DateTime<Utc>) {
        if let Some(visit) = [&mut self.visit, &mut self.friend_visit].into_iter().flatten().find(|v| !v.is_on(now) && !v.opened) {
            visit.opened = true;
        }
    }

    /// Hug whoever is visiting. None when nobody is, otherwise whether it is the first hug of the visit.
    pub fn hug(&mut self, now: DateTime<Utc>) -> Option<bool> {
        let visit = [&mut self.visit, &mut self.friend_visit].into_iter().flatten().find(|v| v.is_on(now))?;
        let first = !std::mem::replace(&mut visit.hugged, true);
        if first {
            self.enjoy_hug();
        }
        Some(first)
    }

    /// More fun and nothing else: no care, no wish, and it sleeps on if it was asleep.
    pub fn enjoy_hug(&mut self) {
        self.fun = (self.fun + HUG_FUN).min(100.0);
    }

    /// What Hammi is celebrating today, if anything: (kind, text) with kind "special" or "birthday".
    pub fn celebration(&self, now: DateTime<Utc>, tz: Tz, special_days: &[SpecialDay]) -> Option<(&'static str, String)> {
        if let Some(day) = SpecialDay::on(special_days, now.with_timezone(&tz).date_naive()) {
            return Some(("special", day.text.clone()));
        }
        // Time stands still, and a birthday would go on until someone is back.
        if self.sitter_since.is_some() {
            return None;
        }
        let age = self.age(now)?;
        let in_birthday_day = age >= Duration::days(7) && age.num_days() % 7 == 0;
        in_birthday_day.then(|| ("birthday", birthday_text(&self.name, (age.num_days() / 7) as u32)))
    }

    pub fn mood(&self) -> Mood {
        let score = (self.fullness + self.fun + self.energy) / 3.0 - 8.0 * self.poops as f64;
        if score >= 60.0 {
            Mood::Happy
        } else if score >= 30.0 {
            Mood::Okay
        } else {
            Mood::Sad
        }
    }

    /// Bring the pet up to `now`. When nobody has done anything for a while the sitter comes, and nothing happens after that.
    pub fn live(&mut self, now: DateTime<Utc>, ctx: &mut Ctx) -> Vec<Happening> {
        let due = *self.tended_at.get_or_insert(now) + SITTER_AFTER;
        let mut out = Vec::new();
        if self.sitter_since.is_none() {
            out = self.tick(now.min(due.max(self.last_tick)), ctx);
            while self.last_tick < now && !self.sitter_can_come(ctx.tz) {
                out.extend(self.tick(now.min(self.last_tick + Duration::minutes(1)), ctx));
            }
            if self.last_tick >= due && self.sitter_can_come(ctx.tz) {
                self.welcome_sitter();
                out.push(Happening::SitterCame);
            }
        }
        if self.sitter_since.is_some() {
            self.last_tick = self.last_tick.max(now);
        }
        out
    }

    /// She doesn't wake anyone.
    fn sitter_can_come(&self, tz: Tz) -> bool {
        self.stage != Stage::Egg && !self.asleep && !is_night(self.last_tick, tz)
    }

    /// Someone asks her to come now, whatever the time. Returns whether she did: not to an egg, and not when she is here.
    pub fn call_sitter(&mut self) -> bool {
        let comes = self.stage != Stage::Egg && self.sitter_since.is_none();
        if comes {
            (self.asleep, self.napping) = (false, false);
            self.welcome_sitter();
        }
        comes
    }

    fn welcome_sitter(&mut self) {
        let at = self.last_tick;
        self.sitter_since = Some(at);
        (self.fullness, self.fun, self.energy) = (SITTER_STATS, SITTER_STATS, SITTER_STATS);
        self.poops = 0;
        self.poops_due.clear();
        self.wish = None;
        self.lights_off = false;
        self.groggy_since = None;
        self.end_visit(at);
    }

    /// Someone is here and does something. Time goes on if the sitter was here; returns whether she was.
    pub fn tended(&mut self, now: DateTime<Utc>, tz: Tz) -> bool {
        self.tended_at = Some(now);
        let Some(since) = self.sitter_since.take() else { return false };
        self.paused_ms += (now - since).num_milliseconds();
        // Today began while she was here, and with the lights on.
        self.last_local_date = Some(now.with_timezone(&tz).date_naive());
        self.tucked_in = false;
        // At night it stays up for a moment, to see who is back.
        self.groggy_since = is_night(now, tz).then_some(now);
        true
    }

    /// Advance the simulation to `now` in steps of at most one minute.
    pub fn tick(&mut self, now: DateTime<Utc>, ctx: &mut Ctx) -> Vec<Happening> {
        let mut out = Vec::new();
        while self.last_tick < now {
            let step_end = (self.last_tick + Duration::minutes(1)).min(now);
            let hours = (step_end - self.last_tick).num_milliseconds() as f64 / 3_600_000.0;
            self.step(step_end, hours, ctx, &mut out);
            self.last_tick = step_end;
        }
        // An older server doesn't know about friends, so it leaves their visit going on when Hammi falls asleep or moves out.
        if self.stage == Stage::Egg || self.asleep || self.lights_off {
            self.end_visit(now);
        }
        out
    }

    fn step(&mut self, at: DateTime<Utc>, hours: f64, ctx: &mut Ctx, out: &mut Vec<Happening>) {
        let tz = ctx.tz;
        let today = at.with_timezone(&tz).date_naive();
        if self.last_local_date != Some(today) {
            self.last_local_date = Some(today);
            self.tucked_in = self.lights_off;
            if let Some(day) = SpecialDay::on(ctx.special_days, today) {
                out.push(Happening::SpecialDay(day.text.clone()));
            }
        }

        if self.stage == Stage::Egg {
            if self.hatches_at().is_some_and(|h| at >= h) {
                self.stage = Stage::Baby;
                self.hatched_at = Some(at);
                out.push(Happening::Hatched);
                if self.patch().is_some() {
                    out.extend(self.trait_line().map(Happening::TookAfter));
                }
            }
            return;
        }

        if self.asleep {
            self.fullness -= 2.0 * hours;
            self.energy += if self.lights_off { 19.0 } else { 15.0 } * hours;
        } else {
            self.fullness -= 6.0 * hours;
            self.fun -= 8.0 * hours;
            self.energy -= 5.5 * hours;
        }
        self.clamp();

        let night = is_night(at, tz);
        if self.asleep {
            if self.napping && night {
                self.napping = false;
            }
            let done = if self.napping { self.energy >= 100.0 } else { !night };
            if done {
                if !self.napping && self.lights_off && self.tucked_in {
                    self.care.cosy_nights += 1;
                }
                self.asleep = false;
                self.napping = false;
                self.lights_off = false;
                out.push(Happening::WokeUp);
            }
        } else if let Some(last) = self.groggy_since {
            let sleepy = night || self.energy < 10.0;
            let doze_after = if self.lights_off { DOZE_OFF_LIGHTS_OFF } else { DOZE_OFF_LIGHTS_ON };
            if !sleepy {
                self.groggy_since = None;
            } else if at - last >= doze_after {
                self.fall_asleep(night, at, out);
            }
        } else if night || self.energy < 10.0 {
            self.fall_asleep(night, at, out);
        }

        if self.wish.is_some_and(|w| w.until <= at) {
            self.wish = None;
        }
        let hour = at.with_timezone(&tz).hour();
        // Chance gets one roll in every clock minute, by the step that enters it, so it makes no difference how often someone does
        // something: a wish doesn't come any sooner, and a friend can't tell from its pet's visits when someone here was around.
        let minute = whole_minute(at);
        let new_minute = minute > self.last_tick;
        if new_minute && self.wish.is_none() && !self.asleep && (9..20).contains(&hour) && (ctx.roll)() < WISH_CHANCE_PER_MINUTE {
            let mut options = vec![ActionKind::Snack, ActionKind::Pet];
            if self.fullness < 80.0 {
                options.push(ActionKind::Meal);
            }
            if self.energy > 20.0 {
                options.push(ActionKind::Play);
            }
            if self.poops > 0 {
                options.push(ActionKind::Clean);
            }
            let pick = ((ctx.roll)() * options.len() as f64) as usize;
            let kind = options[pick.min(options.len() - 1)];
            self.wish = Some(Wish { kind, until: at + WISH_LASTS });
            out.push(Happening::Wished(kind));
        }

        // Early enough in the day, and with enough energy, to be over before Hammi sleeps.
        let free = [&self.visit, &self.friend_visit].into_iter().flatten().all(|v| v.opened && minute - v.until >= VISIT_GAP);
        let guests = ctx.meadow.len() + ctx.friends.len();
        let up = !self.asleep && !self.lights_off && self.groggy_since.is_none() && self.energy > 30.0;
        if new_minute && guests > 0 && free && up && (9..18).contains(&hour) && (ctx.roll)() < VISIT_CHANCE_PER_MINUTE {
            let i = ((ctx.roll)() * guests as f64) as usize;
            let visit = |visitor| Some(Visit { visitor, until: minute + VISIT_LASTS, opened: false, hugged: false });
            if let Some(&elder) = ctx.meadow.get(i) {
                self.visit = visit(elder);
                out.push(Happening::Visited(elder));
            } else {
                let friend = ctx.friends[i - ctx.meadow.len()];
                self.friend_visit = visit(friend);
                out.push(Happening::FriendVisited(friend, minute));
            }
        }

        let before = self.poops_due.len();
        self.poops_due.retain(|due| *due > at);
        for _ in self.poops_due.len()..before {
            if self.poops < MAX_POOPS {
                self.poops += 1;
                out.push(Happening::Pooped);
            }
        }

        if let Some(age) = self.age(at) {
            if self.stage == Stage::Baby && age >= Duration::hours(KID_AT_HOURS) {
                self.stage = Stage::Kid;
                out.push(Happening::Grew(Stage::Kid));
                if self.habit().is_some() {
                    out.extend(self.trait_line().map(Happening::TookAfter));
                }
            } else if self.stage == Stage::Kid && age >= Duration::hours(ADULT_AT_HOURS) {
                self.stage = Stage::Adult;
                self.form = Some(self.adult_form());
                self.secret_form = self.care.secret_form();
                out.push(Happening::Grew(Stage::Adult));
            }
            if age >= Duration::days(7 * (self.birthdays as i64 + 1)) {
                self.birthdays += 1;
                out.push(Happening::Birthday(self.birthdays));
            }
            // Only the step that crosses the line, so a pet that is already older never announces it.
            if self.offers_egg(at) && !self.offers_egg(self.last_tick) {
                out.push(Happening::NewEgg);
            }
        }
    }

    fn fall_asleep(&mut self, night: bool, at: DateTime<Utc>, out: &mut Vec<Happening>) {
        self.asleep = true;
        self.napping = !night;
        self.groggy_since = None;
        self.wish = None;
        self.end_visit(at);
        out.push(Happening::FellAsleep);
    }

    /// The kind of care Hammi got most decides its adult form. Ties go to snuggly.
    /// There is never more to clean up than there were meals, so a clean counts for one and a half.
    fn adult_form(&self) -> Form {
        let c = &self.care;
        let candidates = [
            (Form::Snuggly, 2 * c.pets),
            (Form::Chonky, 2 * (c.meals + c.snacks)),
            (Form::Zoomy, 2 * c.plays),
            (Form::Fluffy, 3 * c.cleans),
        ];
        // max_by_key returns the last max, so iterate reversed to make the first entry win ties.
        candidates.iter().rev().max_by_key(|(_, n)| *n).map(|(f, _)| *f).unwrap()
    }

    fn clamp(&mut self) {
        self.fullness = self.fullness.clamp(0.0, 100.0);
        self.fun = self.fun.clamp(0.0, 100.0);
        self.energy = self.energy.clamp(0.0, 100.0);
    }

    /// Apply a player action. `poop_delay_minutes` is only used by meals.
    pub fn act(&mut self, action: Action, poop_delay_minutes: i64, now: DateTime<Utc>) -> Outcome {
        let mut outcome = self.act_inner(action, poop_delay_minutes, now);
        if self.groggy_since.is_some() {
            self.groggy_since = Some(now);
        }
        let ate = matches!(action.kind, ActionKind::Meal | ActionKind::Snack) && outcome.log.is_some();
        if ate && action.food.is_some() && self.favourite_food == action.food {
            self.fun = (self.fun + FAVOURITE_BONUS_FUN).min(100.0);
            outcome.reaction = "favourite";
            if !self.favourite_known {
                self.favourite_known = true;
                let food = self.favourite_food.unwrap().plural();
                let elder = match &self.takes_after {
                    Some(TakesAfter { name, what: Trait::Food(_), .. }) => format!(", just like {name}'s"),
                    _ => String::new(),
                };
                outcome.discovery = Some(format!("found out {}'s favourite food is {food}{elder}!", self.name));
            }
        }
        let granted = outcome.log.is_some() || outcome.reaction == "love";
        if granted && self.wish.is_some_and(|w| w.kind == action.kind) {
            self.wish = None;
            self.care.wishes += 1;
            self.fun = (self.fun + WISH_BONUS_FUN).min(100.0);
            outcome.reaction = "delighted";
            outcome.log = Some(format!("granted {}'s wish for {}", self.name, action.kind.wish_noun()));
        }
        outcome
    }

    /// Pick the secret favourite food if it hasn't been picked yet. `roll` is uniform in [0, 1).
    pub fn ensure_favourite(&mut self, roll: f64) {
        if self.favourite_food.is_none() {
            let i = ((roll * Food::ALL.len() as f64) as usize).min(Food::ALL.len() - 1);
            self.favourite_food = Some(Food::ALL[i]);
        }
    }

    fn act_inner(&mut self, Action { kind, won, game, food }: Action, poop_delay_minutes: i64, now: DateTime<Utc>) -> Outcome {
        let name = self.name.clone();
        if self.stage == Stage::Egg {
            return Outcome::quiet(if kind == ActionKind::Pet { "love" } else { "egg" });
        }
        let needs_awake = matches!(kind, ActionKind::Meal | ActionKind::Snack | ActionKind::Play);
        if needs_awake && self.asleep {
            return Outcome::quiet("asleep");
        }

        let outcome = match kind {
            ActionKind::Meal => {
                if self.fullness >= 95.0 {
                    return Outcome::quiet("full");
                }
                self.fullness += 35.0;
                self.poops_due.push(now + Duration::minutes(poop_delay_minutes));
                self.care.meals += 1;
                let food = food.unwrap_or(Food::Seeds);
                add_new(&mut self.care.foods, food);
                Outcome::logged("yum", format!("fed {name} {}", food.serving()))
            }
            ActionKind::Snack => {
                self.recent_snacks.retain(|t| now - *t < SNACK_WINDOW);
                if self.recent_snacks.len() >= SNACKS_PER_WINDOW {
                    return Outcome::quiet("full");
                }
                self.recent_snacks.push(now);
                self.fullness += 8.0;
                self.fun += 12.0;
                if self.last_counted_snack.is_none_or(|t| now - t >= SNACK_CARE_COOLDOWN) {
                    self.last_counted_snack = Some(now);
                    self.care.snacks += 1;
                }
                let food = food.unwrap_or(Food::Sunflower);
                add_new(&mut self.care.foods, food);
                Outcome::logged("yum", format!("gave {name} {}", food.serving()))
            }
            ActionKind::Play => {
                let won = won.min(5);
                self.fun += 10.0 + 6.0 * won as f64;
                self.energy -= 8.0;
                self.care.plays += 1;
                add_new(&mut self.care.games, game);
                Outcome::logged("happy", format!("played {} with {name} and won {won}/5", game.title()))
            }
            ActionKind::Clean => {
                if self.poops == 0 {
                    return Outcome::quiet("nothing");
                }
                self.poops = 0;
                self.care.cleans += 1;
                Outcome::logged("clean", format!("tidied {name}'s cage"))
            }
            ActionKind::Pet => {
                if self.asleep {
                    // A tap wakes Hammi, sleepy but happy to see you.
                    self.asleep = false;
                    self.napping = false;
                    self.groggy_since = Some(now);
                    return Outcome::logged("yawn", format!("woke {name} up"));
                }
                let cuddles = match self.cuddle_window {
                    Some((start, n)) if now - start < PET_CARE_COOLDOWN => n + 1,
                    _ => 1,
                };
                let start = if cuddles == 1 { now } else { self.cuddle_window.unwrap().0 };
                self.cuddle_window = Some((start, cuddles));
                self.fun += CUDDLE_FUN.get(cuddles as usize - 1).copied().unwrap_or(0.0);
                let counts = self.last_counted_pet.is_none_or(|t| now - t >= PET_CARE_COOLDOWN);
                if counts {
                    self.last_counted_pet = Some(now);
                    self.care.pets += 1;
                    Outcome::logged("love", format!("cuddled {name}"))
                } else {
                    Outcome::quiet("love")
                }
            }
            ActionKind::Lights => {
                self.lights_off = !self.lights_off;
                if self.lights_off {
                    self.end_visit(now);
                    Outcome::quiet("lights_off")
                } else {
                    Outcome::quiet("lights_on")
                }
            }
        };
        self.clamp();
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const TZ: Tz = chrono_tz::Europe::Copenhagen;

    /// Noon local time on a fixed day, so the pet starts awake.
    fn noon() -> DateTime<Utc> {
        TZ.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap().with_timezone(&Utc)
    }

    fn hatched(now: DateTime<Utc>) -> Pet {
        let mut p = Pet::new(now - Duration::minutes(6), 0.0);
        p.find_egg(now - Duration::minutes(6));
        p.t(now);
        p
    }

    impl Pet {
        /// Tick with no wishes and no special days.
        fn t(&mut self, now: DateTime<Utc>) -> Vec<Happening> {
            self.tick(now, &mut Ctx { tz: TZ, special_days: &[], meadow: &[], friends: &[], roll: &mut || 1.0 })
        }

        fn a(&mut self, kind: ActionKind, won: u8, poop_delay: i64, now: DateTime<Utc>) -> Outcome {
            self.act(Action { kind, won, game: Game::Leftright, food: None }, poop_delay, now)
        }
    }

    #[test]
    fn favourite_food_is_discovered_once_and_gives_extra_fun() {
        let mut p = hatched(noon());
        p.ensure_favourite(0.7); // index 4: strawberry
        p.ensure_favourite(0.0);
        assert_eq!(p.favourite_food, Some(Food::Strawberry), "picked once, then kept");

        let snack = |food| Action { kind: ActionKind::Snack, won: 0, game: Game::Leftright, food: Some(food) };
        let o = p.act(snack(Food::Peanut), 0, noon());
        assert_eq!((o.reaction, o.log.as_deref()), ("yum", Some("gave Hammi a peanut")));

        p.fun = 50.0;
        let o = p.act(snack(Food::Strawberry), 0, noon());
        assert_eq!(o.reaction, "favourite");
        assert_eq!(o.discovery.as_deref(), Some("found out Hammi's favourite food is strawberries!"));
        assert!((p.fun - 70.0).abs() < 0.01, "12 + 8 favourite bonus, fun {}", p.fun);
        assert!(p.favourite_known);

        let o = p.act(snack(Food::Strawberry), 0, noon());
        assert_eq!(o.reaction, "favourite");
        assert!(o.discovery.is_none(), "only discovered once");
    }

    #[test]
    fn snacks_and_cuddles_wear_off_instead_of_being_spammable() {
        let mut p = hatched(noon());
        for i in 0..3 {
            assert_eq!(p.a(ActionKind::Snack, 0, 0, noon() + Duration::minutes(i)).reaction, "yum");
        }
        assert_eq!(p.a(ActionKind::Snack, 0, 0, noon() + Duration::minutes(5)).reaction, "full");
        assert_eq!(p.care.snacks, 1, "snacks count towards the adult form once per 30 minutes");
        assert_eq!(p.a(ActionKind::Snack, 0, 0, noon() + Duration::minutes(61)).reaction, "yum");

        let mut p = hatched(noon());
        p.fun = 50.0;
        for i in 0..6 {
            assert_eq!(p.a(ActionKind::Pet, 0, 0, noon() + Duration::seconds(i)).reaction, "love");
        }
        assert!((p.fun - 59.0).abs() < 0.01, "5 + 3 + 1 then nothing, fun {}", p.fun);
        p.a(ActionKind::Pet, 0, 0, noon() + Duration::minutes(11));
        assert!((p.fun - 64.0).abs() < 0.01, "a new window starts fresh");
    }

    #[test]
    fn wishes_appear_by_day_fade_and_can_be_granted() {
        let mut p = hatched(noon());
        let events = p.tick(noon() + Duration::minutes(2), &mut Ctx { tz: TZ, special_days: &[], meadow: &[], friends: &[], roll: &mut || 0.0 });
        assert!(matches!(events.as_slice(), [Happening::Wished(ActionKind::Snack)]));
        let fun = p.fun;
        let o = p.a(ActionKind::Snack, 0, 0, noon() + Duration::minutes(2));
        assert_eq!(o.reaction, "delighted");
        assert_eq!(o.log.as_deref(), Some("granted Hammi's wish for a snack"));
        assert!(p.fun >= fun + 12.0 + 15.0 - 0.1);
        assert!(p.wish.is_none());

        p.wish = Some(Wish { kind: ActionKind::Pet, until: noon() + Duration::hours(1) });
        p.t(noon() + Duration::minutes(61));
        assert!(p.wish.is_none(), "wishes fade quietly");

        let mut p = hatched(noon() + Duration::hours(9)); // 21:00, outside wish hours
        p.tick(noon() + Duration::hours(9) + Duration::minutes(5), &mut Ctx { tz: TZ, special_days: &[], meadow: &[], friends: &[], roll: &mut || 0.0 });
        assert!(p.wish.is_none());
    }

    #[test]
    fn celebrates_weekly_birthdays_and_special_days() {
        let mut p = hatched(noon());
        let events = p.t(noon() + Duration::days(7) + Duration::minutes(1));
        assert!(events.contains(&Happening::Birthday(1)));
        assert_eq!(
            p.celebration(noon() + Duration::days(7) + Duration::hours(1), TZ, &[]),
            Some(("birthday", "Hammi is 1 week old today! 🎂".to_string()))
        );
        assert_eq!(p.celebration(noon() + Duration::days(8) + Duration::hours(1), TZ, &[]), None);

        let days = SpecialDay::parse_list("06-02|Happy birthday, love! 💐; bad; 13-40|nope");
        assert_eq!(days.len(), 1);
        let mut p = hatched(noon());
        let events = p.tick(noon() + Duration::days(1), &mut Ctx { tz: TZ, special_days: &days, meadow: &[], friends: &[], roll: &mut || 1.0 });
        assert!(events.contains(&Happening::SpecialDay("Happy birthday, love! 💐".into())));
        assert_eq!(p.celebration(noon() + Duration::days(1), TZ, &days).unwrap().0, "special");
    }

    #[test]
    fn a_new_egg_turns_up_once_after_two_weeks() {
        let mut p = hatched(noon());
        let two_weeks = noon() + Duration::days(14);
        assert!(!p.t(two_weeks - Duration::minutes(5)).contains(&Happening::NewEgg));
        assert!(!p.offers_egg(p.last_tick));
        let eggs = |events: Vec<Happening>| events.iter().filter(|h| **h == Happening::NewEgg).count();
        assert_eq!(eggs(p.t(two_weeks + Duration::minutes(5))), 1);
        assert!(p.offers_egg(p.last_tick));
        assert_eq!(eggs(p.t(two_weeks + Duration::days(60))), 0, "never again");
    }

    #[test]
    fn egg_waits_to_be_found_then_hatches_after_five_minutes() {
        let mut p = Pet::new(noon(), 0.0);
        assert!(p.t(noon() + Duration::hours(3)).is_empty(), "nobody has logged in yet");
        assert_eq!(p.hatches_at(), None);

        let found = noon() + Duration::hours(3);
        assert!(p.find_egg(found));
        assert!(!p.find_egg(found + Duration::minutes(1)), "only the first login finds it");
        assert!(p.t(found + Duration::minutes(4)).is_empty());
        assert_eq!(p.stage, Stage::Egg);
        assert_eq!(p.t(found + Duration::minutes(5)), vec![Happening::Hatched]);
        assert_eq!(p.stage, Stage::Baby);
        assert_eq!(p.hatches_at(), None);
    }

    #[test]
    fn stats_decay_while_awake_and_never_go_negative() {
        let mut p = hatched(noon());
        p.t(noon() + Duration::hours(4));
        assert!((p.fullness - (70.0 - 24.0)).abs() < 0.5, "fullness {}", p.fullness);
        assert!((p.fun - (70.0 - 32.0)).abs() < 0.5, "fun {}", p.fun);

        let mut p = hatched(noon());
        p.t(noon() + Duration::days(5));
        assert!(p.fullness >= 0.0 && p.fun >= 0.0 && p.energy >= 0.0);
        assert_eq!(p.mood(), Mood::Sad);
    }

    #[test]
    fn sleeps_at_night_and_wakes_in_the_morning() {
        let mut p = hatched(noon());
        p.t(noon() + Duration::hours(10)); // 22:00
        assert!(p.asleep && !p.napping);
        p.lights_off = true;
        p.t(noon() + Duration::hours(20)); // 08:00
        assert!(!p.asleep);
        assert!(!p.lights_off, "lights come back on at wake-up");
    }

    #[test]
    fn a_tap_wakes_hammi_at_night_until_it_dozes_off_again() {
        let night = noon() + Duration::hours(11); // 23:00
        let mut p = hatched(noon());
        p.t(night);
        assert!(p.asleep);

        let o = p.a(ActionKind::Pet, 0, 0, night);
        assert_eq!((o.reaction, o.log.as_deref()), ("yawn", Some("woke Hammi up")));
        assert!(!p.asleep && p.groggy_since.is_some());
        p.fullness = 50.0;
        assert_eq!(p.a(ActionKind::Meal, 0, 90, night + Duration::minutes(8)).reaction, "yum");

        // Lights on: ten quiet minutes since the meal.
        p.t(night + Duration::minutes(17));
        assert!(!p.asleep, "the meal kept Hammi up");
        assert_eq!(p.t(night + Duration::minutes(18)), vec![Happening::FellAsleep]);
        assert!(p.asleep && p.groggy_since.is_none());

        // Lights off: five quiet minutes.
        let woke = night + Duration::minutes(30);
        p.a(ActionKind::Pet, 0, 0, woke);
        p.a(ActionKind::Lights, 0, 0, woke);
        p.t(woke + Duration::minutes(4));
        assert!(!p.asleep);
        p.t(woke + Duration::minutes(5));
        assert!(p.asleep);
    }

    #[test]
    fn a_woken_hammi_stays_up_once_morning_comes() {
        let mut p = hatched(noon());
        let early = noon() + Duration::hours(19) + Duration::minutes(25); // 07:25
        p.t(early);
        p.a(ActionKind::Pet, 0, 0, early);
        p.t(early + Duration::minutes(30));
        assert!(!p.asleep && p.groggy_since.is_none());
    }

    #[test]
    fn saves_from_before_waking_still_load() {
        let mut p = hatched(noon());
        p.asleep = true;
        let mut json = serde_json::to_value(&p).unwrap();
        json.as_object_mut().unwrap().remove("groggy_since");
        let loaded: Pet = serde_json::from_value(json).unwrap();
        assert!(loaded.asleep && loaded.groggy_since.is_none());
        assert_eq!(loaded.care.meals, p.care.meals);
    }

    #[test]
    fn naps_when_exhausted_and_wakes_rested() {
        let mut p = hatched(noon());
        p.energy = 10.5;
        p.t(noon() + Duration::minutes(10));
        assert!(p.asleep && p.napping);
        p.t(noon() + Duration::hours(7));
        assert!(!p.asleep);
        assert!(p.energy >= 90.0, "woke rested about an hour ago, energy {}", p.energy);
    }

    #[test]
    fn meal_makes_a_poop_later_and_clean_removes_it() {
        let mut p = hatched(noon());
        let o = p.a(ActionKind::Meal, 0, 90, noon());
        assert_eq!(o.reaction, "yum");
        p.t(noon() + Duration::minutes(89));
        assert_eq!(p.poops, 0);
        p.t(noon() + Duration::minutes(91));
        assert_eq!(p.poops, 1);
        assert_eq!(p.a(ActionKind::Clean, 0, 0, noon()).reaction, "clean");
        assert_eq!(p.poops, 0);
        assert_eq!(p.a(ActionKind::Clean, 0, 0, noon()).reaction, "nothing");
    }

    #[test]
    fn refuses_meal_when_full_and_food_while_asleep() {
        let mut p = hatched(noon());
        p.fullness = 96.0;
        assert_eq!(p.a(ActionKind::Meal, 0, 90, noon()).reaction, "full");
        p.asleep = true;
        assert_eq!(p.a(ActionKind::Snack, 0, 0, noon()).reaction, "asleep");
        assert_eq!(p.a(ActionKind::Lights, 0, 0, noon()).reaction, "lights_off");
    }

    #[test]
    fn petting_counts_for_care_once_per_ten_minutes() {
        let mut p = hatched(noon());
        assert!(p.a(ActionKind::Pet, 0, 0, noon()).log.is_some());
        assert!(p.a(ActionKind::Pet, 0, 0, noon() + Duration::minutes(5)).log.is_none());
        assert!(p.a(ActionKind::Pet, 0, 0, noon() + Duration::minutes(10)).log.is_some());
        assert_eq!(p.care.pets, 2);
    }

    #[test]
    fn colours_have_the_chances_they_say() {
        assert_eq!(Fur::CHANCES.iter().map(|(_, chance)| chance).sum::<f64>(), 100.0);
        assert_eq!([0.0, 0.249, 0.255, 0.265, 0.95, 0.97, 0.999].map(Fur::pick), {
            use Fur::*;
            [Some(Honey), Some(Honey), None, Some(Snow), Some(Cookie), Some(Midnight), Some(Midnight)]
        });
        let originals = (0..10_000).filter(|i| Fur::pick((f64::from(*i) + 0.5) / 10_000.0).is_none()).count();
        assert_eq!(originals, 100, "one egg in a hundred");
    }

    #[test]
    fn an_egg_can_hatch_with_the_original_look() {
        let mut p = Pet::new(noon(), 0.255);
        p.find_egg(noon());
        p.t(noon() + HATCH_AFTER);
        assert_eq!((p.stage, p.fur), (Stage::Baby, None));
        assert_eq!(serde_json::to_value(&p).unwrap()["fur"], serde_json::Value::Null, "nothing older servers can't read");
    }

    #[test]
    fn dreamy_takes_early_nights_and_ordinary_care() {
        // Grows up with the lights turned off every night at `bedtime`, an hour in UTC, and `care` of each kind.
        let raise = |bedtime: u32, care: u32| {
            let mut p = hatched(noon());
            p.care.meals = care;
            p.care.pets = care;
            for hour in 1..=97 {
                let now = noon() + Duration::hours(hour);
                p.t(now);
                if now.hour() == bedtime {
                    p.a(ActionKind::Lights, 0, 0, now);
                }
            }
            p.secret_form
        };
        assert_eq!(raise(21, DREAMY_CARE), Some(SecretForm::Dreamy));
        assert_eq!(raise(21, 0), None, "never fed or cuddled");
        assert_eq!(raise(2, DREAMY_CARE), None, "lights off long after midnight");
    }

    #[test]
    fn a_child_from_before_secret_forms_grows_up_as_usual() {
        let mut p = hatched(noon());
        p.care.plays = 20;
        let mut json = serde_json::to_value(&p).unwrap();
        for new in ["secret_form", "fur", "takes_after", "visit"] {
            json.as_object_mut().unwrap().remove(new);
        }
        for new in ["wishes", "cosy_nights", "foods", "games"] {
            json["care"].as_object_mut().unwrap().remove(new);
        }
        let mut p: Pet = serde_json::from_value(json).unwrap();
        p.t(noon() + Duration::hours(97));
        assert_eq!((p.form, p.secret_form, p.fur), (Some(Form::Zoomy), None, None));
        assert_eq!((p.takes_after, p.visit), (None, None));
    }

    /// Tick with someone in the Meadow who comes by at every chance. Returns how many visits began.
    fn visits(p: &mut Pet, now: DateTime<Utc>) -> usize {
        let events = p.tick(now, &mut Ctx { tz: TZ, special_days: &[], meadow: &[7], friends: &[], roll: &mut || 0.0 });
        events.iter().filter(|h| **h == Happening::Visited(7)).count()
    }

    #[test]
    fn visits_never_pile_up_and_the_present_waits() {
        let mut p = hatched(noon());
        assert_eq!(visits(&mut p, noon() + Duration::minutes(5)), 1);
        assert_eq!((p.visitor(p.last_tick), p.present_from(p.last_tick)), (Some(7), None));
        assert_eq!(visits(&mut p, noon() + Duration::hours(3)), 0);
        assert_eq!((p.visitor(p.last_tick), p.present_from(p.last_tick)), (None, Some(7)));
        assert_eq!(visits(&mut p, noon() + Duration::days(60)), 0, "nobody else before the present is opened");
        assert_eq!(p.present_from(p.last_tick), Some(7));

        p.visit.as_mut().unwrap().opened = true;
        assert_eq!(p.present_from(p.last_tick), None);
        assert_eq!(visits(&mut p, noon() + Duration::days(120)), 1, "one present is all that waits after a long time away");

        // A new egg keeps the present for later.
        let mut egg = p.successor("Pip".into(), p.last_tick, 0.0);
        assert_eq!(egg.present_from(egg.last_tick), None);
        egg.t(p.last_tick + Duration::minutes(6));
        assert_eq!(egg.present_from(egg.last_tick), Some(7));
    }

    #[test]
    fn nobody_visits_a_sleeping_hammi_or_stays_when_the_lights_go_out() {
        let mut p = hatched(noon());
        p.a(ActionKind::Lights, 0, 0, noon());
        assert_eq!(visits(&mut p, noon() + Duration::minutes(30)), 0);
        p.a(ActionKind::Lights, 0, 0, p.last_tick);
        assert_eq!(visits(&mut p, noon() + Duration::minutes(40)), 1);
        p.a(ActionKind::Lights, 0, 0, p.last_tick);
        p.a(ActionKind::Lights, 0, 0, p.last_tick);
        assert_eq!((p.visitor(p.last_tick), p.present_from(p.last_tick)), (None, Some(7)), "it went home");

        let mut p = hatched(noon());
        visits(&mut p, noon() + Duration::minutes(5));
        p.energy = 10.0;
        p.t(noon() + Duration::minutes(10));
        assert!(p.asleep && p.visitor(p.last_tick).is_none() && p.present_from(p.last_tick).is_some());

        let mut p = hatched(noon());
        let night = noon() + Duration::hours(11);
        p.t(night);
        p.a(ActionKind::Pet, 0, 0, night);
        assert_eq!(visits(&mut p, night + Duration::hours(4)), 0, "not at night, not even awake");
    }

    #[test]
    fn a_visit_is_a_surprise_of_about_once_a_week() {
        use rand::{rngs::StdRng, RngExt, SeedableRng};
        let twenty: Vec<i64> = (20..40).collect();
        for (meadow, friends) in [(&[7, 8][..], &[][..]), (&[7, 8], &twenty), (&[], &[20]), (&[], &twenty)] {
            let mut rng = StdRng::seed_from_u64(1);
            let (mut p, mut elders, mut friendly) = (hatched(noon()), 0, 0);
            for hour in 1..24 * 7 * 100 {
                let mut ctx = Ctx { tz: TZ, special_days: &[], meadow, friends, roll: &mut || rng.random() };
                let events = p.tick(noon() + Duration::hours(hour), &mut ctx);
                elders += events.iter().filter(|h| matches!(h, Happening::Visited(_))).count();
                friendly += events.iter().filter(|h| matches!(h, Happening::FriendVisited(..))).count();
                assert!(!(p.visitor(p.last_tick).is_some() && p.friend_is_here(p.last_tick)), "one at a time");
                for visit in [&mut p.visit, &mut p.friend_visit].into_iter().flatten().filter(|v| v.until <= p.last_tick) {
                    visit.opened = true;
                }
                p.energy = p.energy.max(50.0);
            }
            let seen = elders + friendly;
            assert!((80..=120).contains(&seen), "{seen} visits in 100 weeks with {} friends", friends.len());
            assert_eq!((elders > 0, friendly > 0), (!meadow.is_empty(), !friends.is_empty()));
        }
    }

    #[test]
    fn a_wish_gets_one_chance_a_minute_however_often_someone_does_something() {
        for every in [2_000, 5_000, 59_990, 60_000, 60_010] {
            let (mut p, mut now, mut rolls) = (hatched(noon()), noon(), 0);
            while now < noon() + Duration::hours(1) {
                now = (now + Duration::milliseconds(every)).min(noon() + Duration::hours(1));
                let roll = &mut || {
                    rolls += 1;
                    1.0
                };
                p.tick(now, &mut Ctx { tz: TZ, special_days: &[], meadow: &[], friends: &[], roll });
            }
            assert_eq!(rolls, 60, "every {every} ms");
        }
    }

    #[test]
    fn looking_often_changes_nothing_about_visits() {
        use rand::{rngs::StdRng, RngExt, SeedableRng};
        let visits = |every: i64| {
            let mut rng = StdRng::seed_from_u64(1);
            let (mut p, mut seen) = (hatched(noon()), vec![]);
            let (mut now, end) = (noon() + Duration::seconds(17), noon() + Duration::weeks(8));
            while now < end {
                // With a wish already there, only visits roll.
                (p.wish, p.energy) = (Some(Wish { kind: ActionKind::Pet, until: end }), 90.0);
                let mut ctx = Ctx { tz: TZ, special_days: &[], meadow: &[7], friends: &[20, 21], roll: &mut || rng.random() };
                let events = p.tick(now, &mut ctx);
                if events.iter().any(|h| matches!(h, Happening::Visited(_) | Happening::FriendVisited(..))) {
                    let visit = [&p.visit, &p.friend_visit].into_iter().flatten().max_by_key(|v| v.until).unwrap();
                    seen.push((visit.visitor, visit.until));
                }
                for visit in [&mut p.visit, &mut p.friend_visit].into_iter().flatten().filter(|v| v.until <= now) {
                    visit.opened = true;
                }
                now += Duration::seconds(every);
            }
            seen
        };
        let ticker = visits(60);
        assert!(ticker.len() >= 5 && ticker.iter().any(|(id, _)| *id >= 20), "{ticker:?}");
        assert!(ticker.iter().all(|(_, until)| until.timestamp_subsec_nanos() == 0 && until.timestamp() % 60 == 0), "{ticker:?}");
        for every in [2, 5] {
            assert_eq!(visits(every), ticker, "looking every {every} seconds");
        }
    }

    #[test]
    fn a_hug_is_fun_once_a_visit_and_nothing_else() {
        let mut p = hatched(noon());
        assert_eq!(p.hug(noon()), None, "nobody is here");
        visits(&mut p, noon() + Duration::minutes(5));
        p.wish = Some(Wish { kind: ActionKind::Pet, until: noon() + Duration::hours(3) });
        p.fun = 50.0;
        let before = serde_json::to_value(&p).unwrap();
        assert_eq!((p.hug(p.last_tick), p.hug(p.last_tick), p.fun), (Some(true), Some(false), 60.0));
        let mut after = serde_json::to_value(&p).unwrap();
        (after["fun"], after["visit"]["hugged"]) = (before["fun"].clone(), false.into());
        assert_eq!(after, before);

        (p.fun, p.visit.as_mut().unwrap().hugged) = (97.0, false);
        p.hug(p.last_tick);
        assert_eq!(p.fun, 100.0);
        assert_eq!(p.hug(noon() + Duration::hours(4)), None, "it has gone home");
    }

    #[test]
    fn an_egg_takes_after_someone_in_one_small_way_at_most() {
        let mut elder = hatched(noon());
        (elder.name, elder.form, elder.fur) = ("Stella".into(), Some(Form::Fluffy), Some(Fur::Midnight));
        (elder.favourite_food, elder.favourite_known) = (Some(Food::Corn), true);
        let raise = |elder: &Pet, which: f64| {
            let mut p = Pet::new(noon(), 0.3);
            let mut rolls = [0.0, which].into_iter();
            p.take_after(elder, &mut || rolls.next().unwrap());
            p.find_egg(noon());
            assert_eq!((p.patch(), p.habit(), p.fur), (None, None, Some(Fur::Snow)), "a surprise, and its own colour");
            let events = p.t(noon() + Duration::hours(100));
            let told: Vec<String> =
                events.into_iter().filter_map(|h| if let Happening::TookAfter(line) = h { Some(line) } else { None }).collect();
            (p, told)
        };

        let (mut p, told) = raise(&elder, 0.0);
        assert!(told.is_empty());
        p.ensure_favourite(0.0);
        (p.asleep, p.fullness) = (false, 50.0);
        let corn = Action { kind: ActionKind::Meal, won: 0, game: Game::Leftright, food: Some(Food::Corn) };
        let line = p.act(corn, 90, p.last_tick).discovery.unwrap();
        assert_eq!(line, "found out Hammi's favourite food is corn, just like Stella's!");

        let (p, told) = raise(&elder, 0.5);
        assert_eq!((p.patch(), p.habit(), p.fur), (Some(Fur::Midnight), None, Some(Fur::Snow)));
        assert_eq!(told, ["Hammi has a midnight blue patch over one ear, the colour of Stella 💛"]);

        let (p, told) = raise(&elder, 0.99);
        assert_eq!((p.patch(), p.habit()), (None, Some(Form::Fluffy)));
        assert_eq!(told, ["Hammi likes to wash its face, just like Stella 💛"]);

        // An elder without a colour gives its grey, stored as honey for older versions of the server.
        elder.fur = None;
        let (p, told) = raise(&elder, 0.5);
        assert_eq!((p.patch(), p.grey_patch()), (Some(Fur::Honey), true));
        assert_eq!(told, ["Hammi has a soft grey patch over one ear, the colour of Stella 💛"]);

        // Nothing to see in a patch of its own colour, and nobody tells what the elder's favourite would have been.
        (elder.fur, elder.favourite_known) = (Some(Fur::Snow), false);
        assert_eq!(raise(&elder, 0.0).0.habit(), Some(Form::Fluffy));

        let mut p = Pet::new(noon(), 0.3);
        p.take_after(&elder, &mut || TRAIT_CHANCE);
        assert_eq!(p.takes_after, None);
    }

    /// How one made-up household looks after its first egg.
    struct Habits {
        visits: usize,
        /// Chances per visit.
        play: f64,
        cuddle: f64,
        snack: f64,
        clean: f64,
        /// Chance of seeing and granting a wish, of trying something else than the usual food or game, and of
        /// turning the lights off at night.
        wish: f64,
        variety: f64,
        lights: f64,
    }

    impl Habits {
        fn raise(&self, roll: &mut dyn FnMut() -> f64) -> Pet {
            let mut p = hatched(noon());
            let mut now = noon();
            while p.stage != Stage::Adult {
                now += Duration::minutes(10);
                p.tick(now, &mut Ctx { tz: TZ, special_days: &[], meadow: &[], friends: &[], roll });
                let hour = now.with_timezone(&TZ).hour();
                if p.asleep && hour == 21 && now.minute() == 50 && roll() < self.lights {
                    p.a(ActionKind::Lights, 0, 0, now);
                }
                // The wish push brings some people back; anyone else sees it when they drop by.
                let visit = !p.asleep && roll() < self.visits as f64 / 84.0;
                if let Some(wish) = p.wish
                    && (visit || roll() < 0.05)
                    && roll() < self.wish
                {
                    self.act(&mut p, wish.kind, now, roll);
                }
                if !visit {
                    continue;
                }
                if p.fullness < 60.0 {
                    self.act(&mut p, ActionKind::Meal, now, roll);
                }
                for (kind, chance) in [
                    (ActionKind::Clean, self.clean),
                    (ActionKind::Play, self.play),
                    (ActionKind::Pet, self.cuddle),
                    (ActionKind::Snack, self.snack),
                ] {
                    if roll() < chance {
                        self.act(&mut p, kind, now, roll);
                    }
                }
            }
            p
        }

        fn act(&self, p: &mut Pet, kind: ActionKind, now: DateTime<Utc>, roll: &mut dyn FnMut() -> f64) {
            let other = if roll() < self.variety { 1 + (roll() * 2.0) as usize } else { 0 };
            let food = match kind {
                ActionKind::Meal => Some(Food::ALL[other]),
                ActionKind::Snack => Some(Food::ALL[3 + other]),
                _ => None,
            };
            let game = [Game::Leftright, Game::Catch, Game::Jump][other];
            p.act(Action { kind, won: 3, game, food }, 90, now);
        }
    }

    /// Run with `--nocapture` to see how often each form comes up.
    #[test]
    fn every_form_comes_up_in_ordinary_households() {
        use rand::{rngs::StdRng, RngExt, SeedableRng};
        const EACH: usize = 100;
        let usual = Habits { visits: 5, play: 0.4, cuddle: 0.5, snack: 0.3, clean: 0.6, wish: 0.4, variety: 0.15, lights: 0.2 };
        let households = [
            ("busy, two visits a day", Habits { visits: 2, ..usual }),
            ("feeds and treats", Habits { snack: 0.9, play: 0.2, cuddle: 0.3, ..usual }),
            ("plays a lot", Habits { play: 1.0, cuddle: 0.3, ..usual }),
            ("keeps it tidy", Habits { visits: 9, clean: 1.0, play: 0.1, cuddle: 0.1, snack: 0.0, ..usual }),
            ("cuddles a lot", Habits { visits: 8, cuddle: 1.0, ..usual }),
            ("a bit of everything", Habits { visits: 6, play: 0.5, cuddle: 0.5, snack: 0.1, clean: 1.0, ..usual }),
            ("tries new things", Habits { variety: 0.7, snack: 0.6, play: 0.6, ..usual }),
            ("grants wishes", Habits { visits: 7, wish: 1.0, ..usual }),
            ("tucks it in at night", Habits { lights: 0.9, ..usual }),
            ("only does the lights", Habits { visits: 0, wish: 0.0, lights: 1.0, ..usual }),
        ];
        let forms = ["chonky", "zoomy", "fluffy", "snuggly", "starry", "curious", "blossom", "dreamy"];
        let mut rng = StdRng::seed_from_u64(1);
        let mut total = [0; 8];
        println!("{:24}{}", "", forms.map(|f| format!("{f:>9}")).concat());
        for (label, habits) in households {
            let mut row = [0; 8];
            for _ in 0..EACH {
                let p = habits.raise(&mut || rng.random());
                let form = serde_json::to_value(p.secret_form).unwrap();
                let form = if form.is_null() { serde_json::to_value(p.form).unwrap() } else { form };
                row[forms.iter().position(|f| form == *f).unwrap()] += 1;
            }
            println!("{label:24}{}", row.map(|n| format!("{n:>9}")).concat());
            for (sum, n) in total.iter_mut().zip(row) {
                *sum += n;
            }
        }
        println!("{:24}{}", "all", total.map(|n| format!("{n:>9}")).concat());
        assert!(total.iter().all(|n| *n >= 20), "{total:?}");
    }

    /// Lives with no wishes, special days or visits.
    fn live(p: &mut Pet, now: DateTime<Utc>) -> Vec<Happening> {
        p.live(now, &mut Ctx { tz: TZ, special_days: &[], meadow: &[], friends: &[], roll: &mut || 1.0 })
    }

    #[test]
    fn a_sitter_comes_after_a_day_and_a_bit_and_time_stands_still() {
        let mut p = hatched(noon());
        p.tended(noon(), TZ);
        assert!(!live(&mut p, noon() + Duration::minutes(29 * 60 + 59)).contains(&Happening::SitterCame));
        assert!(p.fullness < 10.0 && p.sitter_since.is_none());

        assert_eq!(live(&mut p, noon() + Duration::hours(30)), [Happening::SitterCame]);
        assert_eq!((p.fullness, p.fun, p.energy, p.poops, p.mood()), (90.0, 90.0, 90.0, 0, Mood::Happy));
        let before = p.clone();

        let back = noon() + Duration::days(60);
        assert_eq!(live(&mut p, back), []);
        assert_eq!(p.last_tick, back);
        assert_eq!((p.stage, p.fullness, p.age(back)), (Stage::Kid, 90.0, before.age(before.last_tick)));
        assert_eq!(p.celebration(back, TZ, &[]), None);

        assert!(p.tended(back, TZ));
        assert!(!p.tended(back, TZ), "she only leaves once");
        live(&mut p, back + Duration::hours(1));
        assert!((p.fullness - 84.0).abs() < 0.1 && p.stage == Stage::Kid, "it goes on from there");
        assert_eq!(p.age(back + Duration::hours(1)), before.age(before.last_tick).map(|age| age + Duration::hours(1)));
    }

    #[test]
    fn a_sitter_waits_until_morning_and_comes_at_the_same_time_after_a_long_downtime() {
        let evening = noon() + Duration::hours(8);
        let morning = noon() + Duration::minutes(43 * 60 + 30);
        let mut p = hatched(noon());
        live(&mut p, evening);
        p.tended(evening, TZ);
        let mut at_once = p.clone();
        let mut now = evening;
        while now < evening + Duration::days(4) {
            now += Duration::minutes(1);
            live(&mut p, now);
            assert_eq!(p.sitter_since.is_some(), now >= morning, "at {now}");
        }
        live(&mut at_once, now);
        assert_eq!(serde_json::to_value(&p).unwrap(), serde_json::to_value(&at_once).unwrap());

        // Back at night, it stays up for a moment.
        let night = noon() + Duration::days(6) + Duration::hours(11);
        live(&mut p, night);
        p.tended(night, TZ);
        live(&mut p, night + Duration::minutes(5));
        assert!(!p.asleep);
        live(&mut p, night + Duration::minutes(11));
        assert!(p.asleep);
    }

    #[test]
    fn coming_back_after_midnight_is_no_cosy_night_and_marks_no_day_late() {
        let mut p = hatched(noon());
        p.tended(noon(), TZ);
        live(&mut p, noon() + Duration::hours(30));
        let night = noon() + Duration::days(5) + Duration::hours(14);
        live(&mut p, night);
        p.tended(night, TZ);
        p.a(ActionKind::Lights, 0, 0, night);
        let days = SpecialDay::parse_list("06-07|hooray");
        let ctx = &mut Ctx { tz: TZ, special_days: &days, meadow: &[], friends: &[], roll: &mut || 1.0 };
        assert_eq!(p.live(night + Duration::hours(7), ctx), [Happening::FellAsleep, Happening::WokeUp]);
        assert_eq!(p.care.cosy_nights, 0);
    }

    #[test]
    fn a_sitter_leaves_eggs_alone_and_does_not_come_at_once_to_an_older_pet() {
        let mut egg = Pet::new(noon(), 0.0);
        live(&mut egg, noon() + Duration::days(9));
        assert_eq!((egg.stage, egg.sitter_since), (Stage::Egg, None));

        let mut p = hatched(noon());
        p.tended_at = None;
        live(&mut p, noon() + Duration::days(9));
        assert_eq!(p.sitter_since, None, "nobody knows when it was last looked after, so it counts from now");
    }

    #[test]
    fn a_sitter_comes_at_once_when_asked_also_at_night() {
        let mut p = hatched(noon());
        p.tended(noon(), TZ);
        let night = noon() + Duration::hours(11);
        live(&mut p, night);
        assert!(p.asleep);
        assert!(p.call_sitter());
        assert!(!p.call_sitter(), "she is here already");
        assert_eq!((p.sitter_since, p.asleep, p.fullness, p.mood()), (Some(night), false, 90.0, Mood::Happy));
        assert_eq!(live(&mut p, night + Duration::days(9)), []);
        assert_eq!((p.asleep, p.fullness), (false, 90.0));

        assert!(!Pet::new(noon(), 0.0).call_sitter());
    }

    #[test]
    fn grows_up_into_a_form_matching_its_care() {
        let mut p = hatched(noon());
        p.care.plays = 20;
        p.care.meals = 5;
        let events = p.t(noon() + Duration::hours(97));
        assert!(events.contains(&Happening::Grew(Stage::Kid)));
        assert!(events.contains(&Happening::Grew(Stage::Adult)));
        assert_eq!(p.form, Some(Form::Zoomy));

        let mut p = hatched(noon());
        p.t(noon() + Duration::hours(97));
        assert_eq!(p.form, Some(Form::Snuggly), "no care at all still gives a cute form");
    }
}
