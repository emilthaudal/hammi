//! Everything stored in Postgres. A pet is only ever changed through `World`, which then holds a lock on its row.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration as StdDuration;

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor, PgPool, Postgres, Row, Transaction};
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::time::timeout;

use crate::game::{self, Ctx, Form, Fur, Happening, Pet, SecretForm, SpecialDay, Stage, Visit, SITTER};
use crate::notify::NotifyState;
use crate::friends::shown;
use crate::{codes, setup, Clock};

#[derive(Serialize, FromRow)]
pub struct Event {
    pub at: DateTime<Utc>,
    pub who: String,
    pub text: String,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Treasure {
    pub item: String,
    pub count: i32,
    pub first_found_by: String,
    pub first_found_at: DateTime<Utc>,
}

/// A treasure in the Meadow. `x` and `y` are thousandths of the way from left to right and from the horizon to the front.
#[derive(Serialize, FromRow)]
pub struct Decoration {
    pub item: String,
    pub x: i16,
    pub y: i16,
}

#[derive(FromRow)]
pub struct PushSub {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Household {
    #[serde(skip)]
    pub id: i64,
    pub name: String,
    pub code: String,
    /// For the link that lets someone start a household of their own. Only for the household's members.
    pub start_key: String,
}

/// The logged-in player.
#[derive(FromRow)]
pub struct Member {
    pub id: i64,
    pub household_id: i64,
    pub name: String,
    /// Whether the household was started with a link, so by anyone at all.
    pub started: bool,
}

/// Limits on what one household can store, far above what a family needs.
pub const MEMBERS: usize = 20;
const PUSH_SUBS: i64 = 20;
const SESSIONS_PER_MEMBER: i64 = 50;
/// More than the 200 lines a pet can bring from home, so a cuddle on its first day there is always written down.
const MEADOW_LINES_PER_DAY: i64 = 300;

pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

/// How many times `existing` already repeats `text`: 1 for an exact match, N for "<text> (×N)".
fn repeat_count(existing: &str, text: &str) -> Option<u32> {
    if existing == text {
        return Some(1);
    }
    existing.strip_prefix(text)?.strip_prefix(" (×")?.strip_suffix(')')?.parse().ok()
}

/// How long after the fact a friend hears of a visit or a hug. The ticker comes by every minute, so by then it is written
/// down, whoever was looking in between. Any sooner, and the moment the news arrives tells when someone here had the app open.
const NEWS_TRAVELS: Duration = Duration::minutes(2);

/// A friend's pet on a visit, as it was when it came. This is all that its host may know about it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Guest {
    pub name: String,
    /// What its household is called.
    pub from: String,
    pub stage: Stage,
    pub form: Option<Form>,
    pub secret_form: Option<SecretForm>,
    pub fur: Option<Fur>,
    pub patch: Option<Fur>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grey_patch: bool,
}

/// Requests of one household that may be under way at once, and how long one may wait for the others: as long as Postgres
/// lets it wait for the pet's lock, see `lock_timeout`. Each takes a few milliseconds, so a family never notices.
const LINE: usize = 32;
const TURN_PATIENCE: StdDuration = StdDuration::from_secs(10);

/// One request at a time for each household. They would wait for each other in the database anyway, but there each of them
/// holds on to a connection, and with a few connections taken nobody else gets one.
#[derive(Default)]
pub struct Turns(StdMutex<HashMap<i64, Arc<Mutex<()>>>>);

pub type Turn = OwnedMutexGuard<()>;

impl Turns {
    /// Wait for the household's turn, before taking a connection. None when too many are waiting, or it takes too long.
    pub async fn take(&self, household_id: i64) -> Option<Turn> {
        let line = {
            let mut lines = self.0.lock().unwrap();
            // One reference is the map's own, and everyone in line has another.
            lines.retain(|_, line| Arc::strong_count(line) > 1);
            let line = lines.entry(household_id).or_default();
            if Arc::strong_count(line) > LINE {
                return None;
            }
            line.clone()
        };
        timeout(TURN_PATIENCE, line.lock_owned()).await.ok()
    }
}

/// A household's pet, brought up to `now`, and locked unless it is only for a `look`. Nothing is saved until `commit`.
pub struct World {
    pub tx: Transaction<'static, Postgres>,
    household_id: i64,
    pub pet_id: i64,
    pub now: DateTime<Utc>,
    pub tz: Tz,
    pub special_days: Vec<SpecialDay>,
    /// The ids of the household's former pets: everyone in the Meadow, and the housemate.
    meadow: Vec<i64>,
    /// The one of them that lives at home.
    pub housemate: Option<i64>,
    /// The ids of its friends' pets.
    friends: Vec<i64>,
    /// Who the pet's `friend_visit` was, and that visit as it is stored.
    pub guest: Option<Guest>,
    stored_visit: Option<Visit>,
    /// What the household is called.
    home: String,
    pub pet: Pet,
    pub notify: NotifyState,
    /// Whether anything but time has passed since the pet was saved: something happened, or it brought something home.
    pub news: bool,
    /// Kept until the transaction above is over. The ticker and a household that is being started have none.
    pub turn: Option<Turn>,
}

impl World {
    /// Lock the household's pet, bring it up to the present and log what happened meanwhile.
    pub async fn open(pool: &PgPool, clock: &Clock, household_id: i64) -> Result<Self> {
        Self::open_in(pool.begin().await?, clock, household_id).await
    }

