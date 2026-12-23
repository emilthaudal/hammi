//! First start on an empty Postgres: import the pet from the old SQLite database, or lay a new egg.
//! Every problem with the old database is an error that leaves Postgres empty. A pet is never silently replaced.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool};

use crate::db::{token_hash, Event, PushSub, Treasure};
use crate::game::{Pet, SpecialDay};
use crate::notify::NotifyState;
use crate::{codes, env_or, Clock};

/// Advisory lock key, so two servers starting together don't both do the first setup.
const SETUP_LOCK: i64 = 0x68616d6d69;

/// The old server saved the pet every minute, so a pet that is older than this is not its latest state.
const MAX_AGE: Duration = Duration::hours(1);
/// How far ahead of ours the old server's clock may have been.
const MAX_AHEAD: Duration = Duration::minutes(5);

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
    /// The pet's `last_tick`, exactly as stored.
    last_tick: String,
    wal_bytes: u64,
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
        // Bytes 18 and 19 of the header are 2 in WAL mode.
        let mut header = Vec::new();
        File::open(&copy)?.take(20).read_to_end(&mut header)?;
        if header.ends_with(&[2, 2]) && !Path::new(&format!("{path}-wal")).try_exists()? {
            bail!("{path}-wal is missing, and with it the latest changes; put it back next to {path}");
        }
        for suffix in ["-wal", "-shm"] {
            let from = format!("{path}{suffix}");
            if Path::new(&from).try_exists()? {
                std::fs::copy(&from, dir.path().join(format!("legacy.db{suffix}"))).with_context(|| format!("copying {from}"))?;
            }
        }

        let wal_bytes = std::fs::metadata(dir.path().join("legacy.db-wal")).map_or(0, |m| m.len());
        let db = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        ensure!(integrity == "ok", "integrity check failed");

        let (pet, notify): (String, String) = db
            .query_row("SELECT pet, notify FROM world WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .context("reading the pet")?;
        let last_tick_at = serde_json::from_str::<Pet>(&pet).context("parsing the pet")?.last_tick;
        let pet: Value = serde_json::from_str(&pet)?;
        let last_tick = pet["last_tick"].as_str().context("reading last_tick")?.to_string();
        // Lost WAL frames look like a healthy but older database, so the pet's age is the only sign of them.
        check_age(&last_tick, last_tick_at, Utc::now(), &env_or("LEGACY_ALLOW_STALE", ""))?;
        serde_json::from_str::<NotifyState>(&notify).context("parsing the notification state")?;

        Ok(Legacy {
            last_tick,
            wal_bytes,
            pet,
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

/// Refuse a pet that isn't current. `allowed` is the exact `last_tick` to accept anyway, so that a leftover
/// setting can't let another state of the pet through.
fn check_age(last_tick: &str, at: DateTime<Utc>, now: DateTime<Utc>, allowed: &str) -> Result<()> {
    if (-MAX_AHEAD..=MAX_AGE).contains(&(now - at)) {
        return Ok(());
    }
    ensure!(
        allowed == last_tick,
        "the pet was last saved at {last_tick}, but it is {now} now, so this is not its latest state; \
         to import it anyway, set LEGACY_ALLOW_STALE={last_tick}"
    );
    tracing::warn!("LEGACY_ALLOW_STALE accepts the pet from {last_tick}; remove the variable after this start");
    Ok(())
}

fn rows<T>(db: &Connection, sql: &str, read: impl FnMut(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>> {
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([], read)?.collect::<Result<_, _>>();
    rows.with_context(|| sql.to_string())
}

async fn insert_household(db: &mut PgConnection, name: &str, code: &str, tz: Tz, special_days: &[SpecialDay]) -> Result<i64> {
    let sql = "INSERT INTO households (name, code, tz, special_days) VALUES ($1, $2, $3, $4) RETURNING id";
    Ok(sqlx::query_scalar(sql).bind(name).bind(code).bind(tz.name()).bind(Json(special_days)).fetch_one(db).await?)
}

/// Make a household with a new random code and this egg. Returns its id and code.
pub async fn new_household(db: &mut PgConnection, name: &str, tz: Tz, egg: &Pet) -> Result<(i64, String)> {
    let code = codes::generate();
    let id = insert_household(db, name, &code, tz, &[]).await?;
    lay_egg(db, id, egg).await?;
    Ok((id, code))
}

const INSERT_PET: &str = "INSERT INTO pets (household_id, pet, notify, created_at) VALUES ($1, $2, $3, $4) RETURNING id";

/// Give the household a new egg and return its id.
pub async fn lay_egg(db: &mut PgConnection, household: i64, egg: &Pet) -> Result<i64> {
    let insert = sqlx::query_scalar(INSERT_PET).bind(household).bind(Json(egg)).bind(Json(NotifyState::default()));
    Ok(insert.bind(egg.created_at).fetch_one(db).await?)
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
    let import = |path: String| Legacy::read(&path).with_context(|| format!("importing {path}"));
    let legacy = match (std::env::var("LEGACY_SQLITE_PATH"), env_or("DATABASE_PATH", "")) {
        (Ok(path), _) if path.is_empty() => None,
        (Ok(path), _) => Some(import(path)?),
        (Err(_), path) if path.is_empty() => {
            bail!("no old database to import: set DATABASE_PATH, or set LEGACY_SQLITE_PATH to an empty value for a new egg")
        }
        (Err(_), path) => Some(import(path)?),
    };

    let household = insert_household(&mut tx, "Home", &code, tz, &special_days).await?;

    let Some(legacy) = legacy else {
        lay_egg(&mut tx, household, &Pet::new(clock.now(), rand::random())).await?;
        tx.commit().await?;
        tracing::info!("no pet yet, laid a new egg; {} special day(s)", special_days.len());
        return Ok(());
    };

    let pet_id: i64 = sqlx::query_scalar(INSERT_PET)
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
         {treasures} treasure(s), {push_subs} push subscription(s), {} special day(s); last_tick {}, WAL {} bytes",
        special_days.len(),
        legacy.last_tick,
        legacy.wal_bytes
    );
    Ok(())
}
