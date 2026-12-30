//! Runs the real server binary against a real Postgres. Each test gets its own database.
//! Start one with: docker run -d --name hammi-test-pg -p 55432:5432 -e POSTGRES_PASSWORD=hammi postgres:18

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Timelike, Utc};
use reqwest::StatusCode;
use rusqlite::params;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tempfile::TempDir;
use tokio::process::{Child, Command};

/// A fresh, empty database: (url, pool).
async fn database() -> (String, PgPool) {
    let base = std::env::var("TEST_DATABASE_URL").unwrap_or("postgres://postgres:hammi@localhost:55432/postgres".into());
    let admin = PgPool::connect(&base).await.expect("the test Postgres must be running, see the top of this file");
    let name = format!("hammi_test_{:x}", rand::random::<u64>());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
    let url = format!("{}/{name}", base.rsplit_once('/').unwrap().0);
    let pool = PgPool::connect(&url).await.unwrap();
    (url, pool)
}

/// A time zone where it is around noon now, so pets are awake and pushes are allowed.
fn noon_tz() -> String {
    format!("Etc/GMT{:+}", Utc::now().hour() as i32 - 12)
}

struct Server {
    child: Child,
    base: String,
    log: PathBuf,
    _dir: TempDir,
}

impl Server {
    fn spawn(database_url: &str, env: &[(&str, &str)]) -> Server {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let mut command = Command::new(env!("CARGO_BIN_EXE_hammi-server"));
        command.env_clear();
        if !env.iter().any(|(key, _)| *key == "DATABASE_PATH") {
            command.env("LEGACY_SQLITE_PATH", "");
        }
        let child = command
            .env("DATABASE_URL", database_url)
            .env("PORT", port.to_string())
            .env("HAMMI_PASSCODE", "secret-code")
            .env("HAMMI_TZ", noon_tz())
            .envs(env.iter().copied())
            .stdout(std::fs::File::create(&log).unwrap())
            .stderr(Stdio::from(std::fs::File::options().append(true).open(&log).unwrap()))
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        Server { child, base: format!("http://127.0.0.1:{port}"), log, _dir: dir }
    }

    async fn start(database_url: &str, env: &[(&str, &str)]) -> Server {
        let mut server = Server::spawn(database_url, env);
        for _ in 0..600 {
            if let Ok(res) = reqwest::get(format!("{}/api/health", server.base)).await
                && res.status() == 200
            {
                return server;
            }
            if server.child.try_wait().unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("server didn't start:\n{}", server.log());
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap()
    }

    /// Wait for a server that refuses to start, and return its log.
    async fn refused(mut self) -> String {
        let exit = tokio::time::timeout(Duration::from_secs(20), self.child.wait()).await;
        let log = self.log();
        assert!(!exit.unwrap_or_else(|_| panic!("still running:\n{log}")).unwrap().success(), "{log}");
        assert!(log.contains("nothing was saved") && !log.contains("listening"), "{log}");
        log
    }

    async fn stop(mut self) {
        self.child.kill().await.unwrap();
    }

    async fn post(&self, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let req = reqwest::Client::new().post(format!("{}/api/{path}", self.base)).bearer_auth(token).json(&body);
        let res = req.send().await.unwrap();
        (res.status(), res.json().await.unwrap_or_default())
    }

    async fn get(&self, token: &str, path: &str) -> Value {
        let req = reqwest::Client::new().get(format!("{}/api/{path}", self.base)).bearer_auth(token);
        req.send().await.unwrap().error_for_status().unwrap().json().await.unwrap()
    }

    async fn login(&self, passcode: &str, name: &str) -> String {
        let (status, body) = self.post("", "login", json!({ "passcode": passcode, "name": name })).await;
        assert_eq!(status, 200);
        body["token"].as_str().unwrap().to_string()
    }
}

/// A grown-up, awake pet that is up to date until `last_tick`.
fn adult(last_tick: DateTime<Utc>) -> Value {
    json!({
        "name": "Nibbles", "created_at": "2026-05-01T08:00:00.123456789Z", "egg_found_at": "2026-05-01T09:00:00Z",
        "hatched_at": Utc::now() - chrono::Duration::hours(24 * 20 + 1), "stage": "adult", "form": "fluffy",
        "fullness": 81.30000000000001, "fun": 64.12345678901234, "energy": 90.0, "poops": 1, "poops_due": [],
        "asleep": false, "napping": false, "lights_off": false,
        "care": { "meals": 12, "snacks": 7, "plays": 9, "cleans": 31, "pets": 22 },
        "last_counted_pet": "2026-05-20T10:00:00Z", "last_tick": last_tick, "wish": null, "birthdays": 2,
        "last_local_date": last_tick.date_naive(), "recent_snacks": [], "last_counted_snack": null,
        "cuddle_window": ["2026-05-20T10:00:00Z", 2], "favourite_food": "strawberry", "favourite_known": true,
        "groggy_since": null
    })
}

fn time(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

const SESSIONS: [(&str, &str, &str); 3] = [
    ("token-of-emil", "Emil", "2026-05-01T09:00:00.111222333Z"),
    ("token-of-other-emil", "emil", "2026-05-02T09:00:00Z"),
    ("second-token-of-emil", "Emil", "2026-05-03T09:00:00Z"),
];
const EVENTS: [(&str, &str, &str); 5] = [
    ("2026-05-01T09:00:00.111222333Z", "Emil", "Emil found a little egg 🥚"),
    ("2026-05-01T09:05:00Z", "Hammi", "Hammi hatched!"),
    ("2026-05-20T10:00:00.5Z", "emil", "emil cuddled Nibbles (×3)"),
    // Older than the line before it: order comes from the id, not the time.
    ("2026-05-20T09:59:00Z", "Emil", "Emil found out Nibbles's favourite food is strawberries!"),
    ("2026-05-20T10:01:00Z", "Emil", "Emil gave Nibbles a strawberry (×2)"),
];
const GIFTS: [(&str, &str, &str); 3] =
    [("Emil", "2026-05-02", "acorn"), ("emil", "2026-05-02", "acorn"), ("Emil", "2026-05-03", "crown")];
/// Søren has no session left, only a treasure.
const TREASURES: [(&str, i32, &str, &str); 2] =
    [("acorn", 2, "Emil", "2026-05-02T10:00:00Z"), ("crown", 1, "Søren", "2026-05-03T10:00:00Z")];
const PUSH_SUBS: [(&str, &str, &str, &str); 2] = [
    ("https://push.example/one", "p256dh-one", "auth-one", "2026-05-02T10:00:00Z"),
    ("https://push.example/two", "p256dh-two", "auth-two", "2026-05-03T10:00:00Z"),
];

/// A database as the SQLite version of the server left it: everything but the empty tables is still in the WAL.
fn legacy_sqlite(dir: &Path, pet: &Value, notify: &Value) -> PathBuf {
    let live = dir.join("live.db");
    let db = rusqlite::Connection::open(&live).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE world (id INTEGER PRIMARY KEY CHECK (id = 1), pet TEXT NOT NULL, notify TEXT NOT NULL);
         CREATE TABLE sessions (token TEXT PRIMARY KEY, name TEXT NOT NULL, created_at TEXT NOT NULL);
         CREATE TABLE push_subs (endpoint TEXT PRIMARY KEY, p256dh TEXT NOT NULL, auth TEXT NOT NULL, created_at TEXT NOT NULL);
         CREATE TABLE gifts (player TEXT NOT NULL, day TEXT NOT NULL, item TEXT NOT NULL, PRIMARY KEY (player, day));
         CREATE TABLE treasures (item TEXT PRIMARY KEY, count INTEGER NOT NULL, first_found_by TEXT NOT NULL,
             first_found_at TEXT NOT NULL);
         CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, who TEXT NOT NULL, text TEXT NOT NULL);
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .unwrap();
    db.execute("INSERT INTO world VALUES (1, ?1, ?2)", params![pet.to_string(), notify.to_string()]).unwrap();
    for (token, name, at) in SESSIONS {
        db.execute("INSERT INTO sessions VALUES (?1, ?2, ?3)", params![token, name, time(at)]).unwrap();
    }
    for (at, who, text) in EVENTS {
        db.execute("INSERT INTO events (at, who, text) VALUES (?1, ?2, ?3)", params![time(at), who, text]).unwrap();
    }
    for (player, day, item) in GIFTS {
        db.execute("INSERT INTO gifts VALUES (?1, ?2, ?3)", params![player, day, item]).unwrap();
    }
    for (item, count, by, at) in TREASURES {
        db.execute("INSERT INTO treasures VALUES (?1, ?2, ?3, ?4)", params![item, count, by, time(at)]).unwrap();
    }
    for (endpoint, p256dh, auth, at) in PUSH_SUBS {
        db.execute("INSERT INTO push_subs VALUES (?1, ?2, ?3, ?4)", params![endpoint, p256dh, auth, time(at)]).unwrap();
    }
    // Copied while open, because closing the last connection would empty the WAL.
    let path = dir.join("hammi.db");
    for suffix in ["", "-wal", "-shm"] {
        std::fs::copy(format!("{}{suffix}", live.display()), format!("{}{suffix}", path.display())).unwrap();
    }
    path
}

/// The legacy files' names and contents.
fn snapshot(path: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.to_str().unwrap().starts_with(path.to_str().unwrap()))
        .map(|f| (f.clone(), std::fs::read(f).unwrap()))
        .collect();
    files.sort();
    files
}

/// Postgres keeps microseconds.
fn micros(s: &str) -> DateTime<Utc> {
    DateTime::from_timestamp_micros(time(s).timestamp_micros()).unwrap()
}

#[tokio::test]
async fn imports_everything_from_sqlite_once() {
    let (url, pg) = database().await;
    let dir = tempfile::tempdir().unwrap();
    // A little ahead, so the running server leaves the pet exactly as imported.
    let pet = adult(Utc::now() + chrono::Duration::minutes(4));
    let notify = json!({
        "last_sent": "2026-05-20T08:00:00Z", "last_by_kind": { "hungry": "2026-05-20T08:00:00Z" }, "pending": []
    });
    let path = legacy_sqlite(dir.path(), &pet, &notify);
    let before = snapshot(&path);
    assert_eq!(before.len(), 3);
    let env = [
        ("DATABASE_PATH", path.to_str().unwrap()),
        ("HAMMI_CELEBRATE", "05-21|Happy secret day! 💐"),
        ("HAMMI_TZ", &noon_tz()),
    ];

    // Two servers starting at once still import only once.
    let (server, other) = tokio::join!(Server::start(&url, &env), Server::start(&url, &env));
    assert!(snapshot(&path) == before, "the original files are untouched");

    let (code, tz, special_days): (String, String, Value) =
        sqlx::query_as("SELECT code, tz, special_days FROM households").fetch_one(&pg).await.unwrap();
    assert_eq!((code.as_str(), tz), ("secret-code", noon_tz()));
    assert_eq!(special_days, json!([{ "month": 5, "day": 21, "text": "Happy secret day! 💐" }]));

    let imported: (Value, Value) = sqlx::query_as("SELECT pet, notify FROM pets").fetch_one(&pg).await.unwrap();
    assert_eq!(imported.1, notify);
    // The server adds the fields that are new since then, and changes none of the old ones.
    for (key, value) in pet.as_object().unwrap().iter().filter(|(key, _)| *key != "care") {
        assert_eq!(&imported.0[key], value, "{key}");
    }
    for (key, value) in pet["care"].as_object().unwrap() {
        assert_eq!(&imported.0["care"][key], value, "{key}");
    }
    assert_eq!((&imported.0["secret_form"], &imported.0["fur"]), (&Value::Null, &Value::Null));

    let members: Vec<String> =
        sqlx::query_scalar("SELECT name FROM members ORDER BY name COLLATE \"C\"").fetch_all(&pg).await.unwrap();
    assert_eq!(members, ["Emil", "Søren", "emil"]);

    let events: Vec<(DateTime<Utc>, String, String)> =
        sqlx::query_as("SELECT at, who, text FROM events ORDER BY id").fetch_all(&pg).await.unwrap();
    assert_eq!(events, EVENTS.map(|(at, who, text)| (micros(at), who.into(), text.into())));

    let sessions: Vec<(Vec<u8>, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT token_hash, name, s.created_at FROM sessions s JOIN members m ON m.id = member_id ORDER BY s.created_at",
    )
    .fetch_all(&pg)
    .await
    .unwrap();
    assert_eq!(sessions, SESSIONS.map(|(token, name, at)| (Sha256::digest(token).to_vec(), name.into(), micros(at))));

    let gifts: Vec<(String, NaiveDate, String)> = sqlx::query_as(
        "SELECT name, day, item FROM gifts JOIN members m ON m.id = member_id ORDER BY day, name COLLATE \"C\"",
    )
    .fetch_all(&pg)
    .await
    .unwrap();
    assert_eq!(gifts, GIFTS.map(|(player, day, item)| (player.into(), day.parse().unwrap(), item.into())));

    let treasures: Vec<(String, i32, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT item, count, name, first_found_at FROM treasures JOIN members m ON m.id = first_found_by ORDER BY item",
    )
    .fetch_all(&pg)
    .await
    .unwrap();
    assert_eq!(treasures, TREASURES.map(|(item, count, by, at)| (item.into(), count, by.into(), micros(at))));

    let subs: Vec<(String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT endpoint, p256dh, auth, created_at FROM push_subs WHERE member_id IS NULL ORDER BY endpoint",
    )
    .fetch_all(&pg)
    .await
    .unwrap();
    assert_eq!(subs, PUSH_SUBS.map(|(endpoint, p256dh, auth, at)| (endpoint.into(), p256dh.into(), auth.into(), micros(at))));

    let log = server.log() + &other.log();
    other.stop().await;
    assert_eq!(log.matches("imported the pet").count(), 1);
    assert!(log.contains("3 member(s), 5 event(s), 3 session(s), 3 gift(s), 2 treasure(s), 2 push subscription(s), 1 special day(s)"));
    let wal_bytes = before.iter().find(|(f, _)| f.to_str().unwrap().ends_with("-wal")).unwrap().1.len();
    assert!(log.contains(&format!("last_tick {}, WAL {wal_bytes} bytes", imported.0["last_tick"].as_str().unwrap())));
    for secret in ["secret", "Emil", "emil", "Søren", "Nibbles", "push.example", "token-of"] {
        assert!(!log.contains(secret), "{secret} is in the log:\n{log}");
    }

    // The old tokens still work, and "Emil" and "emil" are still two people.
    for (token, name, _) in SESSIONS {
        assert_eq!(server.get(token, "state").await["favouriteFood"], "strawberry");
        server.post(token, "action", json!({ "type": "lights" })).await;
        server.post(token, "rename", json!({ "name": format!("Pet of {name}") })).await;
    }
    let state = server.get("token-of-emil", "state").await;
    assert_eq!(state["events"][0]["text"], "Emil renamed Pet of emil to Pet of Emil");

    // Starting again leaves it alone, even when the old file is gone.
    server.stop().await;
    std::fs::remove_file(&path).unwrap();
    let server = Server::start(&url, &env).await;
    assert_eq!(server.get("token-of-emil", "state").await["name"], "Pet of Emil");
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM households), (SELECT count(*) FROM pets), (SELECT count(*) FROM sessions)",
    )
    .fetch_one(&pg)
    .await
    .unwrap();
    assert_eq!(counts, (1, 1, 3));
}

#[tokio::test]
async fn a_bad_legacy_file_stops_the_server_and_leaves_postgres_empty() {
    fn break_with(sql: &'static str) -> impl Fn(&Path) {
        // Out of WAL mode, because closing the file removes the WAL.
        move |path| {
            let db = rusqlite::Connection::open(path).unwrap();
            db.execute_batch(sql).unwrap();
            db.execute_batch("PRAGMA journal_mode = DELETE").unwrap();
        }
    }
    type Break = Box<dyn Fn(&Path)>;
    let cases: Vec<(&str, &str, Break)> = vec![
        ("missing", "copying", Box::new(|path| std::fs::remove_file(path).unwrap())),
        ("empty", "reading the pet", Box::new(|path| {
            std::fs::write(path, "").unwrap();
            std::fs::remove_file(format!("{}-wal", path.display())).unwrap();
        })),
        ("not a database", "not a database", Box::new(|path| std::fs::write(path, "not a database".repeat(1000)).unwrap())),
        ("damaged page", "integrity check", Box::new(|path| {
            break_with("")(path);
            let mut bytes = std::fs::read(path).unwrap();
            let events_text = bytes.windows(14).position(|w| w == b"Hammi hatched!").unwrap();
            let page = events_text / 4096 * 4096;
            bytes[page..page + 100].fill(0xff);
            std::fs::write(path, bytes).unwrap();
        })),
        ("no pet", "reading the pet", Box::new(break_with("DELETE FROM world"))),
        ("unreadable pet", "parsing the pet", Box::new(break_with("UPDATE world SET pet = '{}'"))),
        ("unreadable last event", "SELECT at, who, text", Box::new(break_with("UPDATE events SET at = 'yesterday' WHERE id = 5"))),
        ("missing WAL", "-wal is missing", Box::new(|path| std::fs::remove_file(format!("{}-wal", path.display())).unwrap())),
        // Read fine, but refused by Postgres after most rows are in.
        ("impossible subscription", "invalid byte sequence", Box::new(break_with("UPDATE push_subs SET auth = char(0)"))),
    ];
    for (case, error, break_it) in cases {
        let (url, pg) = database().await;
        let dir = tempfile::tempdir().unwrap();
        let path = legacy_sqlite(dir.path(), &adult(Utc::now()), &serde_json::from_str(NO_NOTIFY).unwrap());
        break_it(&path);
        let before = snapshot(&path);

        let log = Server::spawn(&url, &[("LEGACY_SQLITE_PATH", path.to_str().unwrap())]).refused().await;
        assert!(log.contains(error), "{case}:\n{log}");
        assert!(snapshot(&path) == before, "{case}: the original files are untouched");
        for table in ["households", "members", "sessions", "pets", "events", "gifts", "treasures", "push_subs"] {
            let sql = sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}"));
            let count: i64 = sqlx::query_scalar(sql).fetch_one(&pg).await.unwrap();
            assert_eq!(count, 0, "{case}: {table}");
        }
    }
}

const NO_NOTIFY: &str = r#"{ "last_sent": null, "last_by_kind": {}, "pending": [] }"#;

async fn pets(pg: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pets").fetch_one(pg).await.unwrap()
}

#[tokio::test]
async fn a_stale_pet_is_only_imported_with_its_exact_last_tick() {
    let dir = tempfile::tempdir().unwrap();
    let pet = adult(Utc::now() - chrono::Duration::minutes(61));
    let last_tick = pet["last_tick"].as_str().unwrap();
    let path = legacy_sqlite(dir.path(), &pet, &serde_json::from_str(NO_NOTIFY).unwrap());
    let path = ("DATABASE_PATH", path.to_str().unwrap());

    let (url, pg) = database().await;
    let log = Server::spawn(&url, &[path]).refused().await;
    assert!(log.contains(&format!("LEGACY_ALLOW_STALE={last_tick}")), "{log}");
    let other = (Utc::now() - chrono::Duration::minutes(62)).to_rfc3339();
    Server::spawn(&url, &[path, ("LEGACY_ALLOW_STALE", &other)]).refused().await;
    assert_eq!(pets(&pg).await, 0);
    Server::start(&url, &[path, ("LEGACY_ALLOW_STALE", last_tick)]).await.stop().await;
    assert_eq!(pets(&pg).await, 1);

    // After that release, the same file and an empty Postgres.
    let (url, pg) = database().await;
    Server::spawn(&url, &[path]).refused().await;
    assert_eq!(pets(&pg).await, 0);

    let dir = tempfile::tempdir().unwrap();
    let pet = adult(Utc::now() + chrono::Duration::hours(1));
    let path = legacy_sqlite(dir.path(), &pet, &serde_json::from_str(NO_NOTIFY).unwrap());
    let log = Server::spawn(&url, &[("DATABASE_PATH", path.to_str().unwrap())]).refused().await;
    assert!(log.contains("not its latest state"), "a pet from the future:\n{log}");
}

