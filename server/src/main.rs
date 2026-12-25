mod admin;
mod api;
#[cfg(test)]
mod bench;
mod codes;
mod db;
mod friends;
#[cfg(test)]
mod fuzz;
mod game;
mod gifts;
mod notify;
mod push;
mod setup;
mod web;

use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Duration, Utc};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::Connection;
use tokio::time::timeout;

use codes::Guesses;
use db::World;
use notify::Note;
use push::{Delivery, Pusher};

/// How long to keep trying to reach Postgres at startup.
const CONNECT_PATIENCE: StdDuration = StdDuration::from_secs(180);
/// How long the ticker waits for Postgres before it gives up on one household.
const TICK_TIMEOUT: StdDuration = StdDuration::from_secs(30);

/// Wall clock, optionally sped up for local testing with HAMMI_SPEED.
pub struct Clock {
    started_real: Instant,
    started_at: DateTime<Utc>,
    speed: f64,
}

impl Clock {
    pub fn now(&self) -> DateTime<Utc> {
        let elapsed = self.started_real.elapsed().as_secs_f64() * self.speed;
        self.started_at + Duration::milliseconds((elapsed * 1000.0) as i64)
    }
}

pub struct AppState {
    pub pool: PgPool,
    pub clock: Clock,
    pub pusher: Option<Pusher>,
    pub guesses: Guesses,
    /// Held by whoever is starting a household.
    pub starting: tokio::sync::Mutex<()>,
    pub turns: db::Turns,
    pub push_hosts: String,
}

pub type Shared = Arc<AppState>;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve().await,
        ["gen-vapid"] => push::gen_vapid(),
        ["households"] => admin::households().await,
        ["new-household", name] => admin::new_household(name, "Europe/Copenhagen").await,
        ["new-household", name, "--tz", tz] => admin::new_household(name, tz).await,
        ["new-code", id] => admin::new_code(id).await,
        _ => bail!(
            "usage: hammi-server [gen-vapid | households | new-household \"<name>\" [--tz Europe/Copenhagen] | new-code <household id>]"
        ),
    }
}