    /// Like `open`, in a transaction that has already begun.
    pub async fn open_in(mut tx: Transaction<'static, Postgres>, clock: &Clock, household_id: i64) -> Result<Self> {
        // When the pet moves to the Meadow while we wait for its lock, a second try finds the new egg.
        for _ in 0..2 {
            let sql = "SELECT 1 FROM pets WHERE household_id = $1 AND moved_to_meadow_at IS NULL FOR UPDATE";
            if sqlx::query(sql).bind(household_id).execute(&mut *tx).await.context("locking the pet")?.rows_affected() > 0 {
                break;
            }
        }
        let mut world = Self::load(tx, clock, household_id).await?;
        let back = world.news;
        world.advance().await?;
        if back {
            world.come_home().await?;
        }
        Ok(world)
    }

    /// The pet as it is now, only to show it: without a lock, and nothing is saved. None when there is something to save first,
    /// which takes `open`, so that what is shown is always what is stored.
    pub async fn look(pool: &PgPool, clock: &Clock, household_id: i64) -> Result<Option<Self>> {
        // Everything shown comes from the same moment, and Postgres refuses to write.
        let tx = pool.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
        let mut world = Self::load(tx, clock, household_id).await?;
        // Looking decides nothing that is up to chance.
        world.tick(&mut || 1.0);
        Ok((!world.news).then_some(world))
    }

    /// The pet as it was saved. To change it, the transaction must already have its lock: only a query after that is sure to see
    /// what the one who had it before did.
    async fn load(mut tx: Transaction<'static, Postgres>, clock: &Clock, household_id: i64) -> Result<Self> {
        let sql = "SELECT p.id, p.pet, p.notify, h.name, h.tz, h.special_days,
                       ARRAY(SELECT id FROM pets WHERE household_id = h.id AND moved_to_meadow_at IS NOT NULL ORDER BY id) AS meadow,
                       (SELECT id FROM pets WHERE household_id = h.id AND housemate_since IS NOT NULL) AS housemate,
                       ARRAY(SELECT o.id FROM friendships f JOIN pets o ON o.household_id = f.low + f.high - h.id
                             WHERE (f.low = h.id OR f.high = h.id) AND f.waiting_for IS NULL
                                 AND o.moved_to_meadow_at IS NULL AND o.pet->>'stage' <> 'egg' ORDER BY o.id) AS friends,
                       (SELECT min(at) FROM outings WHERE household_id = h.id) AS back_at,
                       v.guest, v.pet_id AS visitor, v.until, v.opened, v.hugged
                   FROM pets p JOIN households h ON h.id = p.household_id LEFT JOIN friend_visits v ON v.household_id = h.id
                   WHERE p.household_id = $1 AND p.moved_to_meadow_at IS NULL";
        let row = sqlx::query(sql).bind(household_id).fetch_optional(&mut *tx).await.context("loading the pet")?;
        let row = row.context("the household has no pet")?;
        // Read the clock only now that we have the lock, so time never runs backwards between lock holders.
        let now = clock.now();
        let Json(mut pet): Json<Pet> = row.try_get("pet")?;
        let guest: Option<Json<Guest>> = row.try_get("guest")?;
        if guest.is_some() {
            pet.friend_visit = Some(Visit {
                visitor: row.try_get("visitor")?,
                until: row.try_get("until")?,
                opened: row.try_get("opened")?,
                hugged: row.try_get("hugged")?,
            });
        }
        let Json(notify) = row.try_get("notify")?;
        let Json(special_days) = row.try_get("special_days")?;
        let tz: String = row.try_get("tz")?;
        let back_at: Option<DateTime<Utc>> = row.try_get("back_at")?;
        let mut world = World {
            tx,
            household_id,
            pet_id: row.try_get("id")?,
            now,
            tz: tz.parse().map_err(|e| anyhow::anyhow!("household time zone: {e}"))?,
            special_days,
            meadow: row.try_get("meadow")?,
            housemate: row.try_get("housemate")?,
            friends: row.try_get("friends")?,
            guest: guest.map(|Json(g)| g),
            stored_visit: pet.friend_visit.clone(),
            home: row.try_get("name")?,
            pet,
            notify,
            news: back_at.is_some_and(|at| at <= now),
            turn: None,
        };
        world.welcome_housemate();
        Ok(world)
    }

    /// Whoever lives at home isn't on a visit, also when it was before it came home, or when an older server sent it.
    fn welcome_housemate(&mut self) {
        if self.housemate.is_some() && self.pet.visitor(self.now) == self.housemate {
            self.pet.end_visit(self.now);
            self.news = true;
        }
    }