#[tokio::test]
async fn a_damaged_wal_does_not_bring_back_an_older_pet() {
    let dir = tempfile::tempdir().unwrap();
    // Three hours old in the main file, current in the WAL.
    let old = adult(Utc::now() - chrono::Duration::hours(3));
    let path = legacy_sqlite(dir.path(), &old, &serde_json::from_str(NO_NOTIFY).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    db.execute("UPDATE world SET pet = ?1", [adult(Utc::now()).to_string()]).unwrap();

    type Damage = fn(&mut Vec<u8>);
    let cases: [(&str, Damage); 4] = [
        ("intact", |_| {}),
        ("truncated", |wal| wal.truncate(wal.len() - 1)),
        ("empty", |wal| wal.clear()),
        ("bit flipped", |wal| *wal.last_mut().unwrap() ^= 1),
    ];
    for (case, damage) in cases {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("hammi.db");
        std::fs::copy(&path, &copy).unwrap();
        let mut wal = std::fs::read(format!("{}-wal", path.display())).unwrap();
        damage(&mut wal);
        std::fs::write(format!("{}-wal", copy.display()), wal).unwrap();

        let (url, pg) = database().await;
        let env = [("DATABASE_PATH", copy.to_str().unwrap())];
        if case == "intact" {
            Server::start(&url, &env).await.stop().await;
            assert_eq!(pets(&pg).await, 1);
        } else {
            let log = Server::spawn(&url, &env).refused().await;
            assert!(log.contains(old["last_tick"].as_str().unwrap()), "{case}:\n{log}");
            assert_eq!(pets(&pg).await, 0, "{case}");
        }
    }
}

#[tokio::test]
async fn a_new_egg_needs_an_explicitly_empty_legacy_path() {
    let (url, pg) = database().await;
    let log = Server::spawn(&url, &[("DATABASE_PATH", "")]).refused().await;
    assert!(log.contains("no old database to import"), "{log}");
    assert_eq!(pets(&pg).await, 0);
    Server::start(&url, &[("DATABASE_PATH", ""), ("LEGACY_SQLITE_PATH", "")]).await;
    assert_eq!(pets(&pg).await, 1);
}

/// A way to Postgres that can lose connections without closing them.
struct Proxy {
    url: String,
    stall: tokio::sync::watch::Sender<()>,
    /// Lost connections that the server has not closed yet.
    lost: Arc<AtomicUsize>,
}

impl Proxy {
    /// Connections are refused until `delay` has passed.
    fn start(database_url: &str, delay: Duration) -> Proxy {
        let (user, rest) = database_url.rsplit_once('@').unwrap();
        let (postgres, name) = rest.split_once('/').unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let proxy = Proxy {
            url: format!("{user}@127.0.0.1:{port}/{name}"),
            stall: tokio::sync::watch::Sender::new(()),
            lost: Arc::default(),
        };
        let (postgres, stall, lost) = (postgres.to_string(), proxy.stall.clone(), proxy.lost.clone());
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
            loop {
                let (mut server, _) = listener.accept().await.unwrap();
                let mut postgres = tokio::net::TcpStream::connect(&postgres).await.unwrap();
                let (mut stalled, lost) = (stall.subscribe(), lost.clone());
                tokio::spawn(async move {
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut server, &mut postgres) => return,
                        _ = stalled.changed() => {}
                    }
                    lost.fetch_add(1, Ordering::SeqCst);
                    let _ = tokio::io::copy(&mut server, &mut tokio::io::sink()).await;
                    lost.fetch_sub(1, Ordering::SeqCst);
                    // Postgres never hears about it.
                    std::future::pending::<()>().await;
                });
            }
        });
        proxy
    }
}

#[tokio::test]
async fn waits_for_postgres_at_startup() {
    let (url, _pg) = database().await;
    // Longer than the five seconds that sqlx itself keeps trying.
    let server = Server::start(&Proxy::start(&url, Duration::from_secs(7)).url, &[]).await;
    assert!(server.log().contains("can't reach Postgres yet"));
}

/// Sessions waiting for a lock.
async fn waiting(pg: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'")
        .fetch_one(pg)
        .await
        .unwrap()
}

/// Until the server's connections that don't wait for a lock have been idle for a while. sqlx pings one twice as it
/// takes it back, the second time without a time limit: lost between the two, it would hang for good.
async fn settled(pg: &PgPool) {
    // One connection for every look, so that the test's other ones count as idle too.
    let mut watch = pg.acquire().await.unwrap();
    let sql = "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid()
        AND (state = 'active' AND wait_event_type IS DISTINCT FROM 'Lock'
            OR state = 'idle' AND state_change > clock_timestamp() - interval '500 milliseconds')";
    while sqlx::query_scalar::<_, i64>(sql).fetch_one(&mut *watch).await.unwrap() > 0 {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Until requests to both of two servers wait for a pet: one of each in Postgres, and the rest behind it in the server.
async fn all_waiting(pg: &PgPool) {
    while waiting(pg).await < 2 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
}

#[tokio::test]
async fn the_ticker_survives_a_lost_connection() {
    let (url, pg) = database().await;
    Server::start(&url, &[]).await.stop().await;
    let stuck = add_household(&pg, "a", &adult(Utc::now())).await;
    let next = add_household(&pg, "b", &adult(Utc::now())).await;
    let last_tick = async |household: i64| -> String {
        let sql = "SELECT pet->>'last_tick' FROM pets WHERE household_id = $1";
        sqlx::query_scalar(sql).bind(household).fetch_one(&pg).await.unwrap()
    };
    let before = (last_tick(stuck).await, last_tick(next).await);

    // Lose the connection while the first tick waits for the pet. Postgres then gives it the lock.
    let proxy = Proxy::start(&url, Duration::ZERO);
    let mut hold = pg.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM pets WHERE household_id = $1 FOR UPDATE").bind(stuck).execute(&mut *hold).await.unwrap();
    let server = Server::start(&proxy.url, &[("HAMMI_SPEED", "60")]).await;
    while waiting(&pg).await < 1 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settled(&pg).await;
    proxy.stall.send(()).unwrap();
    while proxy.lost.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    hold.commit().await.unwrap();

    let recovered = async {
        while last_tick(next).await == before.1 || last_tick(stuck).await == before.0 || proxy.lost.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    let recovered = tokio::time::timeout(Duration::from_secs(60), recovered).await;
    assert!(recovered.is_ok(), "{} connections still lost:\n{}", proxy.lost.load(Ordering::SeqCst), server.log());
    assert!(server.log().contains(&format!("tick timed out for household {stuck}")), "{}", server.log());
}

/// Takes a minute: the server ticks at its real pace.
#[tokio::test]
async fn many_lost_connections_do_not_hold_up_the_ticker() {
    let (url, pg) = database().await;
    Server::start(&url, &[]).await.stop().await;
    let household = add_household(&pg, "a", &adult(Utc::now())).await;
    let last_tick = async || -> String {
        let sql = "SELECT pet->>'last_tick' FROM pets WHERE household_id = $1";
        sqlx::query_scalar(sql).bind(household).fetch_one(&pg).await.unwrap()
    };
    let added = last_tick().await;

    let proxy = Proxy::start(&url, Duration::ZERO);
    let server = Server::start(&proxy.url, &[]).await;
    // Requests at the same moment, so that the server has many connections.
    let mut all = tokio::task::JoinSet::new();
    for _ in 0..50 {
        all.spawn(reqwest::get(format!("{}/api/health", server.base)));
    }
    all.join_all().await;
    while last_tick().await == added {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settled(&pg).await;
    let before = last_tick().await;
    proxy.stall.send(()).unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let lost = proxy.lost.load(Ordering::SeqCst);
    assert!(lost >= 5, "only {lost} connections");

    // The next tick or the one after. One dead connection a tick would take five minutes or more.
    let ticked = async {
        while last_tick().await == before {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    let since = std::time::Instant::now();
    let ticked = tokio::time::timeout(Duration::from_secs(130), ticked).await;
    assert!(ticked.is_ok(), "{}", server.log());
    println!("{lost} connections lost, ticked again after {:?}", since.elapsed());
}

#[tokio::test]
async fn control_characters_are_a_bad_request() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    add_household(&pg, "a", &adult(Utc::now())).await;
    let token = server.login("a", "Emil").await;
    for bad in ["a\0b", "a\nb"] {
        assert_eq!(server.post("", "login", json!({ "passcode": bad, "name": "Emil" })).await.0, 400);
        assert_eq!(server.post("", "login", json!({ "passcode": "a", "name": bad })).await.0, 400);
        assert_eq!(server.post(&token, "rename", json!({ "name": bad })).await.0, 400);
    }
    for unseen in ["\u{200B}", "\u{2800} \u{3164}", "\u{2067}\u{2069}", "\u{FE0F}\u{E0020}"] {
        assert_eq!(server.post(&token, "rename", json!({ "name": unseen })).await.0, 400, "{unseen:?}");
    }
    assert_eq!(server.post(&token, "rename", json!({ "name": "👩\u{200D}🚀 Bo" })).await.0, 200);
    // Postgres can't store NUL, so it must not get that far.
    for (p256dh, auth) in [("p\0", "a"), ("p", "a\0")] {
        let sub = json!({ "endpoint": "https://fcm.googleapis.com/a", "keys": { "p256dh": p256dh, "auth": auth } });
        assert_eq!(server.post(&token, "push/subscribe", sub).await.0, 400);
    }
    assert_eq!(server.post(&token, "push/unsubscribe", json!({ "endpoint": "a\0b" })).await.0, 400);
}

/// How long the app's most frequent requests take, see scripts/bench.sh.
#[tokio::test]
#[ignore = "a benchmark, see scripts/bench.sh"]
async fn bench_requests() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let home = add_household(&pg, "a", &adult(Utc::now())).await;
    let token = server.login("a", "Emil").await;
    sqlx::query(
        "INSERT INTO events (household_id, pet_id, at, who, text)
         SELECT $1, id, now(), 'Emil', 'Emil gave Nibbles a strawberry ' || n FROM pets, generate_series(1, 199) n WHERE household_id = $1",
    )
    .bind(home)
    .execute(&pg)
    .await
    .unwrap();
    let client = reqwest::Client::new();
    for (name, path, body) in [("GET /api/state", "state", None), ("POST /api/action", "action", Some(json!({ "type": "lights" })))] {
        let mut times = Vec::new();
        for _ in 0..1_100 {
            let url = format!("{}/api/{path}", server.base);
            let request = match &body {
                Some(body) => client.post(url).json(body),
                None => client.get(url),
            };
            let began = std::time::Instant::now();
            request.bearer_auth(&token).send().await.unwrap().error_for_status().unwrap().bytes().await.unwrap();
            times.push(began.elapsed());
        }
        // The first ones warm up.
        times.drain(..100);
        times.sort();
        println!("{name}: median {:?}, p95 {:?}", times[times.len() / 2], times[times.len() * 95 / 100]);
    }
}

/// Seeded random requests. `FUZZ_CASES` multiplies how many and `FUZZ_SEED` picks other ones.
#[tokio::test]
async fn random_requests_never_break_the_server() {
    use rand::{rngs::StdRng, RngExt, SeedableRng};
    let env = |key, default| std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (times, seed): (u64, u64) = (env("FUZZ_CASES", 1), env("FUZZ_SEED", 1));
    let mut rng = StdRng::seed_from_u64(seed);
    let (url, pg) = database().await;
    let server = Server::start(&url, &[("PUSH_HOSTS", "push.example")]).await;
    let mut pet = adult(Utc::now());
    pet["care"]["meals"] = json!(1);
    let home = add_household(&pg, "a", &pet).await;
    let friend = add_household(&pg, "b", &adult(Utc::now())).await;
    let token = server.login("a", "Emil").await;
    let keys: (String, String) =
        sqlx::query_as("SELECT start_key, friend_key FROM households WHERE id = $1").bind(friend).fetch_one(&pg).await.unwrap();

    // Each route with the fields it reads.
    let routes: &[(&str, &[&str])] = &[
        ("code", &["code"]),
        ("login", &["passcode", "name"]),
        ("start", &["key", "token", "household", "name", "egg", "tz"]),
        ("start/check", &["key"]),
        ("household", &["name"]),
        ("action", &["type", "won", "game", "food", "pet"]),
        ("rename", &["name", "pet"]),
        ("gift", &["pet", "known"]),
        ("present", &[]),
        ("hug", &["pet", "housemate"]),
        ("egg", &["pet", "name", "stays", "housemate"]),
        ("egg/start", &["pet", "name", "stays", "housemate"]),
        ("housemate", &["pet", "insteadOf"]),
        ("meadow/1/cuddle", &[]),
        ("decorate", &["item", "at"]),
        ("friends", &["key"]),
        ("friends/check", &["key"]),
        ("friends/ask", &["yes"]),
        ("friends/answer", &["id", "yes"]),
        ("friends/end", &["id"]),
        ("push/subscribe", &["endpoint", "keys"]),
        ("push/unsubscribe", &["endpoint"]),
    ];
    let client = reqwest::Client::new();
    for case in 0..1_000 * times {
        let text = |rng: &mut StdRng| -> String {
            const PIECES: &[&str] = &["a", "Z", " ", "\0", "\n", "-", "'", "\"", "%", "\\", "é", "\u{301}", "\u{200b}", "\u{202e}", "🐹"];
            (0..rng.random_range(0..40)).map(|_| PIECES[rng.random_range(0..PIECES.len())]).collect()
        };
        // Mostly what the field takes, so that requests get past the first check.
        let value = |rng: &mut StdRng, field: &str| -> Value {
            if rng.random_bool(0.3) {
                let odd = [json!(null), json!(true), json!(-1), json!(0), json!(u64::MAX), json!(1.5), json!([1, 2]), json!({}), json!(text(rng))];
                return odd[rng.random_range(0..odd.len())].clone();
            }
            let pick = |rng: &mut StdRng, from: &[&str]| json!(from[rng.random_range(0..from.len())]);
            match field {
                "pet" | "housemate" | "insteadOf" => json!(rng.random_range(0..6)),
                "won" | "known" => json!(rng.random_range(0..300)),
                "yes" | "stays" => json!(rng.random_bool(0.5)),
                "at" => json!([rng.random_range(-2..1002), rng.random_range(-2..40_000)]),
                "type" => pick(rng, &["meal", "snack", "play", "clean", "pet", "lights"]),
                "game" => pick(rng, &["leftright", "catch", "jump"]),
                "food" => pick(rng, &["seeds", "carrot", "corn", "sunflower", "strawberry", "peanut"]),
                "tz" => pick(rng, &["Europe/Copenhagen", "America/Havana", "nowhere"]),
                "item" => pick(rng, &["acorn", "crown", "nest"]),
                "passcode" | "code" => pick(rng, &["a", "b", "ABCD-2345"]),
                "key" => pick(rng, &[&keys.0, &keys.1, "x"]),
                "token" => json!(hex::encode(rng.random::<[u8; 32]>())),
                "endpoint" => json!(format!("https://push.example/{}", pick(rng, &["a", "b"]).as_str().unwrap())),
                "keys" => json!({ "p256dh": text(rng), "auth": text(rng) }),
                _ => json!(text(rng)),
            }
        };
        let (path, fields) = routes[rng.random_range(0..routes.len())];
        let mut body = serde_json::Map::new();
        for field in fields {
            if rng.random_bool(0.9) {
                body.insert(field.to_string(), value(&mut rng, field));
            }
        }
        let mut body = Value::Object(body).to_string();
        if rng.random_bool(0.05) {
            body.truncate(body.floor_char_boundary(rng.random_range(0..=body.len())));
        }
        let req = client.post(format!("{}/api/{path}", server.base)).bearer_auth(&token).header("content-type", "application/json");
        let status = req.body(body.clone()).send().await.unwrap().status();
        assert!(status.as_u16() < 500, "case {case} of seed {seed}: {path} {body} gave {status}\n{}", server.log());
        if case % 100 == 0 {
            // Back to a grown-up, so that there is an egg to take now and then.
            set_pet(&pg, home, json!({ "stage": "adult" })).await;
            assert!(server.get(&token, "state").await["mood"].is_string());
        }
    }
    let log = server.log();
    assert!(!log.contains("panicked") && !log.contains("ERROR"), "{log}");
}

/// Add a household with an adult pet.
async fn add_household(pg: &PgPool, code: &str, pet: &Value) -> i64 {
    let id = sqlx::query_scalar(
        "INSERT INTO households (name, code, tz, special_days) VALUES ('Home', $1, $2, '[]') RETURNING id",
    )
    .bind(code)
    .bind(noon_tz())
    .fetch_one(pg)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO pets (household_id, pet, notify, created_at)
         VALUES ($1, $2, '{\"last_sent\": null, \"last_by_kind\": {}, \"pending\": []}', now())",
    )
    .bind(id)
    .bind(pet)
    .execute(pg)
    .await
    .unwrap();
    id
}

#[tokio::test]
async fn households_cannot_see_or_change_each_other() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    add_household(&pg, "a", &adult(Utc::now())).await;
    add_household(&pg, "b", &adult(Utc::now())).await;
    // The same name in both.
    let (a, b) = (server.login("a", "Emil").await, server.login("b", "Emil").await);
    let sub = |auth: &str| json!({ "endpoint": "https://fcm.googleapis.com/a", "keys": { "p256dh": "p", "auth": auth } });
    let sub_owner = async || -> (String, String) {
        sqlx::query_as("SELECT code, auth FROM push_subs JOIN households h ON h.id = household_id").fetch_one(&pg).await.unwrap()
    };

    server.post(&a, "rename", json!({ "name": "Ada" })).await;
    server.post(&a, "action", json!({ "type": "clean" })).await;
    assert_eq!(server.post(&a, "gift", json!({})).await.0, 200);
    server.post(&a, "push/subscribe", sub("a")).await;

    let state = server.get(&b, "state").await;
    assert_eq!((&state["name"], &state["poops"], &state["events"]), (&json!("Nibbles"), &json!(1), &json!([])));
    assert_eq!(state["giftAvailable"], true);
    assert_eq!(server.get(&b, "treasures").await["items"], json!([]));

    server.login("a", "Ada").await;
    server.post(&a, "household", json!({ "name": "Ada's house" })).await;
    let home = async |token: &str| server.get(token, "household").await;
    let start_key = async |code: &str| -> String {
        sqlx::query_scalar("SELECT start_key FROM households WHERE code = $1").bind(code).fetch_one(&pg).await.unwrap()
    };
    assert_eq!(home(&a).await, json!({ "name": "Ada's house", "code": "a", "startKey": start_key("a").await }));
    assert_eq!(home(&b).await, json!({ "name": "Home", "code": "b", "startKey": start_key("b").await }));
    let members = async |code: &str| server.post("", "code", json!({ "code": code })).await.1["members"].clone();
    assert_eq!((members("a").await, members("b").await), (json!(["Emil", "Ada"]), json!(["Emil"])));
    assert_eq!(server.post("nonsense", "household", json!({ "name": "Mine" })).await.0, 401);
    let (status, body) = server.post("", "code", json!({ "code": "c" })).await;
    assert_eq!((status, body), (StatusCode::UNAUTHORIZED, Value::Null), "nothing about any household without a code");
    server.post(&b, "push/unsubscribe", json!({ "endpoint": "https://fcm.googleapis.com/a" })).await;
    assert_eq!(sub_owner().await, ("a".into(), "a".into()), "b can't remove a's subscription");

    let before = (server.get(&a, "state").await["events"].clone(), server.get(&a, "treasures").await);
    server.post(&b, "rename", json!({ "name": "Bo" })).await;
    server.post(&b, "action", json!({ "type": "pet" })).await;
    assert_eq!(server.post(&b, "gift", json!({})).await.0, 200);
    let state = server.get(&a, "state").await;
    assert_eq!((&state["name"], &state["giftAvailable"]), (&json!("Ada"), &json!(false)));
    assert_eq!((state["events"].clone(), server.get(&a, "treasures").await), before);

    // The device itself logging in to another household does move it.
    server.post(&b, "push/subscribe", sub("b")).await;
    assert_eq!(sub_owner().await, ("b".into(), "b".into()));
}

#[tokio::test]
async fn concurrent_actions_on_two_servers_all_count() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let household = add_household(&pg, "a", &adult(Utc::now())).await;
    let token = servers[0].login("a", "Emil").await;

    let mut requests = tokio::task::JoinSet::new();
    // Eight games is as many as Hammi has energy for.
    for i in 0..48 {
        let (path, body) =
            if i < 8 { ("action", json!({ "type": "play" })) } else { ("rename", json!({ "name": format!("Name {i}") })) };
        let req = reqwest::Client::new().post(format!("{}/api/{path}", servers[i % 2].base)).bearer_auth(&token).json(&body);
        requests.spawn(async move { req.send().await.unwrap().status() });
    }
    assert!(requests.join_all().await.iter().all(|status| *status == 200));

    let pet: Value = sqlx::query_scalar("SELECT pet FROM pets WHERE household_id = $1").bind(household).fetch_one(&pg).await.unwrap();
    assert_eq!(pet["care"]["plays"], 9 + 8);
    let lines: Vec<String> = sqlx::query_scalar("SELECT text FROM events WHERE household_id = $1 AND text LIKE '% renamed %' ORDER BY id")
        .bind(household)
        .fetch_all(&pg)
        .await
        .unwrap();
    assert_eq!(lines.len(), 40);
    // Every rename saw the one before it.
    let mut name = "Nibbles".to_string();
    for line in lines {
        let (old, new) = line.strip_prefix("Emil renamed ").unwrap().split_once(" to ").unwrap();
        assert_eq!(old, name);
        name = new.to_string();
    }
    assert_eq!(pet["name"], name);

    let (one, two) = tokio::join!(servers[0].post(&token, "gift", json!({})), servers[1].post(&token, "gift", json!({})));
    let mut statuses = [one.0.as_u16(), two.0.as_u16()];
    statuses.sort();
    assert_eq!(statuses, [200, 409], "one gift a day");
}

/// The transaction that last wrote the pet, and how many diary lines there are.
async fn written(pg: &PgPool, household: i64) -> (String, i64) {
    let sql = "SELECT xmin::text, (SELECT count(*) FROM events) FROM pets WHERE household_id = $1 AND moved_to_meadow_at IS NULL";
    sqlx::query_as(sql).bind(household).fetch_one(pg).await.unwrap()
}

#[tokio::test]
async fn looking_writes_nothing_and_waits_for_nobody() {
    let (url, pg) = database().await;
    // From here on the ticker stays away for a minute.
    let server = Server::start(&url, &[]).await;
    let (homes, [emil, _]) = two_homes(&server, &pg).await;
    make_friends(&pg, homes[0], homes[1]).await;
    let stella = add_elder(&pg, homes[0], "Stella").await;
    assert_eq!(server.post(&emil, "housemate", json!({ "pet": stella, "insteadOf": null })).await.0, 200);
    let_visit(&pg, homes).await;
    // Neither the pet nor who lives there with it.
    let rows = async || -> Vec<String> {
        sqlx::query_scalar("SELECT id || ' ' || xmin::text FROM pets ORDER BY id").fetch_all(&pg).await.unwrap()
    };
    let before = (written(&pg, homes[0]).await, rows().await);
    for _ in 0..100 {
        let state = server.get(&emil, "state").await;
        assert_eq!((&state["visitor"]["name"], &state["housemate"]["name"]), (&json!("Pip"), &json!("Stella")));
    }
    assert_eq!((written(&pg, homes[0]).await, rows().await), before);

    // Time passes all the same, also while someone else holds the pet.
    let mut hold = pg.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM pets FOR UPDATE").execute(&mut *hold).await.unwrap();
    let look = async || {
        let state = tokio::time::timeout(Duration::from_secs(2), server.get(&emil, "state")).await.expect("a look waits for a lock");
        (time(state["serverTime"].as_str().unwrap()), state["ageDays"].as_f64().unwrap())
    };
    let first = look().await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let second = look().await;
    assert!(second.0 > first.0 && second.1 > first.1, "{first:?} {second:?}");
}

/// Two people look all the time, each at another server, while something is about to happen.
#[tokio::test]
async fn a_look_at_the_moment_something_happens_shows_what_is_stored_once() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let started = std::time::Instant::now();
    let ago = |at: DateTime<Utc>, minutes: i64| at - chrono::Duration::minutes(minutes);
    type Moment = fn(DateTime<Utc>, &dyn Fn(DateTime<Utc>, i64) -> DateTime<Utc>) -> Value;
    let moments: [(&str, Moment); 4] = [
        ("% hatched!", |at, ago| json!({ "stage": "egg", "hatched_at": null, "form": null, "egg_found_at": ago(at, 5) })),
        ("% grew up into a %", |at, ago| json!({ "stage": "kid", "hatched_at": ago(at, 96 * 60), "form": null, "birthdays": 0 })),
        ("% fell asleep", |at, ago| json!({ "energy": 5.0, "groggy_since": ago(at, 10) })),
        // Asleep it gets 15 an hour.
        ("% woke up", |_, _| json!({ "asleep": true, "napping": true, "energy": 100.0 - 15.0 * 2.0 / 3600.0 })),
    ];
    for (line, moment) in moments {
        let household = add_household(&pg, line, &adult(Utc::now())).await;
        let tokens = [servers[0].login(line, "Emil").await, servers[1].login(line, "Maja").await];
        let now = Utc::now();
        let mut fields = moment(now + chrono::Duration::seconds(2), &ago);
        fields["last_tick"] = json!(now);
        set_pet(&pg, household, fields).await;
        let before = written(&pg, household).await;

        let seen = |state: &Value| ["stage", "form", "asleep"].map(|field| state[field].clone());
        let old = seen(&active_pet(&pg, household).await.1);
        let mut looks = 0;
        loop {
            let (one, two) = tokio::join!(servers[0].get(&tokens[0], "state"), servers[1].get(&tokens[1], "state"));
            let stored = seen(&active_pet(&pg, household).await.1);
            for state in [&one, &two] {
                assert!(seen(state) == old || seen(state) == stored, "{line}: {state} is not what is stored");
            }
            if seen(&one) != old && seen(&two) != old {
                break;
            }
            looks += 1;
            assert!(started.elapsed() < Duration::from_secs(50), "{line}: only the ticker noticed");
        }
        assert!(looks > 0, "{line}: too late to see it before");
        assert_ne!(written(&pg, household).await, before);
        assert_eq!(diary(&pg, household, line).await.len(), 1, "{line}");
    }
}