async fn serve() -> Result<()> {
    tracing_subscriber::fmt().init();

    let clock = Clock {
        started_real: Instant::now(),
        started_at: Utc::now(),
        speed: env_or("HAMMI_SPEED", "1").parse().context("HAMMI_SPEED must be a number")?,
    };

    let database_url = std::env::var("DATABASE_URL").context("DATABASE_URL must be set")?;
    let pool = connect(&database_url).await.context("connecting to Postgres")?;
    // A newer release may have run migrations this one doesn't know. Without this, rolling back to this one can't start.
    sqlx::migrate!().set_ignore_missing(true).run(&pool).await?;
    setup::first_household(&pool, &clock).await.context("first setup failed, nothing was saved")?;

    let pusher = match (std::env::var("VAPID_PRIVATE_KEY"), std::env::var("VAPID_PUBLIC_KEY")) {
        (Ok(private), Ok(public)) => {
            Some(Pusher::new(private, public, env_or("VAPID_SUBJECT", "mailto:hammi@example.com"))?)
        }
        _ => {
            tracing::warn!("VAPID keys not set, push notifications are disabled");
            None
        }
    };

    let state: Shared = Arc::new(AppState {
        pool,
        clock,
        pusher,
        guesses: Guesses::new(Instant::now()),
        starting: Default::default(),
        turns: Default::default(),
        push_hosts: env_or("PUSH_HOSTS", push::HOSTS),
    });
    tokio::spawn(ticker(state.clone()));

    let static_dir = env_or("STATIC_DIR", "../web/dist");
    let app = web::app(state, &static_dir);

    let addr = format!("0.0.0.0:{}", env_or("PORT", "8080"));
    tracing::info!("listening on {addr}");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

/// Connect to Postgres, waiting out a short outage.
async fn connect(database_url: &str) -> Result<PgPool> {
    let options = database_url.parse::<PgConnectOptions>()?.options([
        // Give up on a stuck lock instead of queueing behind it forever.
        ("lock_timeout", "10s"),
        // Let go of a pet's lock when the connection that holds it is lost without Postgres noticing.
        ("idle_in_transaction_session_timeout", "30s"),
    ]);
    // sqlx pings a connection before taking it back, without a time limit: a dead one would use up its place for good.
    let pool_options = PgPoolOptions::new()
        .acquire_timeout(StdDuration::from_secs(5))
        // After a silent network loss every idle connection is dead, and the ticker would find only one a minute.
        .idle_timeout(StdDuration::from_secs(30))
        .after_release(|conn, _| {
            Box::pin(async move {
                timeout(StdDuration::from_secs(5), conn.ping()).await.map_err(|_| sqlx::Error::PoolTimedOut)??;
                Ok(true)
            })
        });
    let started = Instant::now();
    loop {
        match pool_options.clone().connect_with(options.clone()).await {
            Ok(pool) => return Ok(pool),
            Err(e) if started.elapsed() < CONNECT_PATIENCE => {
                tracing::warn!("can't reach Postgres yet, trying again: {e}");
                tokio::time::sleep(StdDuration::from_secs(2)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Once a minute (of game time): advance every household's pet and send any due notifications.
async fn ticker(state: Shared) {
    let period = StdDuration::from_secs_f64((60.0 / state.clock.speed).max(0.05));
    let mut interval = tokio::time::interval(period);
    loop {
        interval.tick().await;
        let list = sqlx::query_scalar("SELECT id FROM households ORDER BY id").fetch_all(&state.pool);
        let households: Vec<i64> = match timeout(TICK_TIMEOUT, list).await {
            Ok(Ok(ids)) => ids,
            Ok(Err(e)) => {
                tracing::error!("listing households failed: {e:#}");
                continue;
            }
            Err(_) => {
                tracing::error!("listing households timed out");
                continue;
            }
        };
        for id in households {
            // In a task of its own, so that even a panic only affects this household.
            let mut task = tokio::spawn(tick(state.clone(), id));
            match timeout(TICK_TIMEOUT, &mut task).await {
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(e))) => tracing::error!("tick failed for household {id}: {e:#}"),
                Ok(Err(e)) => tracing::error!("tick failed for household {id}: {e}"),
                Err(_) => {
                    task.abort();
                    tracing::error!("tick timed out for household {id}");
                }
            }
        }
    }
}

async fn tick(state: Shared, household_id: i64) -> Result<()> {
    let mut w = World::open(&state.pool, &state.clock, household_id).await?;
    let notes = w.notify.due(&w.pet, w.now, w.tz);
    if notes.is_empty() && !w.news {
        // A crash may lose this save: the next tick works out the same again. So nobody has to wait for a slow disk.
        sqlx::query("SET LOCAL synchronous_commit = off").execute(&mut *w.tx).await?;
    }
    // Commit what is about to be sent before sending it, so another server never sends it too.
    w.commit().await?;
    if !notes.is_empty() {
        tokio::spawn(async move { send_all(&state, household_id, &notes).await });
    }
    Ok(())
}

async fn send_all(state: &Shared, household_id: i64, notes: &[Note]) {
    let Some(pusher) = &state.pusher else { return };
    let subs = match db::push_subs(&state.pool, household_id).await {
        Ok(s) => s,
        Err(e) => return tracing::error!("loading push subscriptions failed: {e:#}"),
    };
    for note in notes {
        for sub in &subs {
            match pusher.send(sub, note).await {
                Ok(Delivery::Sent) => tracing::info!("pushed to household {household_id}"),
                Ok(Delivery::Gone) => {
                    let _ = db::delete_push_sub(&state.pool, household_id, &sub.endpoint).await;
                }
                Err(e) => tracing::warn!("push failed: {e:#}"),
            }
        }
    }
}