    /// Bring the pet up to `now`, in memory only.
    fn tick(&mut self, roll: &mut dyn FnMut() -> f64) -> Vec<Happening> {
        let in_meadow: Vec<i64> = self.meadow.iter().copied().filter(|id| Some(*id) != self.housemate).collect();
        let mut ctx = Ctx { tz: self.tz, special_days: &self.special_days, meadow: &in_meadow, friends: &self.friends, roll };
        let happenings = self.pet.live(self.now, &mut ctx);
        self.news |= !happenings.is_empty();
        happenings
    }

    async fn advance(&mut self) -> Result<()> {
        let happenings = self.tick(&mut || rand::random::<f64>());
        let name = self.pet.name.clone();
        for h in &happenings {
            let text = match h {
                Happening::Hatched => format!("{name} hatched!"),
                Happening::Grew(game::Stage::Adult) => {
                    let form = match self.pet.secret_form {
                        Some(form) => serde_json::to_value(form)?,
                        None => serde_json::to_value(self.pet.form)?,
                    };
                    format!("{name} grew up into a {} hamster!", form.as_str().unwrap_or(""))
                }
                Happening::Grew(_) => format!("{name} grew up a little!"),
                Happening::FellAsleep => format!("{name} fell asleep"),
                Happening::WokeUp => format!("{name} woke up"),
                Happening::Birthday(weeks) => game::birthday_text(&name, *weeks),
                Happening::SpecialDay(text) => text.clone(),
                Happening::NewEgg => format!("A new egg turned up beside {name} 🥚"),
                Happening::TookAfter(line) => line.clone(),
                Happening::Visited(id) => format!("{} came by from the Meadow to see {name} 🌼", self.elder(*id).await?.name),
                Happening::FriendVisited(id, minute) => match self.welcome(*id, *minute).await? {
                    Some(line) => line,
                    None => continue,
                },
                Happening::SitterCame => format!("{SITTER} came to look after {name} 🧺"),
                Happening::Pooped | Happening::Wished(_) => continue,
            };
            self.add_event(self.pet.last_tick, &name, &text).await?;
        }
        self.notify.record(&self.pet, &happenings);
        Ok(())
    }

    /// Take a picture of the friend's pet that is coming by, and let its home know. Returns the line for our diary, or None
    /// when it can't come after all. Only reads the other pet: waiting for its lock while holding ours could go wrong.
    async fn welcome(&mut self, id: i64, minute: DateTime<Utc>) -> Result<Option<String>> {
        let sql = "SELECT p.pet, h.name FROM friendships f
                   JOIN pets p ON p.household_id = f.low + f.high - $1 JOIN households h ON h.id = p.household_id
                   WHERE (f.low = $1 OR f.high = $1) AND f.waiting_for IS NULL AND p.id = $2 AND p.moved_to_meadow_at IS NULL";
        let found: Option<(serde_json::Value, String)> =
            sqlx::query_as(sql).bind(self.household_id).bind(id).fetch_optional(&mut *self.tx).await?;
        // Whatever is wrong with someone else's pet doesn't stop ours.
        let friend = found.and_then(|(pet, from)| Some((serde_json::from_value::<Pet>(pet).ok()?, from)));
        let Some((friend, from)) = friend.filter(|(p, _)| p.stage != Stage::Egg) else {
            self.pet.friend_visit = None;
            return Ok(None);
        };
        let guest = Guest {
            name: shown(&friend.name),
            from: shown(&from),
            stage: friend.stage,
            form: friend.form,
            secret_form: friend.secret_form,
            fur: friend.fur,
            patch: friend.patch(),
            grey_patch: friend.grey_patch(),
        };
        let line = format!("{} went to see {} at {} 🌼", guest.name, shown(&self.pet.name), shown(&self.home));
        self.send_home(id, minute, &line, false).await?;
        let line = format!("{} came by from {} to see {} 🌼", guest.name, guest.from, self.pet.name);
        self.guest = Some(guest);
        Ok(Some(line))
    }