#[tokio::test]
async fn two_servers_push_once_and_a_broken_pet_stops_nobody_else() {
    let (url, pg) = database().await;
    Server::start(&url, &[]).await.stop().await;
    // Household 1's pet can't be loaded; it comes first in every tick.
    sqlx::query("UPDATE pets SET pet = '{}'").execute(&pg).await.unwrap();
    let mut pet = adult(Utc::now());
    pet["fullness"] = json!(10.0);
    let household = add_household(&pg, "a", &pet).await;

    let pushes = Arc::new(AtomicUsize::new(0));
    let counter = pushes.clone();
    let push_service = axum::Router::new().fallback(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        async { StatusCode::CREATED }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/device", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, push_service).await });
    // The example keys from RFC 8291.
    sqlx::query("INSERT INTO push_subs (endpoint, household_id, p256dh, auth) VALUES ($1, $2, $3, $4)")
        .bind(endpoint)
        .bind(household)
        .bind("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4")
        .bind("BTBZMqHH6r4Tts7J_aSIgg")
        .execute(&pg)
        .await
        .unwrap();
    let vapid = std::process::Command::new(env!("CARGO_BIN_EXE_hammi-server")).arg("gen-vapid").output().unwrap();
    let vapid = String::from_utf8(vapid.stdout).unwrap();
    let env: Vec<(&str, &str)> = vapid.lines().map(|l| l.split_once('=').unwrap()).collect();

    // Hold the pet until both servers' first tick is waiting for it.
    let mut hold = pg.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM pets WHERE household_id = $1 FOR UPDATE").bind(household).execute(&mut *hold).await.unwrap();
    let servers = [Server::start(&url, &env).await, Server::start(&url, &env).await];
    while waiting(&pg).await < 2 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    hold.commit().await.unwrap();

    while pushes.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(pushes.load(Ordering::SeqCst), 1);
    for server in &servers {
        assert!(server.log().contains("tick failed for household 1"));
    }
}

#[tokio::test]
async fn the_sitter_stays_until_someone_does_something() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let days_ago = |days| Utc::now() - chrono::Duration::days(days);
    let mut pet = adult(days_ago(3));
    pet["tended_at"] = json!(days_ago(3));
    let household = add_household(&pg, "a", &pet).await;
    let token = server.login("a", "Emil").await;

    let state = server.get(&token, "state").await;
    assert_eq!((&state["sitter"], &state["fullness"], &state["mood"]), (&json!("Granny Hazel"), &json!(90), &json!("happy")));
    assert_eq!(server.get(&token, "state").await["ageDays"], state["ageDays"], "looking doesn't send her home");
    assert_eq!(diary(&pg, household, "Granny Hazel came%").await.len(), 1);

    let (status, state) = server.post(&token, "back", json!(null)).await;
    assert_eq!((status, &state["sitter"], &state["fullness"]), (StatusCode::OK, &json!(null), &json!(90)));
    assert_eq!(server.post(&token, "back", json!(null)).await.0, 200);
    assert_eq!(diary(&pg, household, "Emil is back%").await.len(), 1, "she goes home once");

    set_pet(&pg, household, json!({ "sitter_since": days_ago(1) })).await;
    let id = active_pet(&pg, household).await.0;
    let (_, res) = server.post(&token, "action", json!({ "type": "meal", "pet": id })).await;
    assert_eq!((&res["reaction"], &res["state"]["sitter"]), (&json!("yum"), &json!(null)), "any care does it too");
}

#[tokio::test]
async fn the_sitter_comes_when_someone_asks() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let household = add_household(&pg, "a", &adult(Utc::now())).await;
    let token = server.login("a", "Emil").await;
    // A push that waits for the morning is old news after a break.
    let waiting = json!({ "last_sent": null, "last_by_kind": {}, "pending": [{ "title": "Nibbles", "body": "old" }] });
    sqlx::query("UPDATE pets SET notify = $1 WHERE household_id = $2").bind(&waiting).bind(household).execute(&pg).await.unwrap();

    for _ in 0..2 {
        let (status, state) = server.post(&token, "sitter", json!(null)).await;
        assert_eq!((status, &state["sitter"], &state["fullness"]), (StatusCode::OK, &json!("Granny Hazel"), &json!(90)));
    }
    assert_eq!(diary(&pg, household, "Emil asked Granny Hazel%").await.len(), 1, "she comes once");
    assert_eq!(active_pet(&pg, household).await.2["pending"], json!([]));

    let (_, state) = server.post(&token, "back", json!(null)).await;
    assert_eq!(state["sitter"], json!(null));

    set_pet(&pg, household, json!({ "stage": "egg", "hatched_at": null, "egg_found_at": Utc::now() })).await;
    assert_eq!(server.post(&token, "sitter", json!(null)).await.0, StatusCode::CONFLICT, "an egg needs nobody");
}

/// The pet that lives in production when the Meadow ships.
fn live_pet() -> Value {
    let mut pet = adult(Utc::now() - chrono::Duration::minutes(3));
    pet["hatched_at"] = json!(Utc::now() - chrono::Duration::hours(24 * 71 + 1));
    pet["form"] = json!("chonky");
    pet["birthdays"] = json!(10);
    pet
}

async fn active_pet(pg: &PgPool, household: i64) -> (i64, Value, Value) {
    let sql = "SELECT id, pet, notify FROM pets WHERE household_id = $1 AND moved_to_meadow_at IS NULL";
    sqlx::query_as(sql).bind(household).fetch_one(pg).await.unwrap()
}

#[tokio::test]
async fn the_live_pet_is_offered_an_egg_quietly_and_moves_with_everything() {
    let (url, pg) = database().await;
    Server::start(&url, &[]).await.stop().await;
    // With a wish already there, which is too old for a push, no new one can come up and send one.
    let mut pet = live_pet();
    pet["wish"] = json!({ "kind": "snack", "until": Utc::now() + chrono::Duration::minutes(30) });
    let household = add_household(&pg, "a", &pet).await;
    let today = Utc::now().with_timezone(&noon_tz().parse::<chrono_tz::Tz>().unwrap()).format("%m-%d").to_string();
    let (month, day) = today.split_once('-').unwrap();
    let special = json!([{ "month": month.parse::<u32>().unwrap(), "day": day.parse::<u32>().unwrap(), "text": "Hooray!" }]);
    sqlx::query("UPDATE households SET special_days = $1 WHERE id = $2").bind(&special).bind(household).execute(&pg).await.unwrap();
    let id = active_pet(&pg, household).await.0;
    // A full diary, which adding a line to an active pet's would trim.
    sqlx::query("INSERT INTO events (household_id, pet_id, at, who, text) SELECT $1, $2, now(), 'Emil', 'line ' || n FROM generate_series(1, 199) n")
        .bind(household)
        .bind(id)
        .execute(&pg)
        .await
        .unwrap();

    // The first ticks and a visit after the update: no push, no diary line.
    let server = Server::start(&url, &[]).await;
    let token = server.login("a", "Emil").await;
    let state = server.get(&token, "state").await;
    assert_eq!((&state["id"], &state["eggOffered"], &state["name"]), (&json!(id), &json!(true), &json!("Nibbles")));
    let lines = async |pet: i64| -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM events WHERE pet_id = $1").bind(pet).fetch_one(&pg).await.unwrap()
    };
    let (_, before, notify) = active_pet(&pg, household).await;
    assert_eq!((lines(id).await, &notify["pending"], &notify["last_sent"]), (199, &json!([]), &Value::Null));
    // An old version of the app sends no body.
    let gift = reqwest::Client::new().post(format!("{}/api/gift", server.base)).bearer_auth(&token).send().await.unwrap();
    assert_eq!(gift.status(), 200);
    let treasures = server.get(&token, "treasures").await;

    for bad in ["", "   ", "seventeen letters"] {
        assert_eq!(server.post(&token, "egg", json!({ "pet": id, "name": bad })).await.0, 400);
    }
    assert_eq!(server.post(&token, "egg", json!({ "pet": id })).await.0, 422);
    let (status, egg) = server.post(&token, "egg", json!({ "pet": id, "name": " Pip " })).await;
    assert_eq!(status, 200);
    assert_eq!((&egg["name"], &egg["stage"], &egg["eggOffered"]), (&json!("Pip"), &json!("egg"), &json!(false)));
    let hatches: DateTime<Utc> = egg["hatchesAt"].as_str().unwrap().parse().unwrap();
    assert_eq!((hatches - time(egg["serverTime"].as_str().unwrap())).num_minutes(), 5);
    assert_eq!(egg["events"][0]["text"], "Emil found a little egg and named it Pip 🥚");

    // The old pet is as it was, and stays that way.
    let stored = async || -> (Value, Value) {
        sqlx::query_as("SELECT pet, notify FROM pets WHERE id = $1").bind(id).fetch_one(&pg).await.unwrap()
    };
    let frozen = stored().await;
    for key in ["name", "form", "hatched_at", "care", "birthdays", "favourite_food", "created_at"] {
        assert_eq!(frozen.0[key], before[key], "{key}");
    }
    let pets = server.get(&token, "meadow").await["pets"].clone();
    let [pet] = pets.as_array().unwrap().as_slice() else { panic!("{pets}") };
    assert_eq!((&pet["id"], &pet["name"], &pet["form"]), (&json!(id), &json!("Nibbles"), &json!("chonky")));
    assert_eq!((&pet["favouriteFood"], &pet["hatchedAt"]), (&json!("strawberry"), &before["hatched_at"]));
    let kept = lines(id).await;
    for _ in 0..2 {
        assert_eq!(server.post(&token, &format!("meadow/{id}/cuddle"), json!({})).await.0, 200);
    }
    let diary = server.get(&token, &format!("meadow/{id}")).await["events"].clone();
    assert_eq!(diary.as_array().unwrap().len() as i64, kept + 1, "cuddles are merged and nothing is trimmed");
    assert_eq!(diary[0]["text"], "Emil cuddled Nibbles (×2)");
    assert_eq!(diary[1]["text"], "Nibbles is in the Meadow now, and can come home whenever you like 🌼");
    assert_eq!(server.get(&token, "treasures").await, treasures);
    sqlx::query("INSERT INTO events (household_id, pet_id, at, who, text) SELECT $1, $2, now(), 'Emil', 'n ' || n FROM generate_series(1, 600) n")
        .bind(household)
        .bind(id)
        .execute(&pg)
        .await
        .unwrap();
    let diary = server.get(&token, &format!("meadow/{id}")).await["events"].clone();
    assert_eq!((diary.as_array().unwrap().len(), &diary[0]["text"]), (500, &json!("n 600")));
    assert_eq!(lines(id).await, kept + 601, "the answer is capped, the diary isn't");

    // Once hatched, the new pet has no second gift today and doesn't announce the special day again.
    sqlx::query(
        "UPDATE pets SET pet = pet || jsonb_build_object('egg_found_at', now() - interval '6 minutes', 'last_tick', now() - interval '1 minute', 'takes_after', null)
         WHERE household_id = $1 AND moved_to_meadow_at IS NULL",
    )
    .bind(household)
    .execute(&pg)
    .await
    .unwrap();
    let state = server.get(&token, "state").await;
    assert_eq!((&state["stage"], &state["giftAvailable"]), (&json!("baby"), &json!(false)));
    assert_eq!(state["celebration"]["text"], "Hooray!");
    let texts: Vec<&str> = state["events"].as_array().unwrap().iter().map(|e| e["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["Pip hatched!", "Emil found a little egg and named it Pip 🥚"]);

    // Someone who still has today's gift gets it from the new pet, if they say so.
    let maja = server.login("a", "Maja").await;
    for stale in [json!({}), json!({ "pet": id })] {
        assert_eq!(server.post(&maja, "gift", stale).await.0, 409);
    }
    assert_eq!(server.post(&maja, "gift", json!({ "pet": state["id"] })).await.0, 200);
    assert_eq!(stored().await, frozen);
}

#[tokio::test]
async fn an_egg_turns_up_when_a_pet_passes_two_weeks() {
    let (url, pg) = database().await;
    Server::start(&url, &[]).await.stop().await;
    let mut pet = adult(Utc::now() - chrono::Duration::minutes(5));
    pet["hatched_at"] = json!(Utc::now() - chrono::Duration::days(14) - chrono::Duration::minutes(2));
    pet["birthdays"] = json!(1);
    add_household(&pg, "a", &pet).await;
    let server = Server::start(&url, &[]).await;
    let token = server.login("a", "Emil").await;
    let events = async || -> Vec<String> {
        sqlx::query_scalar("SELECT text FROM events WHERE pet_id = (SELECT max(id) FROM pets) ORDER BY id").fetch_all(&pg).await.unwrap()
    };
    assert_eq!(server.get(&token, "state").await["eggOffered"], true);
    assert_eq!(events().await, ["Nibbles is 2 weeks old today! 🎂", "A new egg turned up beside Nibbles 🥚"]);
}

#[tokio::test]
async fn accepting_twice_at_once_gives_one_egg() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let household = add_household(&pg, "a", &live_pet()).await;
    let tokens = [servers[0].login("a", "Emil").await, servers[1].login("a", "Maja").await];
    let id = active_pet(&pg, household).await.0;

    // Everything below waits for the pet's lock at the same time.
    let mut hold = pg.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM pets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *hold).await.unwrap();
    let mut requests = tokio::task::JoinSet::new();
    for i in 0..8 {
        let (path, body) = match i / 2 {
            0 => ("egg", json!({ "pet": id, "name": format!("Pip {i}") })),
            1 => ("action", json!({ "type": "meal", "pet": id })),
            2 => ("rename", json!({ "name": "Late", "pet": id })),
            // An old version of the app doesn't say which pet it means.
            _ => ("action", json!({ "type": "snack" })),
        };
        let req = reqwest::Client::new().post(format!("{}/api/{path}", servers[i % 2].base)).bearer_auth(&tokens[i % 2]).json(&body);
        requests.spawn(async move {
            let res = req.send().await.unwrap();
            (i, res.status().as_u16(), res.text().await.unwrap())
        });
    }
    all_waiting(&pg).await;
    hold.commit().await.unwrap();
    let results = requests.join_all().await;

    let mut accepted: Vec<u16> = results.iter().filter(|(i, ..)| *i < 2).map(|r| r.1).collect();
    accepted.sort();
    assert_eq!(accepted, [200, 409], "{results:?}");
    for (i, status, text) in &results {
        assert!(*status == 200 || (*status == 409 && text.contains("Say hello to Pip")), "{i}: {status} {text}");
    }
    let pets: Vec<(i64, bool, Value)> =
        sqlx::query_as("SELECT id, moved_to_meadow_at IS NULL, pet FROM pets WHERE household_id = $1 ORDER BY id")
            .bind(household)
            .fetch_all(&pg)
            .await
            .unwrap();
    let [(_, false, _), (egg, true, pip)] = pets.as_slice() else { panic!("{pets:?}") };
    assert!(pip["name"].as_str().unwrap().starts_with("Pip"));

    // Late actions for the old pet never reach the new one, not even as an egg, and neither does anything that doesn't say which pet it means.
    for (path, body) in [("action", json!({ "type": "pet", "pet": id })), ("rename", json!({ "name": "Late", "pet": id })), ("egg", json!({ "name": "Late", "pet": id })), ("action", json!({ "type": "pet" })), ("rename", json!({ "name": "Late" }))] {
        assert_eq!(servers[0].post(&tokens[0], path, body).await.0, 409);
    }
    assert_eq!(servers[0].post(&tokens[0], "egg", json!({ "name": "Early", "pet": egg })).await.0, 409, "not two weeks old");
    assert_eq!(servers[0].post(&tokens[0], "action", json!({ "type": "pet", "pet": egg })).await.1["reaction"], "love");
    assert_eq!(active_pet(&pg, household).await.1["name"], pip["name"]);
}

