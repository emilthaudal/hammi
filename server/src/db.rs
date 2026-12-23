//! Everything stored in Postgres. A pet is only ever changed through `World`, which holds a lock on its row.

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor, PgPool, Postgres, Transaction};

use crate::game::{self, Ctx, Happening, Pet, SpecialDay};
use crate::notify::NotifyState;
use crate::{codes, Clock};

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

#[derive(FromRow)]
pub struct PushSub {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

#[derive(Serialize, FromRow)]
pub struct Household {
    #[serde(skip)]
    pub id: i64,
    pub name: String,
    pub code: String,
}

/// The logged-in player.
#[derive(FromRow)]
pub struct Member {
    pub id: i64,
    pub household_id: i64,
    pub name: String,
}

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

/// A household's pet, locked and brought up to `now`. Nothing is saved until `commit`.
pub struct World {
    pub tx: Transaction<'static, Postgres>,
    household_id: i64,
    pet_id: i64,
    pub now: DateTime<Utc>,
    pub tz: Tz,
    pub special_days: Vec<SpecialDay>,
    pub pet: Pet,
    pub notify: NotifyState,
}

impl World {
    /// Lock the household's pet, bring it up to the present and log what happened meanwhile.
    pub async fn open(pool: &PgPool, clock: &Clock, household_id: i64) -> Result<Self> {
        let mut tx = pool.begin().await?;
        let (pet_id, Json(pet), Json(notify), tz, Json(special_days)): (_, _, _, String, _) = sqlx::query_as(
            "SELECT p.id, p.pet, p.notify, h.tz, h.special_days
             FROM pets p JOIN households h ON h.id = p.household_id
             WHERE p.household_id = $1 AND p.moved_to_meadow_at IS NULL
             FOR UPDATE OF p",
        )
        .bind(household_id)
        .fetch_one(&mut *tx)
        .await
        .context("loading the pet")?;
        let tz = tz.parse().map_err(|e| anyhow::anyhow!("household time zone: {e}"))?;
        // Read the clock only now that we have the lock, so time never runs backwards between lock holders.
        let mut world = World { tx, household_id, pet_id, now: clock.now(), tz, special_days, pet, notify };
        world.advance().await?;
        Ok(world)
    }

    async fn advance(&mut self) -> Result<()> {
        let happenings = self.pet.tick(
            self.now,
            &mut Ctx { tz: self.tz, special_days: &self.special_days, roll: &mut || rand::random::<f64>() },
        );
        let name = self.pet.name.clone();
        for h in &happenings {
            let text = match h {
                Happening::Hatched => format!("{name} hatched!"),
                Happening::Grew(game::Stage::Adult) => match self.pet.form {
                    Some(form) => format!("{name} grew up into a {} hamster!", serde_json::to_value(form)?.as_str().unwrap_or("")),
                    None => format!("{name} grew up!"),
                },
                Happening::Grew(_) => format!("{name} grew up a little!"),
                Happening::FellAsleep => format!("{name} fell asleep"),
                Happening::WokeUp => format!("{name} woke up"),
                Happening::Birthday(weeks) => game::birthday_text(&name, *weeks),
                Happening::SpecialDay(text) => text.clone(),
                Happening::Pooped | Happening::Wished(_) => continue,
            };
            self.add_event(self.pet.last_tick, &name, &text).await?;
        }
        self.notify.record(&self.pet, &happenings);
        Ok(())
    }

    /// Save the pet and everything else done in this transaction, and let go of the lock.
    pub async fn commit(mut self) -> Result<()> {
        sqlx::query("UPDATE pets SET pet = $1, notify = $2 WHERE id = $3")
            .bind(Json(&self.pet))
            .bind(Json(&self.notify))
            .bind(self.pet_id)
            .execute(&mut *self.tx)
            .await?;
        Ok(self.tx.commit().await?)
    }

