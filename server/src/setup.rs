//! First start on an empty Postgres: import the pet from the old SQLite database, or lay a new egg.
//! Every problem with the old database is an error that leaves Postgres empty. A pet is never silently replaced.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use anyhow::{ensure, Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::PgPool;

use crate::db::{token_hash, Event, PushSub, Treasure};
use crate::game::{Pet, SpecialDay};
use crate::notify::NotifyState;
use crate::{env_or, Clock};

/// Advisory lock key, so two servers starting together don't both do the first setup.
const SETUP_LOCK: i64 = 0x68616d6d69;

struct Session {
    token: String,
    name: String,
    created_at: DateTime<Utc>,
}

struct Gift {
    player: String,
    day: NaiveDate,
    item: String,
}

/// Everything in the old SQLite database.
struct Legacy {
    pet: Value,
    notify: Value,
    events: Vec<Event>,
    sessions: Vec<Session>,
    gifts: Vec<Gift>,
    treasures: Vec<Treasure>,
    push_subs: Vec<(PushSub, DateTime<Utc>)>,
}

impl Legacy {
    /// Read a copy, because merely opening a WAL-mode database can write to it.
    fn read(path: &str) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let copy = dir.path().join("legacy.db");
        std::fs::copy(path, &copy).with_context(|| format!("copying {path}"))?;
        for suffix in ["-wal", "-shm"] {
            let from = format!("{path}{suffix}");
            if Path::new(&from).try_exists()? {
                std::fs::copy(&from, dir.path().join(format!("legacy.db{suffix}"))).with_context(|| format!("copying {from}"))?;
            }
        }

        let db = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        ensure!(integrity == "ok", "integrity check failed");

        let (pet, notify): (String, String) = db
            .query_row("SELECT pet, notify FROM world WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .context("reading the pet")?;
        serde_json::from_str::<Pet>(&pet).context("parsing the pet")?;
        serde_json::from_str::<NotifyState>(&notify).context("parsing the notification state")?;

        Ok(Legacy {
            pet: serde_json::from_str(&pet)?,
            notify: serde_json::from_str(&notify)?,
            events: rows(&db, "SELECT at, who, text FROM events ORDER BY id", |r| {
                Ok(Event { at: r.get(0)?, who: r.get(1)?, text: r.get(2)? })
            })?,
            sessions: rows(&db, "SELECT token, name, created_at FROM sessions", |r| {
                Ok(Session { token: r.get(0)?, name: r.get(1)?, created_at: r.get(2)? })
            })?,
            gifts: rows(&db, "SELECT player, day, item FROM gifts", |r| {
                Ok(Gift { player: r.get(0)?, day: r.get(1)?, item: r.get(2)? })
            })?,
            treasures: rows(&db, "SELECT item, count, first_found_by, first_found_at FROM treasures", |r| {
                Ok(Treasure { item: r.get(0)?, count: r.get(1)?, first_found_by: r.get(2)?, first_found_at: r.get(3)? })
            })?,
            push_subs: rows(&db, "SELECT endpoint, p256dh, auth, created_at FROM push_subs", |r| {
                Ok((PushSub { endpoint: r.get(0)?, p256dh: r.get(1)?, auth: r.get(2)? }, r.get(3)?))
            })?,
        })
    }
}

