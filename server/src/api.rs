use std::time::Instant;

use axum::{
    extract::{FromRequestParts, State},
    http::{request::Parts, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::codes::Address;
use crate::db::{self, Event, Household, Member, PushSub, Treasure, World};
use crate::game::{Action, ActionKind, Food, Form, Game, Mood, Stage};
use crate::{gifts, Shared};

pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/code", post(check_code))
        .route("/api/login", post(login))
        .route("/api/household", get(get_household).post(rename_household))
        .route("/api/state", get(get_state))
        .route("/api/action", post(action))
        .route("/api/rename", post(rename))
        .route("/api/gift", post(gift))
        .route("/api/treasures", get(treasures))
        .route("/api/push/key", get(push_key))
        .route("/api/push/subscribe", post(subscribe))
        .route("/api/push/unsubscribe", post(unsubscribe))
        .with_state(state)
}

pub struct ApiError(StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!("{e:#}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "something went wrong".into())
    }
}

fn bad_request(msg: &str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

type ApiResult<T> = Result<T, ApiError>;

async fn health(State(s): State<Shared>) -> Result<&'static str, StatusCode> {
    sqlx::query("SELECT 1").execute(&s.pool).await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok("ok")
}

/// The logged-in player, from the bearer token.
impl FromRequestParts<Shared> for Member {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, Self::Rejection> {
        let unauthorized = || ApiError(StatusCode::UNAUTHORIZED, "please log in".into());
        let token = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(unauthorized)?;
        let member = db::member_by_token(&state.pool, token).await?.ok_or_else(unauthorized)?;
        state.guesses.logged_in(Address::of(&parts.headers));
        Ok(member)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PetView {
    name: String,
    stage: Stage,
    form: Option<Form>,
    hatches_at: Option<DateTime<Utc>>,
    age_days: f64,
    fullness: u8,
    fun: u8,
    energy: u8,
    poops: u8,
    asleep: bool,
    /// Woken up past its sleep: awake but yawny.
    groggy: bool,
    lights_off: bool,
    mood: Mood,
    server_time: DateTime<Utc>,
    events: Vec<Event>,
    wish: Option<ActionKind>,
    celebration: Option<Celebration>,
    gift_available: bool,
    favourite_food: Option<Food>,
}

#[derive(Serialize)]
struct Celebration {
    kind: &'static str,
    text: String,
}

async fn view(w: &mut World, member_id: i64) -> ApiResult<PetView> {
    let gift_available = w.pet.stage != Stage::Egg && !w.gift_claimed(member_id).await?;
    let events = w.recent_events().await?;
    let (p, now) = (&w.pet, w.now);
    Ok(PetView {
        wish: p.wish.map(|w| w.kind),
        favourite_food: p.favourite_food.filter(|_| p.favourite_known),
        celebration: p.celebration(now, w.tz, &w.special_days).map(|(kind, text)| Celebration { kind, text }),
        gift_available,
        name: p.name.clone(),
        stage: p.stage,
        form: p.form,
        hatches_at: p.hatches_at(),
        age_days: p.hatched_at.map_or(0.0, |h| (now - h).num_seconds().max(0) as f64 / 86_400.0),
        fullness: p.fullness.round() as u8,
        fun: p.fun.round() as u8,
        energy: p.energy.round() as u8,
        poops: p.poops,
        asleep: p.asleep,
        groggy: p.groggy_since.is_some(),
        lights_off: p.lights_off,
        mood: p.mood(),
        server_time: now,
        events,
    })
}

/// Trimmed input. Postgres can't store NUL, and no name or passcode needs any other control character.
fn clean_text<'a>(what: &str, raw: &'a str) -> ApiResult<&'a str> {
    let text = raw.trim();
    if text.chars().any(char::is_control) {
        return Err(bad_request(&format!("That {what} has a character in it that Hammi can't read. Try typing it again.")));
    }
    Ok(text)
}

pub fn clean_name(raw: &str, max: usize) -> ApiResult<String> {
    let name = clean_text("name", raw)?;
    if name.is_empty() || name.chars().count() > max {
        return Err(bad_request(&format!("Pick a name of 1 to {max} characters.")));
    }
    Ok(name.to_string())
}

pub const HOUSEHOLD_NAME_MAX: usize = 32;

/// The household with this code, unless there have been too many wrong ones.
async fn enter(s: &Shared, headers: &HeaderMap, code: &str) -> ApiResult<Household> {
    let code = clean_text("code", code)?;
    let from = Address::of(headers);
    let too_many = || {
        let text = "That's a lot of tries! Take a little break and try again in ten minutes.";
        ApiError(StatusCode::TOO_MANY_REQUESTS, text.into())
    };
    if !s.guesses.allow(from, Instant::now()) {
        return Err(too_many());
    }
    let found = db::household_by_code(&s.pool, code).await?;
    // Asked again, because other tries may have been answered meanwhile.
    let allowed = if found.is_some() { s.guesses.allow(from, Instant::now()) } else { s.guesses.wrong(from, Instant::now()) };
    if !allowed {
        return Err(too_many());
    }
    found.ok_or(ApiError(StatusCode::UNAUTHORIZED, "that's not a code we know".into()))
}

#[derive(Deserialize)]
struct CodeReq {
    code: String,
}

#[derive(Serialize)]
struct CodeRes {
    #[serde(flatten)]
    household: Household,
    members: Vec<String>,
}

async fn check_code(State(s): State<Shared>, headers: HeaderMap, Json(req): Json<CodeReq>) -> ApiResult<Json<CodeRes>> {
    let household = enter(&s, &headers, &req.code).await?;
    let members = db::members(&s.pool, household.id).await?.into_iter().map(|(_, name)| name).collect();
    Ok(Json(CodeRes { household, members }))
}

async fn get_household(State(s): State<Shared>, who: Member) -> ApiResult<Json<Household>> {
    Ok(Json(db::household(&s.pool, who.household_id).await?))
}

async fn rename_household(State(s): State<Shared>, who: Member, Json(req): Json<RenameReq>) -> ApiResult<Json<Household>> {
    let name = clean_name(&req.name, HOUSEHOLD_NAME_MAX)?;
    Ok(Json(db::rename_household(&s.pool, who.household_id, &name).await?))
}

#[derive(Deserialize)]
struct LoginReq {
    passcode: String,
    name: String,
}

#[derive(Serialize)]
struct LoginRes {
    token: String,
    name: String,
}

async fn login(State(s): State<Shared>, headers: HeaderMap, Json(req): Json<LoginReq>) -> ApiResult<Json<LoginRes>> {
    let household = enter(&s, &headers, &req.passcode).await?;
    let name = clean_name(&req.name, 24)?;
    let token = hex::encode(rand::random::<[u8; 32]>());
    let mut w = World::open(&s.pool, &s.clock, household.id).await?;
    let name = w.create_session(&token, &name).await?;
    if w.pet.find_egg(w.now) {
        w.add_event(w.now, &name, &format!("{name} found a little egg 🥚")).await?;
    }
    w.commit().await?;
    Ok(Json(LoginRes { token, name }))
}

async fn get_state(State(s): State<Shared>, who: Member) -> ApiResult<Json<PetView>> {
    let mut w = World::open(&s.pool, &s.clock, who.household_id).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

#[derive(Deserialize)]
struct ActionReq {
    #[serde(rename = "type")]
    kind: ActionKind,
    #[serde(default)]
    won: u8,
    #[serde(default)]
    game: Game,
    food: Option<Food>,
}

#[derive(Serialize)]
struct ActionRes {
    state: PetView,
    reaction: &'static str,
}

async fn action(State(s): State<Shared>, who: Member, Json(req): Json<ActionReq>) -> ApiResult<Json<ActionRes>> {
    if let Some(food) = req.food {
        let fits = match req.kind {
            ActionKind::Meal => food.is_meal(),
            ActionKind::Snack => !food.is_meal(),
            _ => false,
        };
        if !fits {
            return Err(bad_request("that food doesn't go with that action"));
        }
    }
    let mut w = World::open(&s.pool, &s.clock, who.household_id).await?;
    if matches!(req.kind, ActionKind::Meal | ActionKind::Snack) {
        w.pet.ensure_favourite(rand::random::<f64>());
    }
    let action = Action { kind: req.kind, won: req.won, game: req.game, food: req.food };
    let outcome = w.pet.act(action, rand::random_range(60..=120), w.now);
    if let Some(log) = &outcome.log {
        w.add_or_merge_event(&who.name, &format!("{} {log}", who.name)).await?;
    }
    if let Some(discovery) = &outcome.discovery {
        w.add_event(w.now, &who.name, &format!("{} {discovery}", who.name)).await?;
    }
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(ActionRes { state, reaction: outcome.reaction }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GiftRes {
    item: &'static str,
    is_new: bool,
    state: PetView,
}

async fn gift(State(s): State<Shared>, who: Member) -> ApiResult<Json<GiftRes>> {
    let mut w = World::open(&s.pool, &s.clock, who.household_id).await?;
    if w.pet.stage == Stage::Egg {
        return Err(ApiError(StatusCode::CONFLICT, "Hammi hasn't hatched yet".into()));
    }
    let found: Vec<String> = db::treasures(&mut *w.tx, who.household_id).await?.into_iter().map(|t| t.item).collect();
    let item = gifts::pick(&found, &mut || rand::random::<f64>());
    let Some(is_new) = w.claim_gift(who.id, item).await? else {
        return Err(ApiError(StatusCode::CONFLICT, "already opened today's gift".into()));
    };
    let text = format!("{} found {} for {}", w.pet.name, gifts::pretty_name(item), who.name);
    w.add_event(w.now, &who.name, &text).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(GiftRes { item, is_new, state }))
}

#[derive(Serialize)]
struct TreasuresRes {
    items: Vec<Treasure>,
}

async fn treasures(State(s): State<Shared>, who: Member) -> ApiResult<Json<TreasuresRes>> {
    Ok(Json(TreasuresRes { items: db::treasures(&s.pool, who.household_id).await? }))
}

#[derive(Deserialize)]
struct RenameReq {
    name: String,
}

async fn rename(State(s): State<Shared>, who: Member, Json(req): Json<RenameReq>) -> ApiResult<Json<PetView>> {
    let name = clean_name(&req.name, 16)?;
    let mut w = World::open(&s.pool, &s.clock, who.household_id).await?;
    let old = std::mem::replace(&mut w.pet.name, name.clone());
    w.add_event(w.now, &who.name, &format!("{} renamed {old} to {name}", who.name)).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PushKey {
    public_key: String,
}

async fn push_key(State(s): State<Shared>) -> ApiResult<Json<PushKey>> {
    let pusher = s.pusher.as_ref().ok_or(ApiError(StatusCode::NOT_FOUND, "push is not configured".into()))?;
    Ok(Json(PushKey { public_key: pusher.public_key.clone() }))
}

#[derive(Deserialize)]
struct SubscribeReq {
    endpoint: String,
    keys: SubscribeKeys,
}

#[derive(Deserialize)]
struct SubscribeKeys {
    p256dh: String,
    auth: String,
}

async fn subscribe(State(s): State<Shared>, who: Member, Json(req): Json<SubscribeReq>) -> ApiResult<StatusCode> {
    if !req.endpoint.starts_with("https://") {
        return Err(bad_request("endpoint must be https"));
    }
    let sub = PushSub { endpoint: req.endpoint, p256dh: req.keys.p256dh, auth: req.keys.auth };
    db::upsert_push_sub(&s.pool, &who, &sub).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct UnsubscribeReq {
    endpoint: String,
}

async fn unsubscribe(State(s): State<Shared>, who: Member, Json(req): Json<UnsubscribeReq>) -> ApiResult<StatusCode> {
    db::delete_push_sub(&s.pool, who.household_id, &req.endpoint).await?;
    Ok(StatusCode::NO_CONTENT)
}