#[tokio::test]
async fn a_meadow_belongs_to_one_household() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (a, b) = (add_household(&pg, "a", &live_pet()).await, add_household(&pg, "b", &live_pet()).await);
    let (ada, bo) = (server.login("a", "Ada").await, server.login("b", "Bo").await);
    let (id, other) = (active_pet(&pg, a).await.0, active_pet(&pg, b).await.0);
    assert_eq!(server.post(&bo, "egg", json!({ "pet": id, "name": "Mine" })).await.0, 409);
    assert_eq!(server.post(&ada, &format!("meadow/{id}/cuddle"), json!({})).await.0, 404, "not in the Meadow yet");
    assert_eq!(server.post(&ada, "egg", json!({ "pet": id, "name": "Pip" })).await.0, 200);

    assert_eq!(server.get(&bo, "meadow").await["pets"], json!([]));
    assert_eq!(server.get(&bo, &format!("meadow/{id}")).await, json!({ "events": [] }));
    assert_eq!(server.post(&bo, &format!("meadow/{id}/cuddle"), json!({})).await.0, 404);
    assert_eq!(server.post("nonsense", &format!("meadow/{id}/cuddle"), json!({})).await.0, 401);
    assert_eq!(server.get(&ada, &format!("meadow/{id}")).await["events"].as_array().unwrap().len(), 1);
    assert_eq!(active_pet(&pg, b).await.0, other);
}

/// Put a pet straight into a household's Meadow, or an egg or pet at home.
async fn add_pet(pg: &PgPool, household: i64, pet: &Value, in_meadow: bool) {
    let sql = "INSERT INTO pets (household_id, pet, notify, created_at, moved_to_meadow_at)
               VALUES ($1, $2, '{\"last_sent\": null, \"last_by_kind\": {}, \"pending\": []}', now(), CASE WHEN $3 THEN now() END)";
    sqlx::query(sql).bind(household).bind(pet).bind(in_meadow).execute(pg).await.unwrap();
}

#[tokio::test]
async fn a_pet_from_before_the_album_stays_exactly_as_it_is() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    // Cared for in a way that would be a secret form today.
    let mut old = live_pet();
    old["care"] = json!({ "meals": 20, "snacks": 5, "plays": 24, "cleans": 20, "pets": 25 });
    let household = add_household(&pg, "a", &old).await;
    let token = server.login("a", "Emil").await;
    server.post(&token, "action", json!({ "type": "pet" })).await;

    let state = server.get(&token, "state").await;
    assert_eq!((&state["stage"], &state["form"]), (&json!("adult"), &json!("chonky")));
    assert_eq!((&state["secretForm"], &state["fur"]), (&Value::Null, &Value::Null), "null is the look it always had");
    assert!(state["ageDays"].as_f64().unwrap() > 71.0);
    let (_, saved, _) = active_pet(&pg, household).await;
    for same in ["name", "hatched_at", "form", "favourite_food", "favourite_known", "birthdays"] {
        assert_eq!(saved[same], old[same], "{same}");
    }
    let album = server.get(&token, "album").await;
    assert_eq!(album["pets"].as_array().unwrap().len(), 1);
    assert_eq!((&album["pets"][0]["form"], &album["pets"][0]["movedAt"]), (&json!("chonky"), &Value::Null));
}

#[tokio::test]
async fn the_album_has_a_households_own_pets_at_home_and_in_the_meadow() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let mut starry = live_pet();
    starry["name"] = json!("Stella");
    starry["secret_form"] = json!("starry");
    starry["fur"] = json!("midnight");
    let a = add_household(&pg, "a", &live_pet()).await;
    add_pet(&pg, a, &starry, true).await;
    let b = add_household(&pg, "b", &adult(Utc::now())).await;
    let (ada, bo) = (server.login("a", "Ada").await, server.login("b", "Bo").await);
    let album = async |token: &str| -> Vec<Value> {
        let pets = server.get(token, "album").await["pets"].as_array().unwrap().clone();
        pets.iter().map(|p| json!([p["name"], p["form"], p["secretForm"], p["fur"], p["movedAt"].is_null()])).collect()
    };
    let stella = json!(["Stella", "chonky", "starry", "midnight", false]);
    let nibbles = |at_home: bool| json!(["Nibbles", "chonky", null, null, at_home]);
    assert_eq!(album(&ada).await, [stella.clone(), nibbles(true)]);
    assert_eq!(album(&bo).await, [json!(["Nibbles", "fluffy", null, null, true])]);

    // A new egg has a colour from the start, but nobody is told before it hatches.
    let id = active_pet(&pg, a).await.0;
    let (status, egg) = server.post(&ada, "egg", json!({ "pet": id, "name": "Pip" })).await;
    assert_eq!((status, &egg["stage"], &egg["fur"]), (StatusCode::OK, &json!("egg"), &Value::Null));
    let (_, mut pip, _) = active_pet(&pg, a).await;
    let fur = pip["fur"].clone();
    // Null for the one egg in a hundred with the original look.
    assert!(fur.is_string() || fur.is_null());
    assert_eq!(album(&ada).await, [stella.clone(), nibbles(false)]);

    pip["egg_found_at"] = json!(Utc::now() - chrono::Duration::minutes(6));
    let sql = "UPDATE pets SET pet = $1 WHERE household_id = $2 AND moved_to_meadow_at IS NULL";
    sqlx::query(sql).bind(&pip).bind(a).execute(&pg).await.unwrap();
    assert_eq!(server.get(&ada, "state").await["fur"], fur);
    assert_eq!(album(&ada).await, [stella, nibbles(false), json!(["Pip", null, null, fur, true])]);
    assert_eq!(album(&bo).await.len(), 1);
    assert_eq!(active_pet(&pg, b).await.1["name"], "Nibbles");
}

#[tokio::test]
async fn an_egg_without_a_colour_hatches_with_the_original_look() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let household = add_household(&pg, "a", &live_pet()).await;
    let token = server.login("a", "Emil").await;
    let id = active_pet(&pg, household).await.0;
    server.post(&token, "egg", json!({ "pet": id, "name": "Pip" })).await;
    // The egg that one in a hundred gets, with a patch from an elder that has no colour either.
    let patch = json!({ "name": "Nibbles", "what": { "patch": "honey" }, "grey": true });
    let found = Utc::now() - chrono::Duration::minutes(6);
    set_pet(&pg, household, json!({ "fur": null, "takes_after": patch, "egg_found_at": found })).await;

    let state = server.get(&token, "state").await;
    assert_eq!((&state["stage"], &state["fur"]), (&json!("baby"), &Value::Null));
    assert_eq!((&state["patch"], &state["greyPatch"]), (&json!("honey"), &json!(true)));
    assert_eq!(active_pet(&pg, household).await.1["takes_after"], patch);
    let pets = server.get(&token, "album").await["pets"].clone();
    assert_eq!((&pets[1]["name"], &pets[1]["fur"], &pets[1]["greyPatch"]), (&json!("Pip"), &Value::Null, &json!(true)));
}

#[tokio::test]
async fn a_database_from_before_visitors_loads_unchanged() {
    let (url, pg) = database().await;
    // Only the first migration, as production has it.
    let dir = tempfile::tempdir().unwrap();
    let first = "0001_households.sql";
    std::fs::copy(format!("{}/migrations/{first}", env!("CARGO_MANIFEST_DIR")), dir.path().join(first)).unwrap();
    sqlx::migrate::Migrator::new(dir.path()).await.unwrap().run(&pg).await.unwrap();
    let old = live_pet();
    let household = add_household(&pg, "a", &old).await;
    sqlx::raw_sql(
        "INSERT INTO members (household_id, name) SELECT id, 'Emil' FROM households;
         INSERT INTO sessions SELECT sha256('token-from-before'), id FROM members;
         INSERT INTO gifts SELECT id, '2026-05-02', 'acorn' FROM members;
         INSERT INTO treasures SELECT household_id, unnest(ARRAY['acorn', 'crown']), 3, id, '2026-05-02T10:00:00Z' FROM members;",
    )
    .execute(&pg)
    .await
    .unwrap();
    let tables = async || -> Value {
        let sql = "SELECT jsonb_build_array((SELECT jsonb_agg(g) FROM gifts g), (SELECT jsonb_agg(t ORDER BY item) FROM treasures t),
                   (SELECT jsonb_agg(m) FROM members m), (SELECT jsonb_agg(to_jsonb(h) - 'start_key' - 'started_with' - 'friend_key' - 'friend_offer') FROM households h))";
        sqlx::query_scalar(sql).fetch_one(&pg).await.unwrap()
    };
    let before = tables().await;

    let server = Server::start(&url, &[]).await;
    let token = "token-from-before";
    let state = server.get(token, "state").await;
    for nothing in ["visitor", "presentFrom", "patch", "habit", "housemate"] {
        assert_eq!(state[nothing], Value::Null, "{nothing}");
    }
    assert_eq!(server.post(token, "present", json!({})).await.0, 409);
    assert_eq!(server.get(token, "meadow").await, json!({ "pets": [], "decorations": [] }));
    let (_, saved, _) = active_pet(&pg, household).await;
    for same in ["name", "created_at", "hatched_at", "form", "care", "favourite_food", "favourite_known", "birthdays"] {
        for (key, value) in old[same].as_object().into_iter().flatten() {
            assert_eq!(&saved[same][key], value, "{same} {key}");
        }
        assert!(old[same].is_object() || saved[same] == old[same], "{same}");
    }
    assert_eq!((&saved["takes_after"], &saved["visit"]), (&Value::Null, &Value::Null));
    assert_eq!(tables().await, before);
    assert!(!server.log().contains("ERROR"), "{}", server.log());

    // An empty Meadow stays quiet over a long time too.
    let long_ago = json!({ "last_tick": Utc::now() - chrono::Duration::days(40) });
    sqlx::query("UPDATE pets SET pet = pet || $1").bind(long_ago).execute(&pg).await.unwrap();
    assert_eq!(server.get(token, "state").await["presentFrom"], Value::Null);
}

/// Change some fields of the pet at home.
async fn set_pet(pg: &PgPool, household: i64, fields: Value) {
    let sql = "UPDATE pets SET pet = pet || $1 WHERE household_id = $2 AND moved_to_meadow_at IS NULL";
    sqlx::query(sql).bind(fields).bind(household).execute(pg).await.unwrap();
}

/// Send the same requests to both servers while they all wait for the household's pet. Returns the sorted statuses.
async fn all_at_once(pg: &PgPool, household: i64, requests: Vec<reqwest::RequestBuilder>) -> Vec<u16> {
    let mut hold = pg.begin().await.unwrap();
    let sql = "SELECT 1 FROM pets WHERE household_id = $1 AND moved_to_meadow_at IS NULL FOR UPDATE";
    sqlx::query(sql).bind(household).execute(&mut *hold).await.unwrap();
    let mut sent = tokio::task::JoinSet::new();
    for req in requests {
        sent.spawn(async move { req.send().await.unwrap().status().as_u16() });
    }
    all_waiting(pg).await;
    hold.commit().await.unwrap();
    let mut statuses = sent.join_all().await;
    statuses.sort();
    statuses
}

#[tokio::test]
async fn a_long_downtime_brings_one_visit_and_one_present() {
    let (url, pg) = database().await;
    Server::start(&url, &[]).await.stop().await;
    let mut pet = live_pet();
    pet["last_tick"] = json!(Utc::now() - chrono::Duration::days(60));
    let household = add_household(&pg, "a", &pet).await;
    let mut stella = live_pet();
    stella["name"] = json!("Stella");
    stella["fur"] = json!("midnight");
    add_pet(&pg, household, &stella, true).await;
    let visits = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM events WHERE text LIKE 'Stella came by%'").fetch_one(&pg).await.unwrap()
    };

    // Both catch up at the same time.
    let servers = tokio::join!(Server::start(&url, &[]), Server::start(&url, &[]));
    let servers = [servers.0, servers.1];
    let tokens = [servers[0].login("a", "Emil").await, servers[1].login("a", "Maja").await];
    assert_eq!(visits().await, 1);
    let state = servers[0].get(&tokens[0], "state").await;
    assert_eq!((&state["visitor"], &state["presentFrom"]), (&Value::Null, &json!("Stella")));

    // It waits through a restart, for whoever comes first, and only once.
    let [one, two] = servers;
    one.stop().await;
    let servers = [Server::start(&url, &[]).await, two];
    let open = |i: usize| reqwest::Client::new().post(format!("{}/api/present", servers[i % 2].base)).bearer_auth(&tokens[i % 2]);
    assert_eq!(all_at_once(&pg, household, (0..8).map(open).collect()).await, [200, 409, 409, 409, 409, 409, 409, 409]);
    let box_ = servers[0].get(&tokens[0], "treasures").await["items"].clone();
    assert_eq!((box_.as_array().unwrap().len(), &box_[0]["count"]), (1, &json!(1)));
    assert!(["daisychain", "pinecone", "nest", "dandelion"].contains(&box_[0]["item"].as_str().unwrap()));
    let opened: Vec<String> =
        sqlx::query_scalar("SELECT text FROM events WHERE text LIKE '% opened Stella''s present: %'").fetch_all(&pg).await.unwrap();
    assert_eq!(opened.len(), 1);

    // Everyone still has today's own gift, and nobody comes back within days.
    for (server, token) in servers.iter().zip(&tokens) {
        let state = server.get(token, "state").await;
        assert_eq!(state["giftAvailable"], true);
        let gift = json!({ "pet": state["id"], "known": 24 });
        assert_eq!(server.post(token, "gift", gift.clone()).await.0, 200);
        assert_eq!(server.post(token, "gift", gift).await.0, 409);
    }
    assert_eq!(visits().await, 1);
}

#[tokio::test]
async fn a_visitor_is_seen_goes_home_when_the_lights_go_out_and_its_present_outlives_the_pet() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let household = add_household(&pg, "a", &live_pet()).await;
    let mut stella = live_pet();
    stella["name"] = json!("Stella");
    stella["secret_form"] = json!("starry");
    add_pet(&pg, household, &stella, true).await;
    let other = add_household(&pg, "b", &live_pet()).await;
    let (token, bo) = (server.login("a", "Emil").await, server.login("b", "Bo").await);
    let visitor: i64 =
        sqlx::query_scalar("SELECT id FROM pets WHERE moved_to_meadow_at IS NOT NULL").fetch_one(&pg).await.unwrap();
    let visit = json!({ "visitor": visitor, "until": Utc::now() + chrono::Duration::hours(1), "opened": false });
    set_pet(&pg, household, json!({ "visit": visit })).await;

    let state = server.get(&token, "state").await;
    assert_eq!((&state["visitor"]["name"], &state["visitor"]["secretForm"]), (&json!("Stella"), &json!("starry")));
    assert_eq!(state["presentFrom"], Value::Null, "the present is for when it has left");
    assert_eq!(server.post(&token, "present", json!({})).await.0, 409);
    let id = state["id"].clone();
    let dark = server.post(&token, "action", json!({ "type": "lights", "pet": id })).await.1["state"].clone();
    assert_eq!((&dark["visitor"], &dark["presentFrom"]), (&Value::Null, &json!("Stella")));

    // Another household sees nothing of it.
    assert_eq!(server.get(&bo, "state").await["presentFrom"], Value::Null);
    assert_eq!(server.post(&bo, "present", json!({})).await.0, 409);

    let (status, egg) = server.post(&token, "egg", json!({ "pet": id, "name": "Pip" })).await;
    assert_eq!((status, &egg["presentFrom"]), (StatusCode::OK, &Value::Null));
    let hatched = json!({ "egg_found_at": Utc::now() - chrono::Duration::minutes(6) });
    set_pet(&pg, household, hatched).await;
    assert_eq!(server.get(&token, "state").await["presentFrom"], "Stella");
    let (status, present) = server.post(&token, "present", json!({})).await;
    assert_eq!((status, &present["isNew"], &present["state"]["presentFrom"]), (StatusCode::OK, &json!(true), &Value::Null));
    assert_eq!(active_pet(&pg, other).await.1["visit"], Value::Null);
}

#[tokio::test]
async fn decorating_together_never_loses_a_treasure() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let household = add_household(&pg, "a", &adult(Utc::now())).await;
    add_household(&pg, "b", &adult(Utc::now())).await;
    let tokens = [servers[0].login("a", "Emil").await, servers[1].login("a", "Maja").await];
    let bo = servers[0].login("b", "Bo").await;
    sqlx::query(
        "INSERT INTO treasures SELECT $1, unnest(ARRAY['acorn', 'bell', 'crown']), 2, id, now() FROM members WHERE name = 'Emil'",
    )
    .bind(household)
    .execute(&pg)
    .await
    .unwrap();
    let treasures = servers[0].get(&tokens[0], "treasures").await;

    // Both place, move and take back the same three, over and over.
    let mut requests = tokio::task::JoinSet::new();
    for i in 0..60_usize {
        let item = ["acorn", "bell", "crown"][i % 3];
        let at = if i % 5 == 4 { Value::Null } else { json!([i * 10, 1000 - i]) };
        let req = reqwest::Client::new().post(format!("{}/api/decorate", servers[i % 2].base)).bearer_auth(&tokens[i % 2]);
        let req = req.json(&json!({ "item": item, "at": at }));
        requests.spawn(async move { req.send().await.unwrap().status().as_u16() });
    }
    assert_eq!(requests.join_all().await, [200; 60]);
    assert_eq!(servers[1].get(&tokens[1], "treasures").await, treasures);

    for (i, item) in ["acorn", "bell", "crown"].iter().enumerate() {
        servers[0].post(&tokens[0], "decorate", json!({ "item": item, "at": [i, 1000] })).await;
    }
    let (_, res) = servers[1].post(&tokens[1], "decorate", json!({ "item": "bell", "at": null })).await;
    let left = json!([{ "item": "acorn", "x": 0, "y": 1000 }, { "item": "crown", "x": 2, "y": 1000 }]);
    assert_eq!(res["decorations"], left, "each stands there once");

    // Only what the household has, only inside the Meadow, and only its own.
    let place = async |token: &str, body: Value| servers[0].post(token, "decorate", body).await.0.as_u16();
    assert_eq!(place(&tokens[0], json!({ "item": "marble", "at": [1, 1] })).await, 404);
    assert_eq!(place(&tokens[0], json!({ "item": "acorn", "at": [1001, 0] })).await, 400);
    assert_eq!(place(&tokens[0], json!({ "item": "acorn", "at": [0, -1] })).await, 400);
    for at in [json!([1, 1]), Value::Null] {
        assert_eq!(place(&tokens[0], json!({ "item": "acorn\0", "at": at })).await, 400);
    }
    assert_eq!(place(&bo, json!({ "item": "acorn", "at": [1, 1] })).await, 404);
    assert_eq!(place(&bo, json!({ "item": "acorn", "at": null })).await, 200);
    assert_eq!(place("nonsense", json!({ "item": "acorn", "at": null })).await, 401);
    assert_eq!(servers[0].get(&bo, "meadow").await["decorations"], json!([]));
    assert_eq!(servers[0].get(&tokens[0], "meadow").await["decorations"], left);
    assert_eq!(servers[0].get(&tokens[0], "treasures").await, treasures);
}

