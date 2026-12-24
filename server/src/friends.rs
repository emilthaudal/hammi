//! Friendships between households. Whoever changes one first locks the households, the lower id first, so two changes can't wait
//! for each other. None of this touches a pet.

use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, PgPool, Postgres, Transaction};

/// How many friends a household can have, and how many households can be waiting for its answer.
pub const FRIENDS: i64 = 20;
const REQUESTS: i64 = 10;

/// Another household, as its friends see it.
#[derive(Serialize, FromRow)]
pub struct Friend {
    /// The friendship's id, not the household's.
    id: String,
    name: String,
}

/// Everything a household gets to see about its friendships.
#[derive(Serialize)]
pub struct Friends {
    /// The household's own, for its friend link.
    key: String,
    friends: Vec<Friend>,
    /// Those who would like to be friends.
    requests: Vec<Friend>,
    /// Whether someone may still ask the household that shared the start link.
    ask: bool,
}

/// A name from another household, safe to show in the middle of a line: no control over the direction of the text, nothing
/// invisible except what emoji need, and no towers of accents.
pub fn shown(name: &str) -> String {
    let accent = |c| matches!(c, '\u{300}'..='\u{36F}' | '\u{483}'..='\u{489}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}');
    let mut accents = 0;
    let shown: String = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| {
            let stays = c == ' ' || !crate::api::invisible(c);
            if accent(c) {
                accents += 1;
                return accents <= 2;
            }
            // An invisible one in between doesn't end a tower of accents.
            if stays {
                accents = 0;
            }
            stays || matches!(c, '\u{200D}' | '\u{FE0F}')
        })
        .collect();
    shown.trim().to_string()
}

pub async fn friends(pool: &PgPool, me: i64) -> Result<Friends> {
    let (key, ask) = sqlx::query_as("SELECT friend_key, friend_offer IS NOT NULL FROM households WHERE id = $1").bind(me).fetch_one(pool).await?;
    // Someone I asked is in neither list.
    let sql = "SELECT f.id, h.name FROM friendships f JOIN households h ON h.id = f.low + f.high - $1
               WHERE (f.low = $1 OR f.high = $1) AND f.waiting_for IS NOT DISTINCT FROM $2 ORDER BY f.created_at, f.id";
    let list = async |waiting_for: Option<i64>| -> Result<Vec<Friend>> {
        let found: Vec<Friend> = sqlx::query_as(sql).bind(me).bind(waiting_for).fetch_all(pool).await?;
        Ok(found.into_iter().map(|f| Friend { name: shown(&f.name), ..f }).collect())
    };
    Ok(Friends { key, friends: list(None).await?, requests: list(Some(me)).await?, ask })
}

/// Whose friend link this is: the household's id and name.
pub async fn household_by_key(pool: &PgPool, key: &str) -> Result<Option<(i64, String)>> {
    Ok(sqlx::query_as("SELECT id, name FROM households WHERE friend_key = $1").bind(key).fetch_optional(pool).await?)
}

pub async fn are_friends(pool: &PgPool, a: i64, b: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM friendships WHERE low = least($1, $2) AND high = greatest($1, $2) AND waiting_for IS NULL)";
    Ok(sqlx::query_scalar(sql).bind(a).bind(b).fetch_one(pool).await?)
}

/// Nobody else changes a friendship of these two until the transaction ends. Ticks don't wait for this lock.
async fn lock(pool: &PgPool, a: i64, b: i64) -> Result<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    let sql = "SELECT 1 FROM households WHERE id IN ($1, $2) ORDER BY id FOR NO KEY UPDATE";
    sqlx::query(sql).bind(a).bind(b).execute(&mut *tx).await?;
    Ok(tx)
}

/// Make two locked households friends. False if one of them has no room for another friend.
async fn join(mut tx: Transaction<'static, Postgres>, a: i64, b: i64) -> Result<bool> {
    let sql = "SELECT max(n) FROM (SELECT count(*) AS n FROM unnest(ARRAY[$1, $2]) AS h (id)
                   JOIN friendships f ON (f.low = h.id OR f.high = h.id) AND f.waiting_for IS NULL
                       AND (f.low, f.high) <> (least($1, $2), greatest($1, $2))
                   GROUP BY h.id) AS counts";
    let most: Option<i64> = sqlx::query_scalar(sql).bind(a).bind(b).fetch_one(&mut *tx).await?;
    if most.unwrap_or(0) >= FRIENDS {
        return Ok(false);
    }
    let sql = "INSERT INTO friendships (low, high) VALUES (least($1, $2), greatest($1, $2))
               ON CONFLICT (low, high) DO UPDATE SET waiting_for = NULL";
    sqlx::query(sql).bind(a).bind(b).execute(&mut *tx).await?;
    // Nothing left to ask.
    let sql = "UPDATE households SET friend_offer = NULL WHERE (id = $1 AND friend_offer = $2) OR (id = $2 AND friend_offer = $1)";
    sqlx::query(sql).bind(a).bind(b).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}

