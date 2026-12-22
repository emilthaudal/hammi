mod api;
mod db;
mod game;
mod gifts;
mod notify;
mod push;
mod setup;

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use db::World;
use notify::Note;
use push::{Delivery, Pusher};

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
}

pub type Shared = Arc<AppState>;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

#[tokio::main]
async fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("gen-vapid") {
        return push::gen_vapid();
    }
    tracing_subscriber::fmt().init();

    let clock = Clock {
        started_real: Instant::now(),
        started_at: Utc::now(),
        speed: env_or("HAMMI_SPEED", "1").parse().context("HAMMI_SPEED must be a number")?,
    };

    let database_url = std::env::var("DATABASE_URL").context("DATABASE_URL must be set")?;
    // Give up on a stuck lock instead of queueing behind it forever.
    let options = database_url.parse::<PgConnectOptions>()?.options([("lock_timeout", "10s")]);
    let pool = PgPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect_with(options)
        .await
        .context("connecting to Postgres")?;
    sqlx::migrate!().run(&pool).await?;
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

    let state: Shared = Arc::new(AppState { pool, clock, pusher });
    tokio::spawn(ticker(state.clone()));

    let static_dir = env_or("STATIC_DIR", "../web/dist");
    let spa = ServeDir::new(&static_dir).fallback(ServeFile::new(format!("{static_dir}/index.html")));
    let app = api::router(state).fallback_service(spa).layer(TraceLayer::new_for_http());

    let addr = format!("0.0.0.0:{}", env_or("PORT", "8080"));
    tracing::info!("listening on {addr}");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

/// Once a minute (of game time): advance every household's pet and send any due notifications.
async fn ticker(state: Shared) {
    let period = std::time::Duration::from_secs_f64((60.0 / state.clock.speed).max(0.05));
    let mut interval = tokio::time::interval(period);
    loop {
        interval.tick().await;
        let households: Vec<i64> = match sqlx::query_scalar("SELECT id FROM households ORDER BY id").fetch_all(&state.pool).await {
            Ok(ids) => ids,
            Err(e) => {
                tracing::error!("listing households failed: {e:#}");
                continue;
            }
        };
        for id in households {
            // In a task of its own, so that even a panic only affects this household.
            match tokio::spawn(tick(state.clone(), id)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::error!("tick failed for household {id}: {e:#}"),
                Err(e) => tracing::error!("tick failed for household {id}: {e}"),
            }
        }
    }
}

async fn tick(state: Shared, household_id: i64) -> Result<()> {
    let mut w = World::open(&state.pool, &state.clock, household_id).await?;
    let notes = w.notify.due(&w.pet, w.now, w.tz);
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