#[tokio::test]
async fn starts_after_a_newer_release_has_migrated() {
    let (url, pg) = database().await;
    Server::start(&url, &[]).await.stop().await;
    sqlx::raw_sql("INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES (9999, 'newer', true, '', 0)")
        .execute(&pg)
        .await
        .unwrap();
    Server::start(&url, &[]).await.stop().await;
}

#[tokio::test]
async fn health_needs_postgres() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let name = url.rsplit_once('/').unwrap().1;
    pg.close().await;
    let admin = PgPool::connect(&url.replace(name, "postgres")).await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)"))).execute(&admin).await.unwrap();
    let res = reqwest::get(format!("{}/api/health", server.base)).await.unwrap();
    assert_eq!(res.status(), 503);
}

#[tokio::test]
async fn static_files_are_cached_by_kind_and_never_faked() {
    let (url, _) = database().await;
    let web = tempfile::tempdir().unwrap();
    std::fs::create_dir(web.path().join("assets")).unwrap();
    std::fs::write(web.path().join("index.html"), "<!doctype html>").unwrap();
    std::fs::write(web.path().join("sw.js"), "// sw").unwrap();
    std::fs::write(web.path().join("assets/index-abc.js"), "x".repeat(5000)).unwrap();
    let server = Server::start(&url, &[("STATIC_DIR", web.path().to_str().unwrap())]).await;
    let get = async |path: &str| {
        let req = reqwest::Client::new().get(format!("{}{path}", server.base)).header("accept-encoding", "gzip");
        let res = req.send().await.unwrap();
        let header = |name: &str| res.headers().get(name).map_or("", |v| v.to_str().unwrap()).to_string();
        assert_eq!(header("x-content-type-options"), "nosniff", "{path}");
        assert_eq!(header("referrer-policy"), "no-referrer", "{path}");
        assert!(header("content-security-policy").contains("frame-ancestors 'none'"), "{path}");
        (res.status().as_u16(), header("cache-control"), header("content-encoding"))
    };
    let answer = |status: u16, cache: &str, encoding: &str| (status, cache.to_string(), encoding.to_string());

    assert_eq!(get("/assets/index-abc.js").await, answer(200, "public, max-age=31536000, immutable", "gzip"));
    assert_eq!(get("/assets/gone.js").await, answer(404, "no-cache", ""));
    for path in ["/", "/index.html", "/sw.js", "/somewhere/else"] {
        assert_eq!(get(path).await, answer(200, "no-cache", ""), "{path}");
    }
    assert_eq!(get("/api/health").await, answer(200, "", ""));
    server.stop().await;
}

/// Run an admin command and return its output.
async fn admin(url: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_hammi-server")).env_clear().env("DATABASE_URL", url).args(args).output().await.unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    if out.status.success() { Ok(text(out.stdout)) } else { Err(text(out.stderr)) }
}

#[tokio::test]
async fn admin_commands_make_and_list_households() {
    let (url, pg) = database().await;
    // As when the first start was refused: tables, but no household yet.
    Server::start(&url, &[]).await.stop().await;
    sqlx::raw_sql("TRUNCATE households CASCADE").execute(&pg).await.unwrap();
    assert!(admin(&url, &["new-household", "Farm"]).await.unwrap_err().contains("start the server once first"));
    let server = Server::start(&url, &[]).await;

    let printed = admin(&url, &["new-household", " Mormor's hus ", "--tz", "Atlantic/Faroe"]).await.unwrap();
    let code = printed.split_once("Code:   ").unwrap().1.lines().next().unwrap();
    assert!(printed.contains(&format!("Invite: https://hammi.thaudal.com/#join={code}\n")), "{printed}");
    for bad in [&["new-household", ""][..], &["new-household", "--tz"], &["new-household", "A", "--tz", "Mars"], &["new-houshold", "A"]] {
        admin(&url, bad).await.unwrap_err();
    }

    // The egg waits for the first login.
    let pet = async || -> Value {
        let sql = "SELECT pet FROM pets JOIN households h ON h.id = household_id WHERE tz = 'Atlantic/Faroe'";
        sqlx::query_scalar(sql).fetch_one(&pg).await.unwrap()
    };
    let (status, found) = server.post("", "code", json!({ "code": code })).await;
    assert_eq!((status, found), (StatusCode::OK, json!({ "name": "Mormor's hus", "code": code, "members": [] })));
    assert_eq!((&pet().await["stage"], &pet().await["egg_found_at"]), (&json!("egg"), &Value::Null));
    let token = server.login(code, "Mormor").await;
    assert_ne!(pet().await["egg_found_at"], Value::Null);
    server.login(code, "Morfar").await;

    let list = admin(&url, &["households"]).await.unwrap();
    let rows: Vec<Vec<&str>> = list.lines().skip(1).map(|l| l.split_whitespace().collect()).collect();
    let today = Utc::now().format("%Y-%m-%d").to_string();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][1..], ["Home", "0", &today]);
    assert_eq!(rows[1][1..], ["Mormor's", "hus", "2", &today]);
    assert!(!list.contains(code) && !list.contains("secret-code"));

    server.post(&token, "household", json!({ "name": "Farmors hus" })).await;
    server.post("", "code", json!({ "code": "WRNG-CQDE" })).await;

    // A new code replaces the old one, here and in the first household, and nobody is logged out.
    let first = server.login("secret-code", "Emil").await;
    let renew = async |id: &str| admin(&url, &["new-code", id]).await.unwrap().split_once("Code:   ").unwrap().1.lines().next().unwrap().to_string();
    let check = async |code: &str| server.post("", "code", json!({ "code": code })).await.0;
    let codes = [renew(rows[1][0]).await, renew(rows[0][0]).await];
    assert_eq!((check(code).await, check("secret-code").await), (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED));
    assert_eq!(server.post("", "code", json!({ "code": codes[0] })).await.1["members"], json!(["Mormor", "Morfar"]));
    for (token, name, code) in [(&token, "Farmors hus", &codes[0]), (&first, "Home", &codes[1])] {
        let home = server.get(token, "household").await;
        assert_eq!((&home["name"], &home["code"]), (&json!(name), &json!(code)));
    }
    assert!(admin(&url, &["new-code", "999"]).await.unwrap_err().contains("no household 999"));
    for bad in [&["new-code"][..], &["new-code", "Home"]] {
        admin(&url, bad).await.unwrap_err();
    }
    let log = server.log();
    assert!(log.contains("listening"));
    for secret in [code, &codes[0], &codes[1], &code.replace('-', ""), "WRNG", "secret-code", &token, "Mormor", "Morfar", "Farmor"] {
        assert!(!log.contains(secret), "{secret} is in the log:\n{log}");
    }
}

#[tokio::test]
async fn signs_in_with_a_code_and_a_name() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    add_household(&pg, "ABCD-2345", &adult(Utc::now())).await;
    let code = async |code: &str| server.post("", "code", json!({ "code": code })).await.0;
    for typed in ["ABCD-2345", "abcd2345", " ab cd 23 45 ", "aBcD - 2345"] {
        assert_eq!(code(typed).await, 200, "{typed}");
    }
    assert_eq!(code(" secret-code ").await, 200);
    for wrong in ["", "SECRET-CODE", "secretcode", "ABCD-2346", "ABCD"] {
        assert_eq!(code(wrong).await, 401, "{wrong}");
    }

    // The same request the web app has always sent.
    let login = async |name: &str| server.post("", "login", json!({ "passcode": "abcd2345", "name": name })).await.1["name"].clone();
    for name in ["Søren", " søren ", "SØREN"] {
        assert_eq!(login(name).await, "Søren");
    }
    assert_eq!(login("Emil").await, "Emil");
    // From before capitals were ignored.
    sqlx::query("INSERT INTO members (household_id, name) SELECT household_id, 'emil' FROM members LIMIT 1").execute(&pg).await.unwrap();
    for (name, member) in [("emil", "emil"), ("Emil", "Emil"), ("EMIL", "Emil")] {
        assert_eq!(login(name).await, member);
    }
    let members: Vec<String> = sqlx::query_scalar("SELECT name FROM members ORDER BY id").fetch_all(&pg).await.unwrap();
    assert_eq!(members, ["Søren", "Emil", "emil"]);
}

#[tokio::test]
async fn wrong_codes_are_limited() {
    let (url, _pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let client = reqwest::Client::new();
    let send = async |path: &str, body: Value, real_ip: &str, forged: &str| {
        let req = client.post(format!("{}/api/{path}", server.base)).json(&body);
        let forged = [("cf-connecting-ip", forged), ("x-forwarded-for", forged), ("true-client-ip", forged), ("forwarded", forged)];
        let req = forged.iter().fold(req.header("x-real-ip", real_ip), |req, (name, value)| req.header(*name, *value));
        req.send().await.unwrap()
    };
    let guess = async |code: &str, real_ip: &str, forged: &str| send("code", json!({ "code": code }), real_ip, forged).await.status().as_u16();

    // A family member is already logged in at home.
    let token = server.login("secret-code", "Emil").await;
    let state = client.get(format!("{}/api/state", server.base)).bearer_auth(&token).header("x-real-ip", "192.0.2.1");
    assert_eq!(state.send().await.unwrap().status(), 200);

    // Ten from one address, whatever the headers that a visitor can forge say, and however it asks.
    for i in 0..10 {
        assert_eq!(guess("wrong", "198.51.100.1", &format!("203.0.113.{i}")).await, 401);
    }
    assert_eq!(guess("secret-code", "198.51.100.1", "203.0.113.99").await, 429);
    let login = send("login", json!({ "passcode": "secret-code", "name": "Emil" }), "198.51.100.1", "203.0.113.99").await;
    assert_eq!(login.status(), 429);
    assert!(login.text().await.unwrap().contains("Take a little break"));
    assert_eq!(guess("secret-code", "198.51.100.2", "198.51.100.1").await, 200, "someone else is not affected");

    // Even with a new trusted address for every guess, many at once, there is a ceiling.
    let mut statuses = Vec::new();
    for batch in 0..16 {
        let mut guesses = tokio::task::JoinSet::new();
        for i in 0..20 {
            let req = client.post(format!("{}/api/code", server.base)).header("x-real-ip", format!("10.0.{batch}.{i}"));
            let req = req.json(&json!({ "code": "wrong" }));
            guesses.spawn(async move { req.send().await.unwrap().status().as_u16() });
        }
        statuses.extend(guesses.join_all().await);
    }
    assert_eq!(statuses.iter().filter(|s| **s == 401).count(), 290);
    assert_eq!(statuses.iter().filter(|s| **s == 429).count(), 30);
    assert_eq!(guess("secret-code", "198.51.100.3", "192.0.2.1").await, 429, "a forged home address does not help");
    // At home the right code still works, and so does everyone who is logged in.
    assert_eq!(guess("secret-code", "192.0.2.1", "10.0.0.1").await, 200);
    assert_eq!(server.get(&token, "state").await["stage"], "egg");
    for _ in 0..60 {
        assert_eq!(guess("wrong", "192.0.2.1", "10.0.0.1").await, 401);
    }
    assert_eq!(guess("secret-code", "192.0.2.1", "10.0.0.1").await, 429, "but not for guessing");
}

#[tokio::test]
async fn wrong_codes_do_not_stop_others_at_a_shared_address() {
    let (url, _pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let client = reqwest::Client::new();
    let guess = |code: &str, real_ip: &str| {
        let req = client.post(format!("{}/api/code", server.base)).header("x-real-ip", real_ip).json(&json!({ "code": code }));
        async move { req.send().await.unwrap().status().as_u16() }
    };
    // Cloudflare's own address.
    for _ in 0..20 {
        assert_eq!(guess("wrong", "2606:4700:3030::ac43:a2a1").await, 401);
    }
    assert_eq!(guess("secret-code", "2606:4700:3030::ac43:a2a1").await, 200);

    // More right codes at once than wrong ones are allowed, with one wrong code left.
    for _ in 0..9 {
        assert_eq!(guess("wrong", "198.51.100.1").await, 401);
    }
    let mut right = tokio::task::JoinSet::new();
    for _ in 0..30 {
        right.spawn(guess("secret-code", "198.51.100.1"));
    }
    assert_eq!(right.join_all().await, [200; 30]);
}

/// What the app sends to start a household, with a new token.
fn start_request(key: &str) -> Value {
    let token = hex::encode(rand::random::<[u8; 32]>());
    json!({ "key": key, "token": token, "household": "Skovvejen", "name": "Maja", "egg": "Pip", "tz": "America/New_York" })
}

/// Send it, and again while the server is busy with others, as on a slow machine. Returns the status and body.
async fn start_in_turn(req: reqwest::RequestBuilder) -> (StatusCode, String) {
    loop {
        let res = req.try_clone().unwrap().send().await.unwrap();
        let (status, text) = (res.status(), res.text().await.unwrap());
        if status != 429 || !text.contains("very busy") {
            return (status, text);
        }
    }
}

async fn households(pg: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM households").fetch_one(pg).await.unwrap()
}

#[tokio::test]
async fn a_start_link_makes_a_household_of_its_own() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let mine = add_household(&pg, "ABCD-2345", &adult(Utc::now() + chrono::Duration::minutes(4))).await;
    let emil = server.login("ABCD-2345", "Emil").await;
    let key = server.get(&emil, "household").await["startKey"].as_str().unwrap().to_string();
    let everything = async || -> Value {
        let sql = "SELECT jsonb_build_array((SELECT to_jsonb(h) FROM households h WHERE id = $1),
                       (SELECT jsonb_agg(m) FROM members m WHERE household_id = $1), (SELECT jsonb_agg(p) FROM pets p WHERE household_id = $1),
                       (SELECT jsonb_agg(e) FROM events e WHERE household_id = $1))";
        sqlx::query_scalar(sql).bind(mine).fetch_one(&pg).await.unwrap()
    };
    let before = everything().await;

    let request = start_request(&key);
    let token = request["token"].as_str().unwrap();
    let (status, body) = server.post("", "start", request.clone()).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "token": token, "name": "Maja" })), "and nothing about whose link it was");

    let state = server.get(token, "state").await;
    assert_eq!((&state["name"], &state["stage"]), (&json!("Pip"), &json!("egg")));
    assert_ne!(state["hatchesAt"], Value::Null, "the egg is found and starts hatching");
    assert_eq!(state["events"].as_array().unwrap().len(), 1);
    assert_eq!(state["events"][0]["text"], "Maja found a little egg 🥚");
    let home = server.get(token, "household").await;
    let (code, new_key) = (home["code"].as_str().unwrap(), home["startKey"].as_str().unwrap());
    assert_eq!((&home["name"], code.len(), new_key.len()), (&json!("Skovvejen"), 9, 32));
    assert_ne!(new_key, key);
    let invited = server.post("", "code", json!({ "code": code })).await.1;
    assert_eq!(invited, json!({ "name": "Skovvejen", "code": code, "members": ["Maja"] }), "no key for someone who only has the code");
    let tz: String = sqlx::query_scalar("SELECT tz FROM households WHERE code = $1").bind(code).fetch_one(&pg).await.unwrap();
    assert_eq!(tz, "America/New_York");

    // The key opens nothing, and the household it came from hasn't changed.
    assert_eq!(server.post("", "code", json!({ "code": key })).await.0, 401);
    assert_eq!(server.post("", "login", json!({ "passcode": key, "name": "Emil" })).await.0, 401);
    assert_eq!(server.post(&key, "household", json!({ "name": "Mine" })).await.0, 401);
    server.post(token, "rename", json!({ "name": "Bo" })).await;
    assert_eq!(everything().await, before);

    // The new household can pass it on.
    assert_eq!(server.post("", "start", start_request(new_key)).await.0, 200);

    // A new code comes with a new key. The household that started with the old one stays.
    admin(&url, &["new-code", &mine.to_string()]).await.unwrap();
    assert_eq!(server.post("", "start", start_request(&key)).await.0, 401);
    let renewed = server.get(&emil, "household").await["startKey"].as_str().unwrap().to_string();
    assert_eq!(server.post("", "start", start_request(&renewed)).await.0, 200);
    assert_eq!(server.get(token, "state").await["name"], "Bo");

    let log = server.log();
    for secret in [&key, new_key, &renewed, code, "ABCD-2345", token, "Maja", "Skovvejen", "Pip"] {
        assert!(!log.contains(secret), "{secret} is in the log:\n{log}");
    }
}

#[tokio::test]
async fn starting_twice_or_failing_halfway_leaves_one_household() {
    let (url, pg) = database().await;
    let (server, other) = (Server::start(&url, &[]).await, Server::start(&url, &[]).await);
    let key: String = sqlx::query_scalar("SELECT start_key FROM households").fetch_one(&pg).await.unwrap();
    let request = start_request(&key);
    let rows = async || -> Vec<i64> {
        let sql = "SELECT ARRAY[(SELECT count(*) FROM households), (SELECT count(*) FROM pets), (SELECT count(*) FROM members),
                       (SELECT count(*) FROM sessions), (SELECT count(*) FROM events)]";
        sqlx::query_scalar(sql).fetch_one(&pg).await.unwrap()
    };
    let before = rows().await;

    // The diary line is the last thing written.
    sqlx::raw_sql(
        "CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RAISE EXCEPTION ''no''; END';
         CREATE TRIGGER fail BEFORE INSERT ON events FOR EACH ROW EXECUTE FUNCTION fail()",
    )
    .execute(&pg)
    .await
    .unwrap();
    assert_eq!(server.post("", "start", request.clone()).await.0, 500);
    assert_eq!(rows().await, before);
    sqlx::raw_sql("DROP TRIGGER fail ON events").execute(&pg).await.unwrap();

    let mut taps = tokio::task::JoinSet::new();
    for i in 0..12 {
        let base = if i % 2 == 0 { &server.base } else { &other.base };
        let req = reqwest::Client::new().post(format!("{base}/api/start")).json(&request);
        taps.spawn(async move { serde_json::from_str::<Value>(&start_in_turn(req).await.1).unwrap() });
    }
    let answer = json!({ "token": request["token"], "name": "Maja" });
    assert_eq!(taps.join_all().await, vec![answer.clone(); 12]);
    assert_eq!(server.post("", "start", request).await, (StatusCode::OK, answer), "a retry later on");
    assert_eq!(rows().await, before.iter().map(|n| n + 1).collect::<Vec<_>>());
}