    pub async fn add_event(&mut self, at: DateTime<Utc>, who: &str, text: &str) -> Result<()> {
        sqlx::query("INSERT INTO events (household_id, pet_id, at, who, text) VALUES ($1, $2, $3, $4, $5)")
            .bind(self.household_id)
            .bind(self.pet_id)
            .bind(at)
            .bind(who)
            .bind(text)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query(
            "DELETE FROM events WHERE pet_id = $1
             AND id <= (SELECT id FROM events WHERE pet_id = $1 ORDER BY id DESC OFFSET 200 LIMIT 1)",
        )
        .bind(self.pet_id)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Like `add_event`, but if the newest entry is the same text by the same person within 30 minutes,
    /// bump it to "<text> (×N)" instead of adding a line.
    pub async fn add_or_merge_event(&mut self, who: &str, text: &str) -> Result<()> {
        let last: Option<(i64, DateTime<Utc>, String, String)> =
            sqlx::query_as("SELECT id, at, who, text FROM events WHERE pet_id = $1 ORDER BY id DESC LIMIT 1")
                .bind(self.pet_id)
                .fetch_optional(&mut *self.tx)
                .await?;
        if let Some((id, last_at, last_who, last_text)) = last
            && last_who == who
            && self.now - last_at < Duration::minutes(30)
            && let Some(count) = repeat_count(&last_text, text)
        {
            sqlx::query("UPDATE events SET at = $1, text = $2 WHERE id = $3")
                .bind(self.now)
                .bind(format!("{text} (×{})", count + 1))
                .bind(id)
                .execute(&mut *self.tx)
                .await?;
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
        Ok(Some(count == 1))
    }

    /// Log `name` in with a new token, creating the member the first time. Returns the member's name, which may have
    /// other capitals than `name`. Older households can have both "Emil" and "emil", so the exact name goes first.
    pub async fn create_session(&mut self, token: &str, name: &str) -> Result<String> {
        let mut members = members(&mut *self.tx, self.household_id).await?;
        let same = |(_, n): &(i64, String)| n.to_lowercase() == name.to_lowercase();
        let known = members.iter().position(|(_, n)| n == name).or_else(|| members.iter().position(same));
        let (id, name) = match known {
            Some(i) => members.swap_remove(i),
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
        Ok(name)
    }
}

/// Find a household by its code as typed. The first household's code can be anything and has to match exactly.
pub async fn household_by_code(pool: &PgPool, typed: &str) -> Result<Option<Household>> {
    let sql = "SELECT id, name, code FROM households WHERE code IN ($1, $2) ORDER BY code = $1 DESC LIMIT 1";
    Ok(sqlx::query_as(sql).bind(typed).bind(codes::normalize(typed)).fetch_optional(pool).await?)
}

pub async fn household(pool: &PgPool, id: i64) -> Result<Household> {
    Ok(sqlx::query_as("SELECT id, name, code FROM households WHERE id = $1").bind(id).fetch_one(pool).await?)
}

pub async fn rename_household(pool: &PgPool, id: i64, name: &str) -> Result<Household> {
    let sql = "UPDATE households SET name = $1 WHERE id = $2 RETURNING id, name, code";
    Ok(sqlx::query_as(sql).bind(name).bind(id).fetch_one(pool).await?)
}

/// The household's members, (id, name), first one first.
pub async fn members(db: impl PgExecutor<'_>, household_id: i64) -> Result<Vec<(i64, String)>> {
    let sql = "SELECT id, name FROM members WHERE household_id = $1 ORDER BY id";
    Ok(sqlx::query_as(sql).bind(household_id).fetch_all(db).await?)
}

pub async fn member_by_token(pool: &PgPool, token: &str) -> Result<Option<Member>> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.household_id, m.name FROM sessions s JOIN members m ON m.id = s.member_id
         WHERE s.token_hash = $1",
    )
    .bind(token_hash(token))
    .fetch_optional(pool)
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

/// Save a device's subscription. A device that was subscribed before moves to this member and household.
pub async fn upsert_push_sub(pool: &PgPool, member: &Member, sub: &PushSub) -> Result<()> {
    sqlx::query(
        "INSERT INTO push_subs (endpoint, household_id, member_id, p256dh, auth) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (endpoint) DO UPDATE SET household_id = excluded.household_id, member_id = excluded.member_id,
             p256dh = excluded.p256dh, auth = excluded.auth",
    )
    .bind(&sub.endpoint)
    .bind(member.household_id)
    .bind(member.id)
    .bind(&sub.p256dh)
    .bind(&sub.auth)
    .execute(pool)
    .await?;
    Ok(())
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