    /// Leave a line, and perhaps the fun of a hug, for a friend's pet. Its own household picks it up a little after `at`, which must
    /// not depend on when someone here did something.
    async fn send_home(&mut self, pet_id: i64, at: DateTime<Utc>, text: &str, hugged: bool) -> Result<()> {
        sqlx::query(
            "INSERT INTO outings (household_id, pet_id, friend_id, at, text, hugged)
             SELECT household_id, id, $2, $3, $4, $5 FROM pets WHERE id = $1",
        )
        .bind(pet_id)
        .bind(self.household_id)
        .bind(at + NEWS_TRAVELS)
        .bind(text)
        .bind(hugged)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Pick up what our pet brought home from its visits. Nothing comes of it if it has moved to the Meadow since, or if the
    /// households are no longer friends.
    async fn come_home(&mut self) -> Result<()> {
        let sql = "WITH back AS (DELETE FROM outings WHERE household_id = $1 AND at <= $2 RETURNING *)
                   SELECT at, text, hugged FROM back WHERE pet_id = $3 AND EXISTS (SELECT 1 FROM friendships
                       WHERE low = least($1, friend_id) AND high = greatest($1, friend_id) AND waiting_for IS NULL)
                   ORDER BY at, text";
        let back: Vec<(DateTime<Utc>, String, bool)> =
            sqlx::query_as(sql).bind(self.household_id).bind(self.now).bind(self.pet_id).fetch_all(&mut *self.tx).await?;
        let name = self.pet.name.clone();
        for (at, text, hugged) in back {
            if hugged {
                self.pet.enjoy_hug();
            }
            self.add_event(at, &name, &text).await?;
        }
        Ok(())
    }

    /// Someone is here and does something, so the sitter can go home.
    pub async fn tended(&mut self, who: &str) -> Result<()> {
        if self.pet.tended(self.now, self.tz) {
            self.add_event(self.now, who, &format!("{who} is back, and {SITTER} went home 🧺")).await?;
        }
        Ok(())
    }

    /// Someone would like a break, so the sitter comes now.
    pub async fn call_sitter(&mut self, who: &str) -> Result<()> {
        if self.pet.call_sitter() {
            self.notify.record(&self.pet, &[Happening::SitterCame]);
            self.add_event(self.now, who, &format!("{who} asked {SITTER} to look after {} 🧺", self.pet.name)).await?;
        }
        Ok(())
    }

    /// Hug whoever is visiting. Only the first hug of a visit is written down and makes both happier. False if nobody is here.
    pub async fn hug(&mut self, who: &str) -> Result<bool> {
        let elder = self.pet.visitor(self.now);
        let Some(first) = self.pet.hug(self.now) else { return Ok(false) };
        if first {
            let visitor = match (elder, &self.guest, &self.pet.friend_visit) {
                (Some(id), ..) => self.elder(id).await?.name,
                (None, Some(guest), Some(visit)) => {
                    let (name, pet_id, until) = (guest.name.clone(), visit.visitor, visit.until);
                    // It hears of it once the visit was due to end, so nobody there can tell when someone here was playing.
                    let line = format!("{name} and {} had a big hug 💛", shown(&self.pet.name));
                    self.send_home(pet_id, until, &line, true).await?;
                    name
                }
                _ => unreachable!("a visitor is one or the other"),
            };
            self.add_event(self.now, who, &format!("{} and {visitor} had a big hug 💛", self.pet.name)).await?;
        }
        Ok(true)
    }

    /// Hug the housemate. Only the first hug of the day is written down and makes the pet happier.
    pub async fn hug_housemate(&mut self, who: &str, housemate: i64) -> Result<()> {
        let sql = "UPDATE pets SET hugged_on = $1 WHERE id = $2 AND hugged_on IS DISTINCT FROM $1";
        let today = self.now.with_timezone(&self.tz).date_naive();
        if sqlx::query(sql).bind(today).bind(self.pet_id).execute(&mut *self.tx).await?.rows_affected() == 1 {
            self.pet.enjoy_hug();
            let name = self.elder(housemate).await?.name;
            self.add_event(self.now, who, &format!("{} and {name} had a big hug 💛", self.pet.name)).await?;
        }
        Ok(())
    }

    /// The name of the visitor whose present is waiting.
    pub async fn present_from(&mut self) -> Result<Option<String>> {
        if let Some(id) = self.pet.present_from(self.now) {
            return Ok(Some(self.elder(id).await?.name));
        }
        Ok(self.guest.as_ref().filter(|_| self.pet.has_friends_present(self.now)).map(|g| g.name.clone()))
    }

    /// Save the pet and everything else done in this transaction, and let go of the lock.
    pub async fn commit(mut self) -> Result<()> {
        self.save().await?;
        Ok(self.tx.commit().await?)
    }

    async fn save(&mut self) -> Result<()> {
        sqlx::query("UPDATE pets SET pet = $1, notify = $2 WHERE id = $3")
            .bind(Json(&self.pet))
            .bind(Json(&self.notify))
            .bind(self.pet_id)
            .execute(&mut *self.tx)
            .await?;
        if let (Some(visit), Some(guest)) = (&self.pet.friend_visit, &self.guest)
            && self.pet.friend_visit != self.stored_visit
        {
            sqlx::query(
                "INSERT INTO friend_visits (household_id, pet_id, guest, until, opened, hugged) VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (household_id) DO UPDATE SET pet_id = excluded.pet_id, guest = excluded.guest, until = excluded.until,
                     opened = excluded.opened, hugged = excluded.hugged",
            )
            .bind(self.household_id)
            .bind(visit.visitor)
            .bind(Json(guest))
            .bind(visit.until)
            .bind(visit.opened)
            .bind(visit.hugged)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// Whether this is not the household's first pet.
    pub fn has_meadow(&self) -> bool {
        !self.meadow.is_empty()
    }

    /// One of the household's former pets.
    pub async fn elder(&mut self, id: i64) -> Result<Pet> {
        let Json(pet) =
            sqlx::query_scalar("SELECT pet FROM pets WHERE household_id = $1 AND id = $2 AND moved_to_meadow_at IS NOT NULL")
                .bind(self.household_id)
                .bind(id)
                .fetch_one(&mut *self.tx)
                .await
                .context("loading a pet from the Meadow")?;
        Ok(pet)
    }

    /// Carry on with a new egg. The pet stays as its housemate, or moves to the Meadow.
    pub async fn start_egg(&mut self, who: &str, egg_name: String, stays: bool) -> Result<()> {
        let line = if stays {
            format!("{who} found a little egg, and {} is {egg_name}'s big sibling now 💛", self.pet.name)
        } else {
            to_the_meadow(&self.pet.name)
        };
        self.add_event(self.now, who, &line).await?;
        self.save().await?;
        sqlx::query("UPDATE pets SET moved_to_meadow_at = $1 WHERE id = $2")
            .bind(self.now)
            .bind(self.pet_id)
            .execute(&mut *self.tx)
            .await?;
        self.meadow.push(self.pet_id);
        if stays {
            self.set_housemate(who, Some(self.pet_id)).await?;
        }
        let elder = self.elder(self.meadow[rand::random_range(0..self.meadow.len())]).await?;
        self.pet = self.pet.successor(egg_name, self.now, rand::random());
        self.pet.take_after(&elder, &mut || rand::random::<f64>());
        self.notify = NotifyState::default();
        self.pet_id = setup::lay_egg(&mut self.tx, self.household_id, &self.pet).await?;
        self.add_event(self.now, who, &format!("{who} found a little egg and named it {} 🥚", self.pet.name)).await
    }

    /// Let one of the former pets live at home, in place of whoever does now, or nobody.
    pub async fn change_housemate(&mut self, who: &str, new: Option<i64>) -> Result<()> {
        let old = match self.housemate {
            Some(old) => Some(self.elder(old).await?.name),
            None => None,
        };
        let line = match (new, old) {
            (Some(new), old) => {
                let line = format!("{who} asked {} to come home", self.elder(new).await?.name);
                add_meadow_line(&mut self.tx, self.household_id, new, self.now, who, &format!("{line} 💛")).await?;
                old.map_or(format!("{line} 💛"), |old| format!("{line}, and {old} is in the Meadow now 🌼"))
            }
            (None, Some(old)) => to_the_meadow(&old),
            (None, None) => return Ok(()),
        };
        self.add_event(self.now, who, &line).await?;
        self.set_housemate(who, new).await
    }

    async fn set_housemate(&mut self, who: &str, new: Option<i64>) -> Result<()> {
        if let Some(old) = self.housemate {
            let line = to_the_meadow(&self.elder(old).await?.name);
            add_meadow_line(&mut self.tx, self.household_id, old, self.now, who, &line).await?;
            sqlx::query("UPDATE pets SET housemate_since = NULL WHERE id = $1").bind(old).execute(&mut *self.tx).await?;
        }
        let sql = "UPDATE pets SET housemate_since = $1 WHERE id = $2";
        sqlx::query(sql).bind(self.now).bind(new).execute(&mut *self.tx).await?;
        self.housemate = new;
        self.welcome_housemate();
        Ok(())
    }

    /// Whether `id` is one of the household's former pets.
    pub fn knows(&self, id: i64) -> bool {
        self.meadow.contains(&id)
    }

    pub async fn add_event(&mut self, at: DateTime<Utc>, who: &str, text: &str) -> Result<()> {
        insert_event(&mut self.tx, self.household_id, self.pet_id, at, who, text).await?;
        sqlx::query(
            "DELETE FROM events WHERE pet_id = $1
             AND id <= (SELECT id FROM events WHERE pet_id = $1 ORDER BY id DESC OFFSET 200 LIMIT 1)",
        )
        .bind(self.pet_id)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Like `add_event`, but a repeat only counts up the previous line.
    pub async fn add_or_merge_event(&mut self, who: &str, text: &str) -> Result<()> {
        if merge_event(&mut self.tx, self.pet_id, self.now, who, text).await? {
            return Ok(());
        }
        self.add_event(self.now, who, text).await
    }

    pub async fn recent_events(&mut self) -> Result<Vec<Event>> {
        Ok(sqlx::query_as("SELECT at, who, text FROM events WHERE pet_id = $1 ORDER BY id DESC LIMIT 30")
            .bind(self.pet_id)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn gift_claimed(&mut self, member_id: i64) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM gifts WHERE member_id = $1 AND day = $2)")
            .bind(member_id)
            .bind(self.now.with_timezone(&self.tz).date_naive())
            .fetch_one(&mut *self.tx)
            .await?)
    }

    /// Record a claimed gift. Returns None (and changes nothing) if this player already claimed today,
    /// otherwise whether the item is new to the treasure box.
    pub async fn claim_gift(&mut self, member_id: i64, item: &str) -> Result<Option<bool>> {
        let claimed = sqlx::query("INSERT INTO gifts (member_id, day, item) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
            .bind(member_id)
            .bind(self.now.with_timezone(&self.tz).date_naive())
            .bind(item)
            .execute(&mut *self.tx)
            .await?;
        if claimed.rows_affected() == 0 {
            return Ok(None);
        }
        Ok(Some(self.add_treasure(member_id, item).await?))
    }

    /// Put a treasure in the household's box. Returns whether it is the first of its kind.
    pub async fn add_treasure(&mut self, member_id: i64, item: &str) -> Result<bool> {
        let count: i32 = sqlx::query_scalar(
            "INSERT INTO treasures (household_id, item, count, first_found_by, first_found_at) VALUES ($1, $2, 1, $3, $4)
             ON CONFLICT (household_id, item) DO UPDATE SET count = treasures.count + 1
             RETURNING count",
        )
        .bind(self.household_id)
        .bind(item)
        .bind(member_id)
        .bind(self.now)
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(count == 1)
    }

    /// Log `name` in with a new token, creating the member the first time. Returns the member's name, which may have
    /// other capitals than `name`. Older households can have both "Emil" and "emil", so the exact name goes first.
    /// None if someone new finds the household full.
    pub async fn create_session(&mut self, token: &str, name: &str) -> Result<Option<String>> {
        let mut members = members(&mut *self.tx, self.household_id).await?;
        let same = |(_, n): &(i64, String)| n.to_lowercase() == name.to_lowercase();
        let known = members.iter().position(|(_, n)| n == name).or_else(|| members.iter().position(same));
        let (id, name) = match known {
            Some(i) => members.swap_remove(i),
            None if members.len() >= MEMBERS => return Ok(None),
            None => {
                sqlx::query_as("INSERT INTO members (household_id, name) VALUES ($1, $2) RETURNING id, name")
                    .bind(self.household_id)
                    .bind(name)
                    .fetch_one(&mut *self.tx)
                    .await?
            }
        };
        sqlx::query("INSERT INTO sessions (token_hash, member_id) VALUES ($1, $2)")
            .bind(token_hash(token))
            .bind(id)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query(
            "DELETE FROM sessions WHERE token_hash IN
                 (SELECT token_hash FROM sessions WHERE member_id = $1 ORDER BY created_at DESC OFFSET $2)",
        )
        .bind(id)
        .bind(SESSIONS_PER_MEMBER)
        .execute(&mut *self.tx)
        .await?;
        Ok(Some(name))
    }
}

async fn insert_event(
    db: &mut PgConnection,
    household_id: i64,
    pet_id: i64,
    at: DateTime<Utc>,
    who: &str,
    text: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO events (household_id, pet_id, at, who, text) VALUES ($1, $2, $3, $4, $5)")
        .bind(household_id)
        .bind(pet_id)
        .bind(at)
        .bind(who)
        .bind(text)
        .execute(db)
        .await?;
    Ok(())
}

/// If the pet's newest entry is the same text by the same person within 30 minutes, bump it to "<text> (×N)".
/// Returns whether it was.
async fn merge_event(db: &mut PgConnection, pet_id: i64, now: DateTime<Utc>, who: &str, text: &str) -> Result<bool> {
    let last: Option<(i64, DateTime<Utc>, String, String)> =
        sqlx::query_as("SELECT id, at, who, text FROM events WHERE pet_id = $1 ORDER BY id DESC LIMIT 1")
            .bind(pet_id)
            .fetch_optional(&mut *db)
            .await?;
    if let Some((id, last_at, last_who, last_text)) = last
        && last_who == who
        && now - last_at < Duration::minutes(30)
        && let Some(count) = repeat_count(&last_text, text)
    {
        sqlx::query("UPDATE events SET at = $1, text = $2 WHERE id = $3")
            .bind(now)
            .bind(format!("{text} (×{})", count + 1))
            .bind(id)
            .execute(db)
            .await?;
        return Ok(true);
    }
    Ok(false)
}

fn to_the_meadow(name: &str) -> String {
    format!("{name} is in the Meadow now, and can come home whenever you like 🌼")
}

/// Add a line, or count up the one before it, in the diary of a pet in the Meadow, which is never trimmed. On a day with very
/// many lines the last ones are not written down.
async fn add_meadow_line(db: &mut PgConnection, household_id: i64, pet_id: i64, now: DateTime<Utc>, who: &str, text: &str) -> Result<()> {
    let today = "SELECT count(*) FROM events WHERE pet_id = $1 AND at > $2";
    if !merge_event(db, pet_id, now, who, text).await?
        && sqlx::query_scalar::<_, i64>(today).bind(pet_id).bind(now - Duration::hours(24)).fetch_one(&mut *db).await? < MEADOW_LINES_PER_DAY
    {
        insert_event(db, household_id, pet_id, now, who, text).await?;
    }
    Ok(())
}

/// All the household's pets, (id, pet, when it moved to the Meadow, whether it lives at home all the same), first one first.
pub async fn pets(pool: &PgPool, household_id: i64) -> Result<Vec<(i64, Json<Pet>, Option<DateTime<Utc>>, bool)>> {
    let sql = "SELECT id, pet, moved_to_meadow_at, housemate_since IS NOT NULL FROM pets WHERE household_id = $1 ORDER BY moved_to_meadow_at, id";
    Ok(sqlx::query_as(sql).bind(household_id).fetch_all(pool).await?)
}

/// The newest 500 diary lines of a pet in the Meadow, newest first. Empty for any other pet.
pub async fn meadow_diary(db: impl PgExecutor<'_>, household_id: i64, pet_id: i64) -> Result<Vec<Event>> {
    let sql = "SELECT e.at, e.who, e.text FROM events e JOIN pets p ON p.id = e.pet_id
               WHERE p.household_id = $1 AND p.id = $2 AND p.moved_to_meadow_at IS NOT NULL
               ORDER BY e.id DESC LIMIT 500";
    Ok(sqlx::query_as(sql).bind(household_id).bind(pet_id).fetch_all(db).await?)
}

/// Cuddle a pet in the Meadow. Only its diary changes.
/// Returns the diary, or None if this household has no such pet there.
pub async fn meadow_cuddle(pool: &PgPool, clock: &Clock, member: &Member, pet_id: i64) -> Result<Option<Vec<Event>>> {
    let mut tx = pool.begin().await?;
    let sql = "SELECT pet->>'name' FROM pets
               WHERE household_id = $1 AND id = $2 AND moved_to_meadow_at IS NOT NULL FOR UPDATE";
    let name: Option<String> = sqlx::query_scalar(sql).bind(member.household_id).bind(pet_id).fetch_optional(&mut *tx).await?;
    let Some(name) = name else { return Ok(None) };
    let (now, text) = (clock.now(), format!("{} cuddled {name}", member.name));
    add_meadow_line(&mut tx, member.household_id, pet_id, now, &member.name, &text).await?;
    let diary = meadow_diary(&mut *tx, member.household_id, pet_id).await?;
    tx.commit().await?;
    Ok(Some(diary))
}

/// Find a household by its code as typed. The first household's code can be anything and has to match exactly.
pub async fn household_by_code(pool: &PgPool, typed: &str) -> Result<Option<Household>> {
    let sql = "SELECT id, name, code, start_key FROM households WHERE code IN ($1, $2) ORDER BY code = $1 DESC LIMIT 1";
    Ok(sqlx::query_as(sql).bind(typed).bind(codes::normalize(typed)).fetch_optional(pool).await?)
}

pub async fn household(pool: &PgPool, id: i64) -> Result<Household> {
    Ok(sqlx::query_as("SELECT id, name, code, start_key FROM households WHERE id = $1").bind(id).fetch_one(pool).await?)
}

pub async fn rename_household(pool: &PgPool, id: i64, name: &str) -> Result<Household> {
    let sql = "UPDATE households SET name = $1 WHERE id = $2 RETURNING id, name, code, start_key";
    Ok(sqlx::query_as(sql).bind(name).bind(id).fetch_one(pool).await?)
}

/// The id of the household with this start key.
pub async fn household_by_start_key(pool: &PgPool, key: &str) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT id FROM households WHERE start_key = $1").bind(key).fetch_optional(pool).await?)
}

/// Households that can be started in 24 hours with one key, and with all keys together.
const STARTS_PER_KEY: i64 = 10;
const STARTS: i64 = 30;
/// Advisory lock key: households are started one at a time, so that none slips past the limits or is started twice.
const START_LOCK: i64 = 0x7374617274;

/// Whether the limits leave room for another household with this key.
pub async fn may_start(db: impl PgExecutor<'_>, key: &str) -> Result<bool> {
    let sql = "SELECT count(*) FILTER (WHERE started_with = $1) < $2 AND count(*) < $3 FROM households
               WHERE started_with IS NOT NULL AND created_at > now() - interval '24 hours'";
    Ok(sqlx::query_scalar(sql).bind(key).bind(STARTS_PER_KEY).bind(STARTS).fetch_one(db).await?)
}

pub enum Start {
    /// The new household's pet. Nothing is saved until `commit`.
    New(Box<World>),
    /// This token already started one; the name of its member.
    Before(String),
    TooMany,
}

/// Start a household with someone's start key, for whoever will log in with `token`.
pub async fn start_household(pool: &PgPool, clock: &Clock, key: &str, token: &str, name: &str, tz: Tz, egg_name: String) -> Result<Start> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(START_LOCK).execute(&mut *tx).await?;
    if let Some(member) = member_by_token(&mut *tx, token).await? {
        return Ok(Start::Before(member.name));
    }
    if !may_start(&mut *tx, key).await? {
        return Ok(Start::TooMany);
    }
    let egg = Pet { name: egg_name, ..Pet::new(clock.now(), rand::random()) };
    let (id, _) = setup::new_household(&mut tx, name, tz, &egg).await?;
    let sql = "UPDATE households SET started_with = $1, friend_offer = (SELECT id FROM households WHERE start_key = $1) WHERE id = $2";
    sqlx::query(sql).bind(key).bind(id).execute(&mut *tx).await?;
    Ok(Start::New(Box::new(World::open_in(tx, clock, id).await?)))
}

/// The household's members, (id, name), first one first.
pub async fn members(db: impl PgExecutor<'_>, household_id: i64) -> Result<Vec<(i64, String)>> {
    let sql = "SELECT id, name FROM members WHERE household_id = $1 ORDER BY id";
    Ok(sqlx::query_as(sql).bind(household_id).fetch_all(db).await?)
}

pub async fn member_by_token(db: impl PgExecutor<'_>, token: &str) -> Result<Option<Member>> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.household_id, m.name, h.started_with IS NOT NULL AS started
         FROM sessions s JOIN members m ON m.id = s.member_id JOIN households h ON h.id = m.household_id
         WHERE s.token_hash = $1",
    )
    .bind(token_hash(token))
    .fetch_optional(db)
    .await?)
}

pub async fn treasures(db: impl PgExecutor<'_>, household_id: i64) -> Result<Vec<Treasure>> {
    Ok(sqlx::query_as(
        "SELECT t.item, t.count, m.name AS first_found_by, t.first_found_at
         FROM treasures t JOIN members m ON m.id = t.first_found_by
         WHERE t.household_id = $1 ORDER BY t.first_found_at",
    )
    .bind(household_id)
    .fetch_all(db)
    .await?)
}

pub async fn decorations(pool: &PgPool, household_id: i64) -> Result<Vec<Decoration>> {
    let sql = "SELECT item, x, y FROM decorations WHERE household_id = $1 ORDER BY item";
    Ok(sqlx::query_as(sql).bind(household_id).fetch_all(pool).await?)
}

/// Place or move a treasure in the household's Meadow. Returns false if the household doesn't have it.
pub async fn place(pool: &PgPool, household_id: i64, d: &Decoration) -> Result<bool> {
    let sql = "INSERT INTO decorations (household_id, item, x, y)
               SELECT household_id, item, $3, $4 FROM treasures WHERE household_id = $1 AND item = $2
               ON CONFLICT (household_id, item) DO UPDATE SET x = excluded.x, y = excluded.y";
    let placed = sqlx::query(sql).bind(household_id).bind(&d.item).bind(d.x).bind(d.y).execute(pool).await?;
    Ok(placed.rows_affected() == 1)
}

/// Take a treasure back from the Meadow. It never left the treasure box.
pub async fn take_back(pool: &PgPool, household_id: i64, item: &str) -> Result<()> {
    let sql = "DELETE FROM decorations WHERE household_id = $1 AND item = $2";
    sqlx::query(sql).bind(household_id).bind(item).execute(pool).await?;
    Ok(())
}

/// Save a device's subscription. A device that was subscribed before moves to this member and household. When the household
/// has too many, the member's own oldest makes room, or else the household's. The app sends it again each time it opens, so
/// the oldest is the device that has been away longest.
pub async fn upsert_push_sub(pool: &PgPool, member: &Member, sub: &PushSub) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT 1 FROM households WHERE id = $1 FOR NO KEY UPDATE").bind(member.household_id).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO push_subs (endpoint, household_id, member_id, p256dh, auth) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (endpoint) DO UPDATE SET household_id = excluded.household_id, member_id = excluded.member_id,
             p256dh = excluded.p256dh, auth = excluded.auth, created_at = excluded.created_at",
    )
    .bind(&sub.endpoint)
    .bind(member.household_id)
    .bind(member.id)
    .bind(&sub.p256dh)
    .bind(&sub.auth)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM push_subs WHERE endpoint IN
             (SELECT endpoint FROM push_subs WHERE household_id = $1 AND endpoint <> $3
              ORDER BY (member_id IS NOT DISTINCT FROM $2) DESC, created_at
              LIMIT (SELECT greatest(count(*) - $4, 0) FROM push_subs WHERE household_id = $1))",
    )
    .bind(member.household_id)
    .bind(member.id)
    .bind(&sub.endpoint)
    .bind(PUSH_SUBS)
    .execute(&mut *tx)
    .await?;
    Ok(tx.commit().await?)
}