#[tokio::test]
async fn starting_households_has_daily_limits() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let keys: Vec<String> = {
        for code in ["b", "c", "d"] {
            add_household(&pg, code, &adult(Utc::now())).await;
        }
        sqlx::query_scalar("SELECT start_key FROM households ORDER BY id").fetch_all(&pg).await.unwrap()
    };
    let start = async |server: &Server, key: &str| server.post("", "start", start_request(key)).await.0;

    // All at once, ten of them get through.
    let mut all = tokio::task::JoinSet::new();
    for _ in 0..15 {
        let req = reqwest::Client::new().post(format!("{}/api/start", server.base)).json(&start_request(&keys[0]));
        all.spawn(start_in_turn(req));
    }
    let (mut started, mut refused) = (0, 0);
    for (status, text) in all.join_all().await {
        match status.as_u16() {
            200 => started += 1,
            429 => {
                refused += 1;
                assert!(text.contains("Try again tomorrow"), "{text}");
            }
            other => panic!("{other}"),
        }
    }
    assert_eq!((started, refused, households(&pg).await), (10, 5, 14));

    let check = async |server: &Server, key: &str| server.post("", "start/check", json!({ "key": key })).await;
    assert_eq!(check(&server, &keys[0]).await.0, 429);
    assert_eq!(check(&server, &keys[1]).await, (StatusCode::NO_CONTENT, Value::Null), "and nothing about whose link it is");

    // Another key still works, until there are 30 in total. A restart changes nothing.
    server.stop().await;
    let server = Server::start(&url, &[]).await;
    assert_eq!(start(&server, &keys[0]).await, 429);
    for key in &keys[1..3] {
        for _ in 0..10 {
            assert_eq!(start(&server, key).await, 200);
        }
    }
    assert_eq!(start(&server, &keys[3]).await, 429);
    assert_eq!(check(&server, &keys[3]).await.0, 429);
    assert_eq!(households(&pg).await, 34);
    // Emil can still make one himself, and everyone still gets in.
    admin(&url, &["new-household", "Farm"]).await.unwrap();
    server.login("b", "Emil").await;

    sqlx::query("UPDATE households SET created_at = created_at - interval '25 hours'").execute(&pg).await.unwrap();
    assert_eq!(start(&server, &keys[0]).await, 200);
}

#[tokio::test]
async fn starting_a_household_checks_what_was_sent() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let key: String = sqlx::query_scalar("SELECT start_key FROM households").fetch_one(&pg).await.unwrap();
    let with = |field: &str, value: &str| {
        let mut request = start_request(&key);
        request[field] = json!(value);
        request
    };
    let long = "x".repeat(33);
    for (field, bad) in [
        ("household", ""), ("household", &long), ("household", "a\0b"), ("name", " "), ("name", &long[..25]), ("name", "\u{200B}"),
        ("egg", ""), ("egg", &long[..17]), ("egg", "\u{2800}"), ("egg", "a\nb"), ("token", ""), ("token", "abcd"), ("token", &long), ("key", "a\0b"),
    ] {
        assert_eq!(server.post("", "start", with(field, bad)).await.0, 400, "{field} {bad:?}");
    }
    assert_eq!(households(&pg).await, 1);

    // The error says which name it is about.
    for (field, what) in [("household", "for your household of 1 to 32"), ("name", "for yourself of 1 to 24"), ("egg", "for your hamster of 1 to 16")] {
        let req = reqwest::Client::new().post(format!("{}/api/start", server.base)).json(&with(field, &long));
        assert_eq!(req.send().await.unwrap().text().await.unwrap(), format!("Pick a name {what} characters."));
    }

    let (mut without, mut null) = (start_request(&key), start_request(&key));
    without.as_object_mut().unwrap().remove("tz");
    null["tz"] = Value::Null;
    for (request, tz) in [
        (with("tz", "Asia/Tokyo"), "Asia/Tokyo"), (with("tz", "Mars/Olympus"), "Europe/Copenhagen"), (with("tz", ""), "Europe/Copenhagen"),
        (with("tz", "a\0b"), "Europe/Copenhagen"), (without, "Europe/Copenhagen"), (null, "Europe/Copenhagen"),
    ] {
        assert_eq!(server.post("", "start", request).await.0, 200);
        let saved: String = sqlx::query_scalar("SELECT tz FROM households ORDER BY id DESC LIMIT 1").fetch_one(&pg).await.unwrap();
        assert_eq!(saved, tz);
    }

    // Wrong keys count as wrong codes do, and a household's code is not a key.
    let from = async |key: &str, path: &str, body: Value| {
        let req = reqwest::Client::new().post(format!("{}/api/{path}", server.base)).header("x-real-ip", "198.51.100.1");
        let mut body = body;
        if path == "start" {
            body["key"] = json!(key);
        }
        req.json(&body).send().await.unwrap().status().as_u16()
    };
    for wrong in ["", "secret-code", &key.to_uppercase(), &key[1..], "undefined"] {
        assert_eq!(from(wrong, "start", start_request("")).await, 401, "{wrong}");
        assert_eq!(from("", "start/check", json!({ "key": wrong })).await, 401);
    }
    assert_eq!(from("", "start/check", json!({ "key": key })).await, 429);
    assert_eq!(from(&key, "start", start_request("")).await, 429);
    assert_eq!(from("", "code", json!({ "code": "secret-code" })).await, 429);
    assert_eq!(households(&pg).await, 7);
}

#[tokio::test]
async fn a_start_link_is_no_way_around_the_guess_limits() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let client = reqwest::Client::new();
    let key: String = sqlx::query_scalar("SELECT start_key FROM households").fetch_one(&pg).await.unwrap();
    let start = async |key: &str| {
        let token = server.post("", "start", start_request(key)).await.1["token"].as_str().unwrap().to_string();
        let home = server.get(&token, "household").await;
        (token, home["startKey"].as_str().unwrap().to_string(), home["code"].as_str().unwrap().to_string())
    };
    // One started by the other, and someone who only got the other's code.
    let (child, child_key, child_code) = start(&key).await;
    let (grandchild, ..) = start(&child_key).await;
    let guest = server.login(&child_code, "Bo").await;
    let family = server.login("secret-code", "Emil").await;

    let use_app = async |token: &str, ip: &str| {
        let req = client.get(format!("{}/api/state", server.base)).bearer_auth(token).header("x-real-ip", ip);
        assert_eq!(req.send().await.unwrap().status(), 200);
    };
    let guess = async |code: &str, ip: &str| {
        let req = client.post(format!("{}/api/code", server.base)).header("x-real-ip", ip).json(&json!({ "code": code }));
        req.send().await.unwrap().status().as_u16()
    };
    let mut answered = 0;
    for i in 0..40 {
        let ip = format!("198.51.100.{i}");
        for token in [&child, &grandchild, &guest] {
            use_app(token, &ip).await;
        }
        for _ in 0..12 {
            answered += (guess("wrong", &ip).await == 401) as u32;
        }
        assert_eq!(answered, 300.min((i + 1) * 10));
    }
    assert_eq!(guess("secret-code", "198.51.100.99").await, 429);

    // Where a family's phone is too, it still counts.
    use_app(&family, "198.51.100.0").await;
    use_app(&child, "198.51.100.0").await;
    assert_eq!(guess("secret-code", "198.51.100.0").await, 200);
}

#[tokio::test]
async fn one_household_can_only_store_so_much() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let ids = [add_household(&pg, "a", &adult(Utc::now())).await, add_household(&pg, "b", &adult(Utc::now())).await];
    let login = async |code: &str, name: &str| server.post("", "login", json!({ "passcode": code, "name": name })).await.0.as_u16();
    let count = async |table: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM {table} WHERE household_id = $1");
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(ids[0]).fetch_one(&pg).await.unwrap()
    };

    // Members, many at once.
    let (emil, maja) = (server.login("a", "Emil").await, server.login("a", "Maja").await);
    let mut all = tokio::task::JoinSet::new();
    for i in 0..30 {
        let body = json!({ "passcode": "a", "name": format!("Guest {i}") });
        let req = reqwest::Client::new().post(format!("{}/api/login", server.base)).json(&body);
        all.spawn(async move { req.send().await.unwrap().status().as_u16() });
    }
    let statuses = all.join_all().await;
    assert_eq!((statuses.iter().filter(|s| **s == 200).count(), statuses.iter().filter(|s| **s == 400).count()), (18, 12));
    assert_eq!(count("members").await, 20);
    assert_eq!((login("a", "One more").await, login("a", " emil ").await, login("b", "One more").await), (400, 200, 200));

    // Logins of one member: the oldest go.
    for _ in 0..50 {
        assert_eq!(login("a", "Maja").await, 200);
    }
    assert_eq!(server.post(&maja, "action", json!({ "type": "pet" })).await.0, 401);
    let sessions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions JOIN members m ON m.id = member_id WHERE m.name = 'Maja'").fetch_one(&pg).await.unwrap();
    assert_eq!(sessions, 50);
    let maja = server.login("a", "Maja").await;

    // What a subscription may look like.
    let sub = |endpoint: &str, p256dh: &str, auth: &str| json!({ "endpoint": endpoint, "keys": { "p256dh": p256dh, "auth": auth } });
    let device = |name: &str| format!("https://fcm.googleapis.com/fcm/send/{name}");
    let subscribe = async |token: &str, body: Value| server.post(token, "push/subscribe", body).await.0.as_u16();
    let long = "x".repeat(2049);
    for bad in [
        sub(&device(&long[..2048]), "p", "a"), sub(&device("a"), &long[..129], "a"), sub(&device("a"), "p", &long[..65]),
        sub("https://push.example/a", "p", "a"), sub("http://fcm.googleapis.com/a", "p", "a"), sub("https://127.0.0.1/a", "p", "a"),
    ] {
        assert_eq!(subscribe(&emil, bad).await, 400);
    }
    assert_eq!(subscribe(&emil, sub(&device(&long[..2048 - device("").len()]), &long[..128], &long[..64])).await, 204);
    server.post(&emil, "push/unsubscribe", json!({ "endpoint": device(&long[..2048 - device("").len()]) })).await;

    // When it is full, a member's own oldest device goes, and someone without any takes the place of the oldest.
    assert_eq!(subscribe(&emil, sub(&device("emil"), "p", "a")).await, 204);
    for i in 0..19 {
        assert_eq!(subscribe(&maja, sub(&device(&format!("maja{i}")), "p", "a")).await, 204);
    }
    assert_eq!(count("push_subs").await, 20);
    let mut all = tokio::task::JoinSet::new();
    for i in 19..40 {
        let req = reqwest::Client::new().post(format!("{}/api/push/subscribe", server.base)).bearer_auth(&maja);
        let req = req.json(&sub(&device(&format!("maja{i}")), "p", "a"));
        all.spawn(async move { req.send().await.unwrap().status().as_u16() });
    }
    assert_eq!(all.join_all().await, [204; 21]);
    assert_eq!(count("push_subs").await, 20);
    let has = async |name: &str| -> bool {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM push_subs WHERE endpoint = $1)").bind(device(name)).fetch_one(&pg).await.unwrap()
    };
    assert!(has("emil").await && !has("maja0").await);
    let name: String = sqlx::query_scalar("SELECT name FROM members WHERE household_id = $1 AND name LIKE 'Guest%' LIMIT 1")
        .bind(ids[0]).fetch_one(&pg).await.unwrap();
    let guest = server.login("a", &name).await;
    assert_eq!(subscribe(&guest, sub(&device("guest"), "p", "a")).await, 204);
    assert!(has("guest").await);
    assert_eq!(count("push_subs").await, 20);

    // Cuddles in the Meadow, whose diaries are never trimmed.
    add_pet(&pg, ids[0], &adult(Utc::now()), true).await;
    let pet: i64 = sqlx::query_scalar("SELECT id FROM pets WHERE household_id = $1 AND moved_to_meadow_at IS NOT NULL")
        .bind(ids[0]).fetch_one(&pg).await.unwrap();
    sqlx::query("INSERT INTO events (household_id, pet_id, at, who, text) SELECT $1, $2, now(), 'Emil', 'x' FROM generate_series(1, 297)")
        .bind(ids[0]).bind(pet).execute(&pg).await.unwrap();
    for i in 0..6 {
        let token = if i % 2 == 0 { &emil } else { &maja };
        assert_eq!(server.post(token, &format!("meadow/{pet}/cuddle"), json!({})).await.0, 200);
    }
    let lines: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE pet_id = $1").bind(pet).fetch_one(&pg).await.unwrap();
    assert_eq!(lines, 300);
}

#[tokio::test]
async fn a_flood_of_starts_leaves_room_for_everyone_else() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let token = server.login("secret-code", "Emil").await;
    let key: String = sqlx::query_scalar("SELECT start_key FROM households").fetch_one(&pg).await.unwrap();

    // Another server is busy with one, so nobody gets a turn.
    let mut hold = pg.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(0x7374617274_i64).execute(&mut *hold).await.unwrap();
    let mut flood = tokio::task::JoinSet::new();
    for _ in 0..40 {
        let req = reqwest::Client::new().post(format!("{}/api/start", server.base)).json(&start_request(&key));
        flood.spawn(async move {
            let res = req.send().await.unwrap();
            (res.status().as_u16(), res.text().await.unwrap())
        });
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let since = std::time::Instant::now();
    assert_eq!(server.get(&token, "state").await["stage"], "egg");
    assert!(since.elapsed() < Duration::from_secs(1), "{:?}", since.elapsed());
    for _ in 0..39 {
        let (status, text) = flood.join_next().await.unwrap().unwrap();
        assert!(status == 429 && text.contains("busy"), "{status} {text}");
    }
    assert!(since.elapsed() < Duration::from_secs(4));
    hold.commit().await.unwrap();
    assert_eq!(flood.join_next().await.unwrap().unwrap().0, 200);
    assert_eq!(households(&pg).await, 2);
}

/// Two households with a pet each, someone logged in to both: Hammi at "Home" with code a, and Pip at "Skovvejen" with code b.
async fn two_homes(server: &Server, pg: &PgPool) -> ([i64; 2], [String; 2]) {
    let (mut hammi, mut pip) = (live_pet(), live_pet());
    hammi["name"] = json!("Hammi");
    (pip["name"], pip["fur"], pip["secret_form"]) = (json!("Pip"), json!("midnight"), json!("starry"));
    let homes = [add_household(pg, "a", &hammi).await, add_household(pg, "b", &pip).await];
    sqlx::query("UPDATE households SET name = 'Skovvejen' WHERE id = $1").bind(homes[1]).execute(pg).await.unwrap();
    (homes, [server.login("a", "Emil").await, server.login("b", "Berta").await])
}

async fn friend_key(pg: &PgPool, household: i64) -> String {
    sqlx::query_scalar("SELECT friend_key FROM households WHERE id = $1").bind(household).fetch_one(pg).await.unwrap()
}

async fn make_friends(pg: &PgPool, a: i64, b: i64) {
    let sql = "INSERT INTO friendships (low, high) VALUES (least($1, $2), greatest($1, $2)) ON CONFLICT DO NOTHING";
    sqlx::query(sql).bind(a).bind(b).execute(pg).await.unwrap();
}

/// Let the second home's pet visit the first for an hour.
async fn let_visit(pg: &PgPool, homes: [i64; 2]) {
    let guest = json!({
        "name": "Pip", "from": "Skovvejen", "stage": "adult", "form": "chonky", "secretForm": "starry", "fur": "midnight", "patch": null
    });
    let sql = "INSERT INTO friend_visits VALUES ($1, $2, $3, now() + interval '1 hour', false, false)
               ON CONFLICT (household_id) DO UPDATE SET until = excluded.until, opened = false, hugged = false";
    let pet = active_pet(pg, homes[1]).await.0;
    sqlx::query(sql).bind(homes[0]).bind(pet).bind(guest).execute(pg).await.unwrap();
}

/// Give the pet two months to catch up on, which is long enough for a visit.
async fn long_downtime(pg: &PgPool, household: i64) {
    set_pet(pg, household, json!({ "last_tick": Utc::now() - chrono::Duration::days(60) })).await;
}

async fn diary(pg: &PgPool, household: i64, like: &str) -> Vec<(String, String)> {
    let sql = "SELECT who, text FROM events JOIN pets p ON p.id = pet_id WHERE p.household_id = $1 AND text LIKE $2 ORDER BY events.id";
    sqlx::query_as(sql).bind(household).bind(like).fetch_all(pg).await.unwrap()
}

/// What the pets bring home from their visits can be picked up now.
async fn time_to_go_home(pg: &PgPool) {
    sqlx::query("UPDATE outings SET at = now() - interval '1 second'").execute(pg).await.unwrap();
}

async fn deadlocks(pg: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT deadlocks FROM pg_stat_database WHERE datname = current_database()").fetch_one(pg).await.unwrap()
}

#[tokio::test]
async fn a_friend_link_makes_two_households_friends_until_one_ends_it() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (homes, [emil, berta]) = two_homes(&server, &pg).await;
    let key = server.get(&emil, "friends").await["key"].as_str().unwrap().to_string();
    assert_eq!(key, friend_key(&pg, homes[0]).await);
    let check = async |token: &str, key: &str| server.post(token, "friends/check", json!({ "key": key })).await;

    assert_eq!(check(&berta, &key).await, (StatusCode::OK, json!({ "name": "Home", "is": "new" })));
    assert_eq!(check(&emil, &key).await.1["is"], "own");
    assert_eq!(server.post(&emil, "friends", json!({ "key": key })).await.0, 400);
    assert_eq!(check("nonsense", &key).await.0, 401);
    // Other secrets are no friend links, and a wrong one doesn't log anyone out.
    let start_key = server.get(&emil, "household").await["startKey"].as_str().unwrap().to_string();
    for wrong in ["a", &start_key, "nonsense"] {
        assert_eq!(check(&berta, wrong).await.0, 404, "{wrong}");
        assert_eq!(server.post(&berta, "friends", json!({ "key": wrong })).await.0, 404, "{wrong}");
    }

    // Yes makes it mutual at once, also when both say yes at the same time, twice.
    let other_key = friend_key(&pg, homes[1]).await;
    for _ in 0..2 {
        let (one, two) = tokio::join!(
            server.post(&berta, "friends", json!({ "key": key })),
            server.post(&emil, "friends", json!({ "key": other_key })),
        );
        assert_eq!((one.0, two.0), (StatusCode::OK, StatusCode::OK));
    }
    let names = async |token: &str| -> Vec<Value> {
        let friends = server.get(token, "friends").await["friends"].as_array().unwrap().clone();
        friends.iter().map(|f| f["name"].clone()).collect()
    };
    assert_eq!((names(&emil).await, names(&berta).await), (vec![json!("Skovvejen")], vec![json!("Home")]));
    assert_eq!(check(&berta, &key).await.1["is"], "friends");

    // Someone else can't end it. Both ending it at once is fine.
    let id = server.get(&emil, "friends").await["friends"][0]["id"].clone();
    add_household(&pg, "c", &live_pet()).await;
    let cleo = server.login("c", "Cleo").await;
    server.post(&cleo, "friends/end", json!({ "id": id })).await;
    assert_eq!(names(&emil).await.len(), 1);
    let (one, two) = tokio::join!(
        server.post(&emil, "friends/end", json!({ "id": id })),
        server.post(&berta, "friends/end", json!({ "id": id })),
    );
    assert_eq!((one.0, two.0), (StatusCode::OK, StatusCode::OK));
    assert_eq!((names(&emil).await.len(), names(&berta).await.len()), (0, 0));
    // The old link doesn't make them friends again.
    assert_eq!(server.post(&berta, "friends", json!({ "key": key })).await.0, 404);

    // A new code replaces this link too.
    let key = friend_key(&pg, homes[0]).await;
    admin(&url, &["new-code", &homes[0].to_string()]).await.unwrap();
    assert_eq!(check(&berta, &key).await.0, 404);
    assert_eq!(deadlocks(&pg).await, 0);
    assert!(![&key, &other_key].iter().any(|k| server.log().contains(*k)));
}

