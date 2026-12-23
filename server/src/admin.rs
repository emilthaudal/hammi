//! Commands Emil runs by hand. They only print to the terminal, never to the server's log.

use anyhow::{anyhow, ensure, Context, Result};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use sqlx::PgPool;

use crate::game::Pet;
use crate::{api, codes, env_or, setup};

async fn pool() -> Result<PgPool> {
    let url = std::env::var("DATABASE_URL").context("DATABASE_URL must be set")?;
    PgPool::connect(&url).await.context("connecting to Postgres")
}

pub async fn new_household(name: &str, tz: &str) -> Result<()> {
    ensure!(!name.starts_with('-'), "{name} is not a household name");
    let name = api::clean_name("name", name, api::HOUSEHOLD_NAME_MAX).map_err(|e| anyhow!(e.1))?;
    let tz: Tz = tz.parse().map_err(|e| anyhow!("--tz: {e}"))?;
    let mut tx = pool().await?.begin().await?;
    // The first household is made by the server itself, which may have an old pet to import into it.
    let started: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM households)").fetch_one(&mut *tx).await.context("start the server once first")?;
    ensure!(started, "start the server once first: it creates the first household");

    let (id, code) = setup::new_household(&mut tx, &name, tz, &Pet::new(Utc::now(), rand::random())).await?;
    tx.commit().await?;

    print_invite(id, &name, &code);
    Ok(())
}

/// Replaces a household's code, and the keys in its links for starting a new household and for friends. Everyone who is logged in stays logged in.
pub async fn new_code(id: &str) -> Result<()> {
    let id: i64 = id.parse().context("the household's id is a number, see `hammi-server households`")?;
    let code = codes::generate();
    let name: Option<String> = sqlx::query_scalar("UPDATE households SET code = $1, start_key = DEFAULT, friend_key = DEFAULT WHERE id = $2 RETURNING name")
        .bind(&code)
        .bind(id)
        .fetch_optional(&pool().await?)
        .await?;
    print_invite(id, &name.with_context(|| format!("there is no household {id}"))?, &code);
    Ok(())
}

fn print_invite(id: i64, name: &str, code: &str) {
    let host = env_or("PUBLIC_URL", "https://hammi.thaudal.com");
    println!("Household {id}: {name}");
    println!("Code:   {code}");
    println!("Invite: {}/#join={code}", host.trim_end_matches('/'));
}

pub async fn households() -> Result<()> {
    let rows: Vec<(i64, String, i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT h.id, h.name, count(m.id), h.created_at FROM households h LEFT JOIN members m ON m.household_id = h.id
         GROUP BY h.id ORDER BY h.id",
    )
    .fetch_all(&pool().await?)
    .await?;
    println!("{:>4}  {:<32}  {:>7}  created", "id", "name", "members");
    for (id, name, members, created) in rows {
        println!("{id:>4}  {name:<32}  {members:>7}  {}", created.format("%Y-%m-%d"));
    }
    Ok(())
}