pub async fn delete_push_sub(pool: &PgPool, household_id: i64, endpoint: &str) -> Result<()> {
    sqlx::query("DELETE FROM push_subs WHERE household_id = $1 AND endpoint = $2")
        .bind(household_id)
        .bind(endpoint)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn push_subs(pool: &PgPool, household_id: i64) -> Result<Vec<PushSub>> {
    Ok(sqlx::query_as("SELECT endpoint, p256dh, auth FROM push_subs WHERE household_id = $1")
        .bind(household_id)
        .fetch_all(pool)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn turns_are_per_household_and_forgotten_afterwards() {
        let turns = Arc::new(Turns::default());
        let first = turns.take(1).await.unwrap();
        assert!(turns.take(2).await.is_some(), "another household doesn't wait");

        let mut line = tokio::task::JoinSet::new();
        for _ in 1..LINE {
            let turns = turns.clone();
            line.spawn(async move { turns.take(1).await.is_some() });
        }
        tokio::task::yield_now().await;
        let start = tokio::time::Instant::now();
        assert!(turns.take(1).await.is_none());
        assert!(start.elapsed() < TURN_PATIENCE / 2, "the line is full");
        // They give up after a while. Those who gave up make room.
        assert_eq!(line.join_all().await, [false; LINE - 1]);
        assert!(start.elapsed() > TURN_PATIENCE / 2);
        drop(first);
        assert!(turns.take(1).await.is_some());

        for id in 0..1000 {
            turns.take(id).await.unwrap();
        }
        assert_eq!(turns.0.lock().unwrap().len(), 1, "only the last one is still there");
    }
}