fn rows<T>(db: &Connection, sql: &str, read: impl FnMut(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>> {
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([], read)?.collect::<Result<_, _>>();
    rows.with_context(|| sql.to_string())
}

/// Make sure there is a household. Does nothing once there is one.
pub async fn first_household(pool: &PgPool, clock: &Clock) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(SETUP_LOCK).execute(&mut *tx).await?;
    if sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM households)").fetch_one(&mut *tx).await? {
        return Ok(());
    }

    let code = std::env::var("HAMMI_PASSCODE").context("HAMMI_PASSCODE must be set")?;
    let tz: Tz = env_or("HAMMI_TZ", "Europe/Copenhagen").parse().map_err(|e| anyhow::anyhow!("HAMMI_TZ: {e}"))?;
    let special_days = SpecialDay::parse_list(&env_or("HAMMI_CELEBRATE", ""));
    let legacy_path = env_or("LEGACY_SQLITE_PATH", &env_or("DATABASE_PATH", ""));
    let legacy = if legacy_path.is_empty() {
        None
    } else {
        Some(Legacy::read(&legacy_path).with_context(|| format!("importing {legacy_path}"))?)
    };

    let household: i64 =
        sqlx::query_scalar("INSERT INTO households (name, code, tz, special_days) VALUES ('Home', $1, $2, $3) RETURNING id")
            .bind(code)
            .bind(tz.name())
            .bind(Json(&special_days))
            .fetch_one(&mut *tx)
            .await?;
    let insert_pet = "INSERT INTO pets (household_id, pet, notify, created_at) VALUES ($1, $2, $3, $4) RETURNING id";

    let Some(legacy) = legacy else {
        let pet = Pet::new(clock.now());
        sqlx::query(insert_pet)
            .bind(household)
            .bind(Json(&pet))
            .bind(Json(NotifyState::default()))
            .bind(pet.created_at)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        tracing::info!("no pet yet, laid a new egg; {} special day(s)", special_days.len());
        return Ok(());
    };

    let pet_id: i64 = sqlx::query_scalar(insert_pet)
        .bind(household)
        .bind(Json(&legacy.pet))
        .bind(Json(&legacy.notify))
        .bind(serde_json::from_value::<Pet>(legacy.pet.clone())?.created_at)
        .fetch_one(&mut *tx)
        .await?;

    let names: BTreeSet<&str> = (legacy.sessions.iter().map(|s| s.name.as_str()))
        .chain(legacy.gifts.iter().map(|g| g.player.as_str()))
        .chain(legacy.treasures.iter().map(|t| t.first_found_by.as_str()))
        .collect();
    let mut members: HashMap<&str, i64> = HashMap::new();
    for name in names {
        let id = sqlx::query_scalar("INSERT INTO members (household_id, name) VALUES ($1, $2) RETURNING id")
            .bind(household)
            .bind(name)
            .fetch_one(&mut *tx)
            .await?;
        members.insert(name, id);
    }

    for e in &legacy.events {
        sqlx::query("INSERT INTO events (household_id, pet_id, at, who, text) VALUES ($1, $2, $3, $4, $5)")
            .bind(household)
            .bind(pet_id)
            .bind(e.at)
            .bind(&e.who)
            .bind(&e.text)
            .execute(&mut *tx)
            .await?;
    }
    for s in &legacy.sessions {
        sqlx::query("INSERT INTO sessions (token_hash, member_id, created_at) VALUES ($1, $2, $3)")
            .bind(token_hash(&s.token))
            .bind(members[s.name.as_str()])
            .bind(s.created_at)
            .execute(&mut *tx)
            .await?;
    }
    for g in &legacy.gifts {
        sqlx::query("INSERT INTO gifts (member_id, day, item) VALUES ($1, $2, $3)")
            .bind(members[g.player.as_str()])
            .bind(g.day)
            .bind(&g.item)
            .execute(&mut *tx)
            .await?;
    }
    for t in &legacy.treasures {
        sqlx::query(
            "INSERT INTO treasures (household_id, item, count, first_found_by, first_found_at) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(household)
        .bind(&t.item)
        .bind(t.count)
        .bind(members[t.first_found_by.as_str()])
        .bind(t.first_found_at)
        .execute(&mut *tx)
        .await?;
    }
    for (sub, created_at) in &legacy.push_subs {
        sqlx::query("INSERT INTO push_subs (endpoint, household_id, p256dh, auth, created_at) VALUES ($1, $2, $3, $4, $5)")
            .bind(&sub.endpoint)
            .bind(household)
            .bind(&sub.p256dh)
            .bind(&sub.auth)
            .bind(created_at)
            .execute(&mut *tx)
            .await?;
    }

    let (Json(pet), Json(notify)): (Json<Value>, Json<Value>) =
        sqlx::query_as("SELECT pet, notify FROM pets").fetch_one(&mut *tx).await?;
    ensure!(pet == legacy.pet && notify == legacy.notify, "the imported pet differs from the source");
    let imported: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM members), (SELECT count(*) FROM events), (SELECT count(*) FROM sessions),
                (SELECT count(*) FROM gifts), (SELECT count(*) FROM treasures), (SELECT count(*) FROM push_subs)",
    )
    .fetch_one(&mut *tx)
    .await?;
    let source = (
        members.len() as i64,
        legacy.events.len() as i64,
        legacy.sessions.len() as i64,
        legacy.gifts.len() as i64,
        legacy.treasures.len() as i64,
        legacy.push_subs.len() as i64,
    );
    ensure!(imported == source, "imported {imported:?} rows, the source has {source:?}");
    tx.commit().await?;

    let (members, events, sessions, gifts, treasures, push_subs) = imported;
    tracing::info!(
        "imported the pet from SQLite: {members} member(s), {events} event(s), {sessions} session(s), {gifts} gift(s), \
         {treasures} treasure(s), {push_subs} push subscription(s), {} special day(s)",
        special_days.len()
    );
    Ok(())
}