#[tokio::test]
async fn a_started_household_can_ask_the_one_that_shared_the_link() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (homes, [emil, _]) = two_homes(&server, &pg).await;
    let key = server.get(&emil, "household").await["startKey"].as_str().unwrap().to_string();
    let start = async || {
        let (status, body) = server.post("", "start", start_request(&key)).await;
        assert_eq!(status, 200, "{body}");
        body["token"].as_str().unwrap().to_string()
    };
    let friends = async |token: &str| server.get(token, "friends").await;
    assert_eq!(friends(&emil).await["ask"], false, "nobody asks an older household");

    // Nothing says who shared the link, and nobody hears of a no.
    let quiet = start().await;
    let before = friends(&quiet).await;
    assert_eq!((&before["ask"], &before["friends"], &before["requests"]), (&json!(true), &json!([]), &json!([])));
    assert_eq!(server.post(&quiet, "friends/ask", json!({ "yes": false })).await.1["ask"], false);
    server.post(&quiet, "friends/ask", json!({ "yes": true })).await;
    assert_eq!(friends(&emil).await["requests"], json!([]), "it is asked once");

    // A yes waits for the other's yes. Two people answering at once ask once.
    let maja = start().await;
    let ask = || server.post(&maja, "friends/ask", json!({ "yes": true }));
    let (one, two) = tokio::join!(ask(), ask());
    assert_eq!((one.0, two.0), (StatusCode::OK, StatusCode::OK));
    assert_eq!(friends(&maja).await["friends"], json!([]));
    let requests = friends(&emil).await["requests"].clone();
    assert_eq!(requests.as_array().unwrap().len(), 1);
    // Whoever asked can't say yes for the other, nor can anyone else.
    let answer = async |token: &str, yes: bool| {
        server.post(token, "friends/answer", json!({ "id": requests[0]["id"], "yes": yes })).await.0
    };
    for token in [&maja, &quiet] {
        answer(token, true).await;
        assert_eq!(friends(&maja).await["friends"], json!([]));
    }
    // Yes and no at once: one of them counts, and nothing is left waiting.
    assert_eq!(tokio::join!(answer(&emil, true), answer(&emil, false)), (StatusCode::OK, StatusCode::OK));
    let count = async |token: &str| friends(token).await["friends"].as_array().unwrap().len();
    assert_eq!(friends(&emil).await["requests"], json!([]));
    assert_eq!(count(&emil).await, count(&maja).await);

    // At most ten wait, and the eleventh can try again later.
    sqlx::query(
        "WITH new AS (INSERT INTO households (name, code, tz, special_days)
                      SELECT 'x', 'x' || g, 'UTC', '[]' FROM generate_series(1, 10) g RETURNING id)
         INSERT INTO friendships (low, high, waiting_for) SELECT $1, id, $1 FROM new",
    )
    .bind(homes[0])
    .execute(&pg)
    .await
    .unwrap();
    let late = start().await;
    assert_eq!(server.post(&late, "friends/ask", json!({ "yes": true })).await.0, 409);
    assert_eq!(friends(&late).await["ask"], true);
    assert_eq!(friends(&emil).await["requests"].as_array().unwrap().len(), 10);
    assert_eq!(deadlocks(&pg).await, 0);
}

#[tokio::test]
async fn a_household_has_room_for_twenty_friends() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let (homes, _) = two_homes(&servers[0], &pg).await;
    let key = friend_key(&pg, homes[0]).await;
    let mut requests = Vec::new();
    for i in 0..24 {
        let code = format!("friend-{i}");
        add_household(&pg, &code, &live_pet()).await;
        let server = &servers[i % 2];
        let token = server.login(&code, "Bo").await;
        let url = format!("{}/api/friends", server.base);
        requests.push(reqwest::Client::new().post(url).bearer_auth(token).json(&json!({ "key": key })));
    }
    let mut sent = tokio::task::JoinSet::new();
    for req in requests {
        sent.spawn(async move { req.send().await.unwrap().status().as_u16() });
    }
    let mut statuses = sent.join_all().await;
    statuses.sort();
    assert_eq!(statuses, [[200; 20].as_slice(), &[409; 4]].concat());
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM friendships").fetch_one(&pg).await.unwrap();
    assert_eq!((count, deadlocks(&pg).await), (20, 0));
}

#[tokio::test]
async fn a_friend_visits_once_after_a_long_downtime_with_two_servers() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (homes, _) = two_homes(&server, &pg).await;
    make_friends(&pg, homes[0], homes[1]).await;
    // An egg stays at home.
    let egg = add_household(&pg, "egg", &live_pet()).await;
    set_pet(&pg, egg, json!({ "stage": "egg", "name": "Eggy", "egg_found_at": Utc::now() })).await;
    make_friends(&pg, homes[0], egg).await;
    server.stop().await;
    long_downtime(&pg, homes[0]).await;
    let (_, before, _) = active_pet(&pg, homes[1]).await;

    let servers = tokio::join!(Server::start(&url, &[]), Server::start(&url, &[]));
    let servers = [servers.0, servers.1];
    let tokens = [servers[0].login("a", "Emil").await, servers[1].login("a", "Maja").await];
    let line = |who: &str, text: &str| vec![(who.to_string(), text.to_string())];
    servers[0].get(&tokens[0], "state").await;
    assert_eq!(diary(&pg, homes[0], "%came by%").await, line("Hammi", "Pip came by from Skovvejen to see Hammi 🌼"));
    let berta = servers[1].login("b", "Berta").await;
    for server in &servers {
        server.get(&berta, "state").await;
    }
    assert_eq!(diary(&pg, homes[1], "%went to see%").await, line("Pip", "Pip went to see Hammi at Home 🌼"));

    // The visitor never left home, and the host's saved pet has nothing that an older server would trip over.
    let (_, pip, _) = active_pet(&pg, homes[1]).await;
    for same in ["name", "stage", "form", "secret_form", "fur", "care", "asleep", "lights_off"] {
        assert_eq!(pip.get(same), before.get(same), "{same}");
    }
    let (_, hammi, _) = active_pet(&pg, homes[0]).await;
    assert_eq!((&hammi["visit"], hammi.get("friend_visit")), (&Value::Null, None));

    // One present, for whoever comes first, also after the friendship has ended.
    let state = servers[0].get(&tokens[0], "state").await;
    assert_eq!((&state["visitor"], &state["presentFrom"]), (&Value::Null, &json!("Pip")));
    sqlx::query("DELETE FROM friendships").execute(&pg).await.unwrap();
    let open = |i: usize| reqwest::Client::new().post(format!("{}/api/present", servers[i % 2].base)).bearer_auth(&tokens[i % 2]);
    assert_eq!(all_at_once(&pg, homes[0], (0..6).map(open).collect()).await, [200, 409, 409, 409, 409, 409]);
    assert_eq!(servers[0].get(&tokens[0], "state").await["presentFrom"], Value::Null);
    let presents = servers[0].get(&tokens[0], "treasures").await["items"].clone();
    assert_eq!((presents.as_array().unwrap().len(), &presents[0]["count"]), (1, &json!(1)));

    // No friends, no more visits.
    long_downtime(&pg, homes[0]).await;
    assert_eq!(servers[0].get(&tokens[0], "state").await["presentFrom"], Value::Null);
}

/// What a friend gets to see of a visit may not say who started it, or when anyone in the other home was looking.
#[tokio::test]
async fn a_friend_cannot_tell_when_someone_was_looking() {
    let (url, pg) = database().await;
    let mut server = Server::start(&url, &[]).await;
    let (homes, [emil, berta]) = two_homes(&server, &pg).await;
    make_friends(&pg, homes[0], homes[1]).await;
    let mut seen = vec![];
    for looking in [true, false] {
        if looking {
            long_downtime(&pg, homes[0]).await;
            server.get(&emil, "state").await;
        } else {
            server.stop().await;
            sqlx::raw_sql("DELETE FROM friend_visits; DELETE FROM events").execute(&pg).await.unwrap();
            long_downtime(&pg, homes[0]).await;
            // Only the ticker.
            server = Server::start(&url, &[]).await;
            let visited = "SELECT EXISTS (SELECT 1 FROM friend_visits)";
            while !sqlx::query_scalar::<_, bool>(visited).fetch_one(&pg).await.unwrap() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        server.get(&berta, "state").await;
        let events = server.get(&berta, "state").await["events"].clone();
        let mut line = events.as_array().unwrap().iter().find(|e| e["text"].as_str().unwrap().contains("went to see")).unwrap().clone();
        let at = time(line["at"].as_str().unwrap());
        assert_eq!((at.second(), at.nanosecond()), (0, 0), "looking: {looking}, {at}");
        line["at"] = Value::Null;
        seen.push(line);
    }
    assert_eq!(seen[0], seen[1]);

    // The news of a visit and of a hug both keep to when the visit was, not to when they were written down.
    sqlx::raw_sql("DELETE FROM outings").execute(&pg).await.unwrap();
    let_visit(&pg, homes).await;
    let hammi = active_pet(&pg, homes[0]).await.0;
    assert_eq!(server.post(&emil, "hug", json!({ "pet": hammi })).await.0, 200);
    let sql = "SELECT o.at - v.until = interval '2 minutes' FROM outings o, friend_visits v";
    assert!(sqlx::query_scalar::<_, bool>(sql).fetch_one(&pg).await.unwrap());
}

/// As an older server leaves it, which doesn't know that someone is visiting.
#[tokio::test]
async fn a_friend_goes_home_when_the_pet_is_an_egg_asleep_or_in_the_dark() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (homes, [emil, _]) = two_homes(&server, &pg).await;
    make_friends(&pg, homes[0], homes[1]).await;
    let hammi = active_pet(&pg, homes[0]).await.0;
    let ways = [
        json!({ "stage": "egg", "egg_found_at": Utc::now() }),
        json!({ "asleep": true, "napping": true, "energy": 40.0 }),
        json!({ "lights_off": true }),
    ];
    for way in ways {
        for look_first in [true, false] {
            set_pet(&pg, homes[0], json!({ "stage": "adult", "asleep": false, "napping": false, "lights_off": false })).await;
            let_visit(&pg, homes).await;
            assert_eq!(server.get(&emil, "state").await["visitor"]["name"], "Pip");
            set_pet(&pg, homes[0], way.clone()).await;
            if look_first {
                assert_eq!(server.get(&emil, "state").await["visitor"], Value::Null, "{way}");
            }
            assert_eq!(server.post(&emil, "hug", json!({ "pet": hammi })).await.0, 409, "{way}");
        }
    }
    assert_eq!(diary(&pg, homes[0], "%hug%").await, []);
    // What it left stays. Someone tidies up, because a look alone saves nothing.
    server.post(&emil, "action", json!({ "type": "clean" })).await;
    set_pet(&pg, homes[0], json!({ "lights_off": false })).await;
    assert_eq!(server.get(&emil, "state").await["presentFrom"], "Pip");
}

#[tokio::test]
async fn a_hug_makes_both_pets_happier_once() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let (homes, [emil, berta]) = two_homes(&servers[0], &pg).await;
    make_friends(&pg, homes[0], homes[1]).await;
    let hammi = active_pet(&pg, homes[0]).await.0;
    let hug = |i: usize| {
        let url = format!("{}/api/hug", servers[i % 2].base);
        reqwest::Client::new().post(url).bearer_auth(&emil).json(&json!({ "pet": hammi }))
    };
    assert_eq!(hug(0).send().await.unwrap().status(), 409, "nobody is here");

    let_visit(&pg, homes).await;
    set_pet(&pg, homes[0], json!({ "fun": 50.0 })).await;
    assert_eq!(all_at_once(&pg, homes[0], (0..8).map(hug).collect()).await, [200; 8]);
    let fun = async |home: i64| active_pet(&pg, home).await.1["fun"].as_f64().unwrap();
    assert!((59.0..=60.0).contains(&fun(homes[0]).await), "once, whoever taps");
    let mine = "Hammi and Pip had a big hug 💛";
    assert_eq!(diary(&pg, homes[0], "%big hug%").await, [("Emil".into(), mine.into())]);

    // The other home hears of it when the visit is over, so it can't tell when someone here was playing.
    set_pet(&pg, homes[1], json!({ "asleep": true, "napping": true, "lights_off": true, "energy": 40.0, "fun": 50.0, "wish": null })).await;
    servers[0].get(&berta, "state").await;
    let (_, before, _) = active_pet(&pg, homes[1]).await;
    assert_eq!(diary(&pg, homes[1], "%big hug%").await.len(), 0);
    time_to_go_home(&pg).await;
    let state = |i: usize| reqwest::Client::new().get(format!("{}/api/state", servers[i % 2].base)).bearer_auth(&berta);
    assert_eq!(all_at_once(&pg, homes[1], (0..8).map(state).collect()).await, [200; 8]);
    assert_eq!(diary(&pg, homes[1], "%big hug%").await, [("Pip".into(), "Pip and Hammi had a big hug 💛".into())]);
    let (_, after, _) = active_pet(&pg, homes[1]).await;
    assert!((59.0..=60.0).contains(&after["fun"].as_f64().unwrap()), "{}", after["fun"]);
    for same in ["asleep", "napping", "lights_off", "care", "wish", "cuddle_window", "last_counted_pet"] {
        assert_eq!(after[same], before[same], "{same}");
    }

    // Nothing comes of it, quietly, when there is no friend or no such pet at home any more.
    let ways = [
        ("the friendship has ended", "DELETE FROM friendships"),
        ("it lives in the Meadow now", "UPDATE outings SET pet_id = -1"),
    ];
    for (why, sql) in ways {
        make_friends(&pg, homes[0], homes[1]).await;
        let_visit(&pg, homes).await;
        assert_eq!(hug(0).send().await.unwrap().status(), 200);
        sqlx::raw_sql(sql).execute(&pg).await.unwrap();
        set_pet(&pg, homes[1], json!({ "fun": 50.0 })).await;
        time_to_go_home(&pg).await;
        servers[1].get(&berta, "state").await;
        assert!(fun(homes[1]).await <= 50.0, "{why}");
        assert_eq!(diary(&pg, homes[1], "%big hug%").await.len(), 1, "{why}");
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM outings").fetch_one(&pg).await.unwrap();
        assert_eq!(left, 0, "{why}");
    }
    let log = servers[0].log() + &servers[1].log();
    assert!(!log.contains("ERROR"), "{log}");
}

#[tokio::test]
async fn a_visitor_from_the_meadow_can_be_hugged_too() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (homes, [emil, _]) = two_homes(&server, &pg).await;
    let mut stella = live_pet();
    stella["name"] = json!("Stella");
    add_pet(&pg, homes[0], &stella, true).await;
    let sql = "SELECT id, pet FROM pets WHERE moved_to_meadow_at IS NOT NULL";
    let (id, before): (i64, Value) = sqlx::query_as(sql).fetch_one(&pg).await.unwrap();
    // As an older server saved it, without a word about hugs.
    let visit = json!({ "visitor": id, "until": Utc::now() + chrono::Duration::hours(1), "opened": false });
    set_pet(&pg, homes[0], json!({ "visit": visit, "fun": 50.0 })).await;
    let hammi = active_pet(&pg, homes[0]).await.0;
    for _ in 0..3 {
        let (status, state) = server.post(&emil, "hug", json!({ "pet": hammi })).await;
        assert_eq!((status, &state["visitor"]["name"]), (StatusCode::OK, &json!("Stella")));
        assert!((59.0..=60.0).contains(&active_pet(&pg, homes[0]).await.1["fun"].as_f64().unwrap()));
    }
    assert_eq!(diary(&pg, homes[0], "%hug%").await, [("Emil".into(), "Hammi and Stella had a big hug 💛".into())]);
    let (_, after): (i64, Value) = sqlx::query_as(sql).fetch_one(&pg).await.unwrap();
    let outings: i64 = sqlx::query_scalar("SELECT count(*) FROM outings").fetch_one(&pg).await.unwrap();
    assert_eq!((after, outings), (before, 0));
}

/// Someone who lives in the household's Meadow. Returns its id.
async fn add_elder(pg: &PgPool, household: i64, name: &str) -> i64 {
    let mut pet = live_pet();
    pet["name"] = json!(name);
    add_pet(pg, household, &pet, true).await;
    sqlx::query_scalar("SELECT max(id) FROM pets WHERE household_id = $1").bind(household).fetch_one(pg).await.unwrap()
}

async fn housemate(pg: &PgPool, household: i64) -> Option<i64> {
    let sql = "SELECT id FROM pets WHERE household_id = $1 AND housemate_since IS NOT NULL";
    sqlx::query_scalar(sql).bind(household).fetch_optional(pg).await.unwrap()
}

/// The pet as it lives in production, 72 days old.
#[tokio::test]
async fn the_live_pet_can_stay_home_with_the_egg() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let household = add_household(&pg, "a", &live_pet()).await;
    let token = server.login("a", "Emil").await;
    server.post(&token, "action", json!({ "type": "clean" })).await;
    assert_eq!(server.post(&token, "gift", json!({})).await.0, 200);
    let before = server.get(&token, "state").await;
    let treasures = server.get(&token, "treasures").await;
    let (id, pet, _) = active_pet(&pg, household).await;

    let (status, egg) = server.post(&token, "egg/start", json!({ "pet": id, "name": "Pip", "stays": true })).await;
    assert_eq!((status, &egg["name"], &egg["stage"]), (StatusCode::OK, &json!("Pip"), &json!("egg")));
    let nibbles = json!({
        "id": id, "name": "Nibbles", "form": "chonky", "secretForm": null, "fur": null, "patch": null,
        "hatchedAt": pet["hatched_at"], "movedAt": null, "favouriteFood": "strawberry"
    });
    assert_eq!(egg["housemate"], nibbles);
    assert_eq!(egg["events"][0]["text"], "Emil found a little egg and named it Pip 🥚");

    // The whole diary is still there, and says nothing of leaving.
    let diary = server.get(&token, &format!("meadow/{id}")).await["events"].as_array().unwrap().clone();
    assert_eq!(diary[0]["text"], "Emil found a little egg, and Nibbles is Pip's big sibling now 💛");
    assert_eq!(&diary[1..], before["events"].as_array().unwrap());
    assert_eq!(server.get(&token, "treasures").await, treasures);
    let stored = async || -> (Value, Value, DateTime<Utc>) {
        sqlx::query_as("SELECT pet, notify, moved_to_meadow_at FROM pets WHERE id = $1").bind(id).fetch_one(&pg).await.unwrap()
    };
    let frozen = stored().await;
    for (key, value) in pet.as_object().unwrap().iter().filter(|(key, _)| !["last_tick", "tended_at", "fullness", "fun", "energy"].contains(&key.as_str())) {
        assert_eq!(&frozen.0[key], value, "{key}");
    }

    // An older app looks for it in the Meadow, and in the album it is at home.
    let meadow = server.get(&token, "meadow").await;
    assert_eq!(meadow["pets"][0]["id"], id);
    assert!(meadow["pets"][0]["movedAt"].is_string());
    assert_eq!(server.get(&token, "album").await["pets"][0]["movedAt"], Value::Null);
    assert_eq!(server.post(&token, "action", json!({ "type": "pet" })).await.0, 409, "an old app that doesn't say which pet");

    // It stays exactly as it is while the little one lives on, also over a restart.
    set_pet(&pg, household, json!({ "egg_found_at": Utc::now() - chrono::Duration::days(3), "last_tick": Utc::now() - chrono::Duration::days(3) })).await;
    server.stop().await;
    let server = Server::start(&url, &[]).await;
    let state = server.get(&token, "state").await;
    assert_eq!((&state["stage"], &state["housemate"]), (&json!("kid"), &nibbles));
    server.post(&token, "action", json!({ "type": "clean", "pet": state["id"] })).await;
    assert_eq!(stored().await, frozen);
}