/// Be friends with `other`, whose link this is. False if one of the two has no room, None if the link just stopped working.
pub async fn accept_link(pool: &PgPool, me: i64, other: i64, key: &str) -> Result<Option<bool>> {
    let mut tx = lock(pool, me, other).await?;
    let sql = "SELECT friend_key = $2 FROM households WHERE id = $1";
    let works: bool = sqlx::query_scalar(sql).bind(other).bind(key).fetch_one(&mut *tx).await?;
    if works { join(tx, me, other).await.map(Some) } else { Ok(None) }
}

/// Ask the household that shared the start link, or never do. False, with nothing changed, if too many are waiting there already.
pub async fn answer_offer(pool: &PgPool, me: i64, yes: bool) -> Result<bool> {
    let sql = "SELECT friend_offer FROM households WHERE id = $1";
    let Some(other) = sqlx::query_scalar::<_, Option<i64>>(sql).bind(me).fetch_one(pool).await? else { return Ok(true) };
    let mut tx = lock(pool, me, other).await?;
    let asked = "UPDATE households SET friend_offer = NULL WHERE id = $1 AND friend_offer IS NOT NULL";
    let open = sqlx::query(asked).bind(me).execute(&mut *tx).await?.rows_affected() == 1;
    if open && yes {
        let sql = "SELECT count(*) FROM friendships WHERE waiting_for = $1 AND (low = $1 OR high = $1)";
        if sqlx::query_scalar::<_, i64>(sql).bind(other).fetch_one(&mut *tx).await? >= REQUESTS {
            return Ok(false);
        }
        let sql = "INSERT INTO friendships (low, high, waiting_for) VALUES (least($1, $2), greatest($1, $2), $2) ON CONFLICT DO NOTHING";
        sqlx::query(sql).bind(me).bind(other).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Say yes or no to someone who asked. Does nothing if they don't ask any more. False if one of the two has no room.
pub async fn answer_request(pool: &PgPool, me: i64, id: &str, yes: bool) -> Result<bool> {
    let sql = "SELECT low + high - $1 FROM friendships WHERE id = $2 AND waiting_for = $1";
    let Some(other) = sqlx::query_scalar::<_, i64>(sql).bind(me).bind(id).fetch_optional(pool).await? else { return Ok(true) };
    let mut tx = lock(pool, me, other).await?;
    if yes {
        // Someone else at home may have said no meanwhile.
        let open = sqlx::query(sql).bind(me).bind(id).fetch_optional(&mut *tx).await?.is_some();
        return if open { join(tx, me, other).await } else { Ok(true) };
    }
    sqlx::query("DELETE FROM friendships WHERE id = $1 AND waiting_for = $2").bind(id).bind(me).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}

/// End a friendship. My friend link changes too, because the other household may still have the old one.
pub async fn end(pool: &PgPool, me: i64, id: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE households SET friend_key = DEFAULT WHERE id = $1").bind(me).execute(&mut *tx).await?;
    let sql = "DELETE FROM friendships WHERE id = $1 AND (low = $2 OR high = $2) AND waiting_for IS NULL";
    sqlx::query(sql).bind(id).bind(me).execute(&mut *tx).await?;
    Ok(tx.commit().await?)
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn a_name_from_elsewhere_cannot_disturb_the_line_it_is_in() {
        assert_eq!(shown("Skovvejen 12"), "Skovvejen 12");
        assert_eq!(shown("Å\u{30A}se 👩\u{200D}🚀 ❤\u{FE0F} שלום"), "Å\u{30A}se 👩\u{200D}🚀 ❤\u{FE0F} שלום");
        assert_eq!(shown("\u{202E}emoH\u{2066} a\u{200B}b\u{2028}c\u{E0041}"), "emoH ab c");
        assert_eq!(shown(&format!("Z{}algo", "\u{301}".repeat(20))), "Z\u{301}\u{301}algo");
        for between in ['\u{200B}', '\u{200D}', '\u{FE0F}'] {
            let tower = format!("Z{}", format!("\u{301}\u{301}{between}").repeat(5));
            assert_eq!(shown(&tower).matches('\u{301}').count(), 2, "{between:?}");
        }
    }
}