#[tokio::test]
async fn there_is_one_housemate_however_many_choose_at_once() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let home = add_household(&pg, "a", &live_pet()).await;
    let other = add_household(&pg, "b", &live_pet()).await;
    let elders = [add_elder(&pg, home, "Stella").await, add_elder(&pg, home, "Bingo").await];
    let stranger = add_elder(&pg, other, "Ada").await;
    let tokens = [servers[0].login("a", "Emil").await, servers[1].login("a", "Maja").await];
    let nibbles = active_pet(&pg, home).await.0;
    let rows = async || -> Value {
        let sql = "SELECT jsonb_agg(jsonb_build_array(id, pet, moved_to_meadow_at) ORDER BY id) FROM pets WHERE moved_to_meadow_at IS NOT NULL";
        sqlx::query_scalar(sql).fetch_one(&pg).await.unwrap()
    };
    let before = rows().await;
    let post = |i: usize, path: &str, body: Value| {
        reqwest::Client::new().post(format!("{}/api/{path}", servers[i % 2].base)).bearer_auth(&tokens[i % 2]).json(&body)
    };
    let ask = |i: usize, pet: Option<i64>, instead: Option<i64>| post(i, "housemate", json!({ "pet": pet, "insteadOf": instead }));

    for nobody in [stranger, nibbles, -1] {
        assert_eq!(ask(0, Some(nobody), None).send().await.unwrap().status(), 404);
    }
    // Two phones ask for different pets. Whoever asks for the same one again gets what they wanted.
    let asked = |i: usize| ask(i, Some(elders[i % 2]), None);
    assert_eq!(all_at_once(&pg, home, (0..6).map(asked).collect()).await, [200, 200, 200, 409, 409, 409]);
    let first = housemate(&pg, home).await.unwrap();
    let second = elders[usize::from(first == elders[0])];
    // A swap and a walk to the Meadow at once.
    let swap = vec![ask(0, Some(second), Some(first)), ask(1, None, Some(first))];
    assert_eq!(all_at_once(&pg, home, swap).await, [200, 409]);
    let now = housemate(&pg, home).await;
    let refused = ask(0, Some(first), Some(-1)).send().await.unwrap();
    assert_eq!(refused.status(), if now == Some(first) { 200 } else { 409 });
    assert_eq!(ask(0, Some(second), now).send().await.unwrap().status(), 200);
    assert_eq!(rows().await, before, "nobody changes from it");

    // A new egg: the choice was made while someone else changed who lives here.
    let egg = |i: usize, stays: bool, seen: i64| post(i, "egg", json!({ "pet": nibbles, "name": "Pip", "stays": stays, "housemate": seen }));
    for stays in [true, false] {
        assert_eq!(egg(0, stays, first).send().await.unwrap().status(), 409);
    }
    assert_eq!(all_at_once(&pg, home, vec![egg(0, true, second), egg(1, false, second)]).await, [200, 409]);
    let housemate_now = housemate(&pg, home).await;
    assert!([Some(nibbles), Some(second)].contains(&housemate_now));
    let state = servers[0].get(&tokens[0], "state").await;
    assert_eq!((&state["name"], &state["housemate"]["id"]), (&json!("Pip"), &json!(housemate_now)));

    // An older app says nothing about it, and whoever lives at home stays.
    set_pet(&pg, home, live_pet()).await;
    assert_eq!(post(0, "egg", json!({ "pet": state["id"], "name": "Kit" })).send().await.unwrap().status(), 200);
    assert_eq!(housemate(&pg, home).await, housemate_now);
    assert_eq!(housemate(&pg, other).await, None);
    assert_eq!(deadlocks(&pg).await, 0);
}

#[tokio::test]
async fn a_hug_with_the_housemate_makes_happier_once_a_day() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let home = add_household(&pg, "a", &live_pet()).await;
    let elders = [add_elder(&pg, home, "Stella").await, add_elder(&pg, home, "Bingo").await];
    let token = servers[0].login("a", "Emil").await;
    let pet = active_pet(&pg, home).await.0;
    let post = |i: usize, path: &str, body: Value| {
        reqwest::Client::new().post(format!("{}/api/{path}", servers[i % 2].base)).bearer_auth(&token).json(&body)
    };
    let hug = |i: usize| post(i, "hug", json!({ "pet": pet, "housemate": elders[0] }));
    assert_eq!(hug(0).send().await.unwrap().status(), 409, "Stella is in the Meadow");
    let come = post(0, "housemate", json!({ "pet": elders[0], "insteadOf": null }));
    assert_eq!(come.send().await.unwrap().status(), 200);

    let fun = async || active_pet(&pg, home).await.1["fun"].as_f64().unwrap();
    set_pet(&pg, home, json!({ "fun": 50.0 })).await;
    assert_eq!(all_at_once(&pg, home, (0..8).map(hug).collect()).await, [200; 8]);
    assert!((59.0..=60.0).contains(&fun().await), "once, whoever taps");
    // Nor with someone else on the same day.
    let swap = post(0, "housemate", json!({ "pet": elders[1], "insteadOf": elders[0] }));
    assert_eq!(swap.send().await.unwrap().status(), 200);
    assert_eq!(hug(0).send().await.unwrap().status(), 409);
    let other = post(1, "hug", json!({ "pet": pet, "housemate": elders[1] }));
    assert_eq!(other.send().await.unwrap().status(), 200);
    assert!((59.0..=60.0).contains(&fun().await));
    assert_eq!(diary(&pg, home, "%hug%").await, [("Emil".into(), "Nibbles and Stella had a big hug 💛".into())]);

    let back = post(0, "housemate", json!({ "pet": elders[0], "insteadOf": elders[1] }));
    assert_eq!(back.send().await.unwrap().status(), 200);
    sqlx::query("UPDATE pets SET hugged_on = hugged_on - 1").execute(&pg).await.unwrap();
    assert_eq!(hug(1).send().await.unwrap().status(), 200);
    assert!((69.0..=70.0).contains(&fun().await), "a new day");
    for way in [json!({ "asleep": true, "napping": true, "energy": 40.0 }), json!({ "stage": "egg" })] {
        set_pet(&pg, home, way.clone()).await;
        assert_eq!(hug(0).send().await.unwrap().status(), 409, "{way}");
    }
}

#[tokio::test]
async fn a_housemate_does_not_visit() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let home = add_household(&pg, "a", &live_pet()).await;
    let stella = add_elder(&pg, home, "Stella").await;
    let token = server.login("a", "Emil").await;
    let come = async || server.post(&token, "housemate", json!({ "pet": stella, "insteadOf": null })).await.1;
    // On a visit when it is asked to come home, and sent on one by an older server after that.
    for already_home in [false, true] {
        let visit = json!({ "visitor": stella, "until": Utc::now() + chrono::Duration::hours(1), "opened": false });
        set_pet(&pg, home, json!({ "visit": visit })).await;
        let state = if already_home { server.get(&token, "state").await } else { come().await };
        assert_eq!((&state["visitor"], &state["housemate"]["name"]), (&Value::Null, &json!("Stella")));
        assert_eq!(state["presentFrom"], "Stella", "what it brought is still there");
        let before = written(&pg, home).await;
        server.get(&token, "state").await;
        assert_eq!(written(&pg, home).await, before, "that is saved once");
        assert_eq!(server.post(&token, "present", json!({})).await.0, 200);
    }
    set_pet(&pg, home, json!({ "visit": null })).await;
    long_downtime(&pg, home).await;
    assert_eq!(server.get(&token, "state").await["presentFrom"], Value::Null);
    // From the Meadow it does.
    assert_eq!(server.post(&token, "housemate", json!({ "pet": null, "insteadOf": stella })).await.1["housemate"], Value::Null);
    long_downtime(&pg, home).await;
    assert_eq!(server.get(&token, "state").await["presentFrom"], "Stella");
}

/// Every field that any endpoint returns about another household. Whoever adds one has to add it here, and think about it.
#[tokio::test]
async fn friends_see_only_a_name_a_look_and_a_household() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (homes, [emil, berta]) = two_homes(&server, &pg).await;
    // Things about Pip's home that can be searched for.
    let private = json!({ "energy": 77.7, "favourite_food": "peanut", "favourite_known": true });
    set_pet(&pg, homes[1], private).await;
    sqlx::query("UPDATE households SET code = 'code-of-skovvejen' WHERE id = $1").bind(homes[1]).execute(&pg).await.unwrap();

    let key = friend_key(&pg, homes[1]).await;
    let link = server.post(&emil, "friends/check", json!({ "key": key })).await.1;
    assert_eq!(link, json!({ "name": "Skovvejen", "is": "new" }));
    let befriended = server.post(&emil, "friends", json!({ "key": key })).await.1;
    let id: String = sqlx::query_scalar("SELECT id FROM friendships").fetch_one(&pg).await.unwrap();
    let own = friend_key(&pg, homes[0]).await;
    let expected = json!({ "key": own, "friends": [{ "id": id, "name": "Skovvejen" }], "requests": [], "ask": false });
    assert_eq!((&befriended, &server.get(&emil, "friends").await), (&expected, &expected));

    // Who lives at home with Pip is nobody else's business.
    let grandpa = add_elder(&pg, homes[1], "Grandpa").await;
    assert_eq!(server.post(&berta, "housemate", json!({ "pet": grandpa, "insteadOf": null })).await.0, 200);

    // A real visit, not one that the test wrote, and made to last.
    long_downtime(&pg, homes[0]).await;
    server.get(&emil, "state").await;
    let sql = "UPDATE friend_visits SET until = now() + interval '1 hour' WHERE household_id = $1";
    assert_eq!(sqlx::query(sql).bind(homes[0]).execute(&pg).await.unwrap().rows_affected(), 1);
    let visitor = json!({
        "id": 0, "name": "Pip", "from": "Skovvejen", "stage": "adult", "form": "chonky", "secretForm": "starry", "fur": "midnight",
        "patch": null
    });
    let hammi = active_pet(&pg, homes[0]).await.0;
    let state = server.get(&emil, "state").await;
    let hugged = server.post(&emil, "hug", json!({ "pet": hammi })).await.1;
    let acted = server.post(&emil, "action", json!({ "type": "clean" })).await.1;
    assert_eq!((&state["visitor"], &hugged["visitor"], &acted["state"]["visitor"]), (&visitor, &visitor, &visitor));
    let fields = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(fields(&state), fields(&hugged), "a hug doesn't say what it did for Pip");

    sqlx::query("UPDATE friend_visits SET until = now() - interval '1 second'").execute(&pg).await.unwrap();
    let after = server.get(&emil, "state").await;
    assert_eq!((&after["visitor"], &after["presentFrom"]), (&Value::Null, &json!("Pip")));
    let present = server.post(&emil, "present", json!({})).await.1;
    let mut seen = vec![link, befriended, state, hugged, acted, after, present];
    for path in ["state", "treasures", "household", "meadow", "album", "friends"] {
        seen.push(server.get(&emil, path).await);
    }
    assert_eq!(server.get(&emil, "album").await["pets"].as_array().unwrap().len(), 1);
    assert_eq!(server.get(&emil, "meadow").await["pets"], json!([]));
    let start_key = server.get(&berta, "household").await["startKey"].as_str().unwrap().to_string();
    let seen = Value::from(seen).to_string();
    for secret in ["Berta", "Grandpa", "code-of-skovvejen", "77.7", "peanut", &start_key, &key] {
        assert!(!seen.contains(secret), "{secret} in {seen}");
    }

    // Pip's home hears where Pip was, and of no person there.
    time_to_go_home(&pg).await;
    let theirs = server.get(&berta, "state").await.to_string() + &server.get(&berta, "friends").await.to_string();
    assert!(theirs.contains("Pip went to see Hammi at Home") && theirs.contains("Pip and Hammi had a big hug"), "{theirs}");
    assert!(!theirs.contains("Emil"), "{theirs}");
    // The other pet's id opens nothing.
    let pip = active_pet(&pg, homes[1]).await.0;
    assert_eq!(server.post(&emil, "hug", json!({ "pet": pip })).await.0, 409);
}

#[tokio::test]
async fn names_from_another_household_are_cleaned_up() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let (homes, [emil, _]) = two_homes(&server, &pg).await;
    make_friends(&pg, homes[0], homes[1]).await;
    // As if they had got past the checks.
    let sql = "UPDATE households SET name = $2 WHERE id = $1";
    sqlx::query(sql).bind(homes[1]).bind("\u{202E}evil\u{2066} na\u{200B}me").execute(&pg).await.unwrap();
    set_pet(&pg, homes[1], json!({ "name": format!("P\u{202E}i{}p", "\u{301}".repeat(9)) })).await;
    long_downtime(&pg, homes[0]).await;
    assert_eq!(server.get(&emil, "state").await["presentFrom"], "Pi\u{301}\u{301}p");
    assert_eq!(diary(&pg, homes[0], "%came by%").await[0].1, "Pi\u{301}\u{301}p came by from evil name to see Hammi 🌼");
    assert_eq!(server.get(&emil, "friends").await["friends"][0]["name"], "evil name");
}

#[tokio::test]
async fn friends_visiting_each_other_under_load_never_wait_forever() {
    let (url, pg) = database().await;
    let servers = [Server::start(&url, &[]).await, Server::start(&url, &[]).await];
    let (homes, tokens) = two_homes(&servers[0], &pg).await;
    let end = std::time::Instant::now() + Duration::from_secs(8);
    let calls = Arc::new(AtomicUsize::new(0));
    let visits = [Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0))];
    let mut tasks = tokio::task::JoinSet::new();
    for home in 0..2 {
        // Both pets keep having days to catch up on, so they keep visiting each other at the same time.
        let (pool, me, other) = (pg.clone(), homes[home], homes[1 - home]);
        let seen = visits[home].clone();
        tasks.spawn(async move {
            while std::time::Instant::now() < end {
                make_friends(&pool, me, other).await;
                let sql = "UPDATE friend_visits SET opened = true, until = until - interval '90 days'
                           WHERE household_id = $1 AND until > now() - interval '90 days'";
                let new = sqlx::query(sql).bind(me).execute(&pool).await.unwrap().rows_affected();
                seen.fetch_add(new as usize, Ordering::Relaxed);
                set_pet(&pool, me, json!({ "last_tick": Utc::now() - chrono::Duration::days(4), "visit": null })).await;
                time_to_go_home(&pool).await;
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        });
        let pet = active_pet(&pg, homes[home]).await.0;
        let elders = [add_elder(&pg, homes[home], "Stella").await, add_elder(&pg, homes[home], "Bingo").await];
        for i in 0..8 {
            let (pool, calls, base, token) = (pg.clone(), calls.clone(), servers[(home + i) % 2].base.clone(), tokens[home].clone());
            tasks.spawn(async move {
                let client = reqwest::Client::new();
                let cuddle = format!("meadow/{}/cuddle", elders[0]);
                while std::time::Instant::now() < end {
                    // Leaves the other tests some of the database.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    let (path, body) = match i {
                        0 => ("hug", json!({ "pet": pet })),
                        1 => ("action", json!({ "type": "clean" })),
                        2 => ("present", json!({})),
                        3 => ("friends", json!({ "key": friend_key(&pool, other).await })),
                        4 => ("housemate", json!({ "pet": elders[rand::random_range(0..2)], "insteadOf": housemate(&pool, me).await })),
                        5 => ("hug", json!({ "pet": pet, "housemate": housemate(&pool, me).await })),
                        6 => (cuddle.as_str(), json!({})),
                        _ => {
                            let id: Option<String> =
                                sqlx::query_scalar("SELECT id FROM friendships").fetch_optional(&pool).await.unwrap();
                            ("friends/end", json!({ "id": id.unwrap_or("none".into()) }))
                        }
                    };
                    let req = client.post(format!("{base}/api/{path}")).bearer_auth(&token).json(&body);
                    let status = req.send().await.unwrap().status();
                    assert!(status.as_u16() < 500, "{path}: {status}");
                    calls.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    }
    while let Some(done) = tasks.join_next().await {
        done.unwrap();
    }
    println!("{visits:?} visits, {calls:?} calls");
    assert!(visits.iter().all(|n| n.load(Ordering::Relaxed) > 0), "{visits:?} visits, {calls:?} calls");
    assert_eq!(deadlocks(&pg).await, 0);
    let log = servers[0].log() + &servers[1].log();
    assert!(!log.contains("ERROR") && !log.contains("deadlock"), "{log}");
}

#[tokio::test]
async fn one_busy_household_leaves_room_for_the_others() {
    let (url, pg) = database().await;
    // Ten game minutes a second, so that the ticker comes by all the time.
    let server = Server::start(&url, &[("HAMMI_SPEED", "600")]).await;
    let busy = add_household(&pg, "a", &adult(Utc::now())).await;
    add_household(&pg, "b", &adult(Utc::now())).await;
    // Nobody uses this one, so only the ticker brings its pet up to date.
    let quiet = add_household(&pg, "c", &adult(Utc::now())).await;
    let friend = json!({ "key": friend_key(&pg, quiet).await });
    let (a, b) = (server.login("a", "Emil").await, server.login("b", "Maja").await);
    let flood = |count: usize, path: &str, body: Value| {
        let mut all = tokio::task::JoinSet::new();
        for _ in 0..count {
            let req = reqwest::Client::new().post(format!("{}/api/{path}", server.base)).bearer_auth(&a).json(&body);
            all.spawn(async move {
                let res = req.send().await.unwrap();
                (res.status().as_u16(), res.text().await.unwrap())
            });
        }
        all
    };
    // The ticker may have come by between a household and its pet being added.
    let log_before = server.log().len();
    let last_tick = async || -> DateTime<Utc> {
        let tick: String = sqlx::query_scalar("SELECT pet->>'last_tick' FROM pets WHERE household_id = $1").bind(quiet).fetch_one(&pg).await.unwrap();
        time(&tick)
    };

    // How long someone else waits meanwhile. The ticker gets round too.
    let before = last_tick().await;
    let mut all = flood(300, "action", json!({ "type": "pet" }));
    let mut slowest = Duration::ZERO;
    while !all.is_empty() {
        let since = std::time::Instant::now();
        server.get(&b, "state").await;
        slowest = slowest.max(since.elapsed());
        while all.try_join_next().is_some() {}
    }
    println!("slowest answer for the other household: {slowest:?}");
    while last_tick().await <= before {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // While nothing moves in one household, only so many of its requests wait, and nobody else notices.
    let pet = active_pet(&pg, busy).await.0;
    let (locks_pet, locks_home) =
        ("SELECT 1 FROM pets WHERE household_id = $1 FOR UPDATE", "SELECT 1 FROM households WHERE id = $1 FOR UPDATE");
    let requests = [
        (locks_pet, "action", json!({ "type": "pet" }), 200),
        (locks_pet, "hug", json!({ "pet": pet }), 409),
        (locks_home, "friends", friend, 200),
        (locks_home, "friends/end", json!({ "id": "nobody" }), 200),
    ];
    for (lock, path, body, answer) in requests {
        let mut hold = pg.begin().await.unwrap();
        sqlx::query(lock).bind(busy).execute(&mut *hold).await.unwrap();
        let mut all = flood(40, path, body);
        for _ in 0..8 {
            let (status, text) = all.join_next().await.unwrap().unwrap();
            assert!(status == 429 && text.contains("all at once"), "{path}: {status} {text}");
        }
        assert_eq!(server.get(&b, "state").await["name"], "Nibbles");
        hold.commit().await.unwrap();
        let rest = all.join_all().await;
        assert!(rest.iter().all(|(status, _)| *status == answer), "{path}: {rest:?}");
    }
    let log = &server.log()[log_before..];
    assert!(!log.contains("tick failed") && !log.contains("timed out"), "{log}");
}

#[tokio::test]
async fn a_busy_family_is_never_refused() {
    let (url, pg) = database().await;
    let server = Server::start(&url, &[]).await;
    let homes = [add_household(&pg, "a", &adult(Utc::now())).await, add_household(&pg, "b", &adult(Utc::now())).await];
    make_friends(&pg, homes[0], homes[1]).await;
    let_visit(&pg, homes).await;
    let pet = active_pet(&pg, homes[0]).await.0;
    let friend = friend_key(&pg, homes[1]).await;
    // Six phones that open the app at the same moment, look again, double tap and hug the visitor, much faster than people do.
    let mut phones = tokio::task::JoinSet::new();
    for i in 0..6 {
        let (token, base, friend) = (server.login("a", &format!("Member {i}")).await, server.base.clone(), friend.clone());
        phones.spawn(async move {
            let client = reqwest::Client::new();
            let post = |path: &str, body: Value| client.post(format!("{base}/api/{path}")).bearer_auth(&token).json(&body).send();
            for _ in 0..20 {
                let tap = json!({ "type": "pet" });
                let sub = json!({ "endpoint": format!("https://fcm.googleapis.com/{i}"), "keys": { "p256dh": "p", "auth": "a" } });
                let state = client.get(format!("{base}/api/state")).bearer_auth(&token).send();
                let (a, b, c, d) = tokio::join!(state, post("action", tap.clone()), post("action", tap), post("push/subscribe", sub));
                let hug = || post("hug", json!({ "pet": pet }));
                let friends = client.get(format!("{base}/api/friends")).bearer_auth(&token).send();
                let (e, f, g, h) = tokio::join!(hug(), hug(), friends, post("friends", json!({ "key": friend })));
                for res in [a, b, c, d, e, f, g, h] {
                    let status = res.unwrap().status();
                    assert!(status.is_success(), "{status}");
                }
            }
        });
    }
    phones.join_all().await;
}
