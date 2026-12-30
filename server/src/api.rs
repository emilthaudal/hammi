use std::time::{Duration, Instant};

use axum::{
    extract::{FromRequestParts, Path, State},
    http::{request::Parts, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use crate::codes::Address;
use crate::db::{self, Decoration, Event, Guest, Household, Member, PushSub, Start, Treasure, Turn, World};
use crate::friends::{self, Friends};
use crate::game::{Action, ActionKind, Food, Form, Fur, Game, Mood, Pet, SecretForm, Stage, SITTER};
use crate::{gifts, push, Shared};

pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/code", post(check_code))
        .route("/api/login", post(login))
        .route("/api/start", post(start))
        .route("/api/start/check", post(check_start))
        .route("/api/household", get(get_household).post(rename_household))
        .route("/api/state", get(get_state))
        .route("/api/action", post(action))
        .route("/api/back", post(back))
        .route("/api/sitter", post(call_sitter))
        .route("/api/rename", post(rename))
        .route("/api/gift", post(gift))
        .route("/api/present", post(open_present))
        .route("/api/hug", post(hug))
        .route("/api/treasures", get(treasures))
        .route("/api/egg", post(accept_egg))
        // An older server would overlook `stays` in the one above, and must refuse this instead.
        .route("/api/egg/start", post(accept_egg))
        .route("/api/housemate", post(change_housemate))
        .route("/api/album", get(album))
        .route("/api/meadow", get(meadow))
        .route("/api/meadow/{id}", get(meadow_diary))
        .route("/api/meadow/{id}/cuddle", post(meadow_cuddle))
        .route("/api/decorate", post(decorate))
        .route("/api/friends", get(get_friends).post(befriend))
        .route("/api/friends/check", post(check_friend))
        .route("/api/friends/ask", post(ask_friend))
        .route("/api/friends/answer", post(answer_friend))
        .route("/api/friends/end", post(end_friendship))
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

fn conflict(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::CONFLICT, msg.into())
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
        // Anyone with a start link can log in to a household they started, so only the others say something about an address.
        if !member.started {
            state.guesses.logged_in(Address::of(&parts.headers));
        }
        Ok(member)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PetView {
    id: i64,
    name: String,
    stage: Stage,
    form: Option<Form>,
    /// Shown instead of `form`. Older versions of the app don't know it and show `form`.
    secret_form: Option<SecretForm>,
    /// None in an egg, and for a pet from before there were colours.
    fur: Option<Fur>,
    /// What it has from someone in the Meadow, once it shows: a patch in this colour, or the habit of this form.
    patch: Option<Fur>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    grey_patch: bool,
    habit: Option<Form>,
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
    /// A new egg is waiting, whenever the household wants it.
    egg_offered: bool,
    /// Who is here right now.
    visitor: Option<Visitor>,
    /// A former pet that lives here too. Older versions of the app don't know it, and find it in the Meadow.
    housemate: Option<PetCard>,
    /// The name of a visitor whose present is still waiting for someone to open it.
    present_from: Option<String>,
    /// Who looks after the pet while everyone is away. Time stands still for it until someone does something.
    sitter: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Visitor {
    FromMeadow(PetCard),
    /// `id` is always 0. The pet's real one is nobody's business, and an older version of the app needs a number.
    Friend {
        id: i64,
        #[serde(flatten)]
        guest: Guest,
    },
}

#[derive(Serialize)]
struct Celebration {
    kind: &'static str,
    text: String,
}

async fn view(w: &mut World, member_id: i64) -> ApiResult<PetView> {
    let gift_available = w.pet.stage != Stage::Egg && !w.gift_claimed(member_id).await?;
    let events = w.recent_events().await?;
    let visitor = match w.pet.visitor(w.now) {
        Some(id) => pet_card(id, w.elder(id).await?, None).map(Visitor::FromMeadow),
        None => w.guest.clone().filter(|_| w.pet.friend_is_here(w.now)).map(|guest| Visitor::Friend { id: 0, guest }),
    };
    let housemate = match w.housemate {
        Some(id) => pet_card(id, w.elder(id).await?, None),
        None => None,
    };
    let present_from = w.present_from().await?;
    let (p, now) = (&w.pet, w.now);
    Ok(PetView {
        id: w.pet_id,
        egg_offered: p.offers_egg(now),
        visitor,
        housemate,
        present_from,
        sitter: p.sitter_since.map(|_| SITTER),
        wish: p.wish.map(|w| w.kind),
        favourite_food: p.favourite_food.filter(|_| p.favourite_known),
        celebration: p.celebration(now, w.tz, &w.special_days).map(|(kind, text)| Celebration { kind, text }),
        gift_available,
        name: p.name.clone(),
        stage: p.stage,
        form: p.form,
        secret_form: p.secret_form,
        fur: p.fur.filter(|_| p.stage != Stage::Egg),
        patch: p.patch(),
        grey_patch: p.grey_patch(),
        habit: p.habit(),
        hatches_at: p.hatches_at(),
        age_days: p.age(now).map_or(0.0, |age| age.num_seconds().max(0) as f64 / 86_400.0),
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

/// Characters that show nothing: spaces, Unicode's "default ignorable" ones and the empty Braille pattern.
pub fn invisible(c: char) -> bool {
    c.is_whitespace()
        || matches!(c,
            '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}'..='\u{1160}' | '\u{17B4}'..='\u{17B5}' | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFF8}' | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

/// `what` is what to call it in an error, "name" or longer.
pub fn clean_name(what: &str, raw: &str, max: usize) -> ApiResult<String> {
    let name = clean_text(what, raw)?;
    if name.chars().all(invisible) || name.chars().count() > max {
        return Err(bad_request(&format!("Pick a {what} of 1 to {max} characters.")));
    }
    Ok(name.to_string())
}

/// Wait for the household's turn. Whatever locks something of a household needs one before it takes a connection.
/// Only ever the turn of whoever is asking, also for something between two households: with two, each could wait for the other.
async fn turn(s: &Shared, household_id: i64) -> ApiResult<Turn> {
    s.turns.take(household_id).await.ok_or_else(|| {
        let text = "That's a lot all at once! Try again in a moment.";
        ApiError(StatusCode::TOO_MANY_REQUESTS, text.into())
    })
}

/// The household's pet, once it is this request's turn.
async fn open_world(s: &Shared, household_id: i64) -> ApiResult<World> {
    let turn = turn(s, household_id).await?;
    let mut w = World::open(&s.pool, &s.clock, household_id).await?;
    w.turn = Some(turn);
    Ok(w)
}

/// The household's pet, for someone who is here to do something with it. If the sitter was here, she goes home.
async fn tend(s: &Shared, who: &Member) -> ApiResult<World> {
    let mut w = open_world(s, who.household_id).await?;
    w.tended(&who.name).await?;
    Ok(w)
}

pub const HOUSEHOLD_NAME_MAX: usize = 32;
const MEMBER_NAME_MAX: usize = 24;

/// The household with this code, unless there have been too many wrong ones.
async fn enter(s: &Shared, headers: &HeaderMap, code: &str) -> ApiResult<Household> {
    guarded(s, headers, db::household_by_code(&s.pool, clean_text("code", code)?)).await
}

/// What `look` finds with a code or key, unless there have been too many wrong ones.
async fn guarded<T>(s: &Shared, headers: &HeaderMap, look: impl Future<Output = anyhow::Result<Option<T>>>) -> ApiResult<T> {
    let from = Address::of(headers);
    let too_many = || {
        let text = "That's a lot of tries! Take a little break and try again in ten minutes.";
        ApiError(StatusCode::TOO_MANY_REQUESTS, text.into())
    };
    if !s.guesses.allow(from, Instant::now()) {
        return Err(too_many());
    }
    let found = look.await?;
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
    name: String,
    code: String,
    members: Vec<String>,
}

async fn check_code(State(s): State<Shared>, headers: HeaderMap, Json(req): Json<CodeReq>) -> ApiResult<Json<CodeRes>> {
    let household = enter(&s, &headers, &req.code).await?;
    let members = db::members(&s.pool, household.id).await?.into_iter().map(|(_, name)| name).collect();
    Ok(Json(CodeRes { name: household.name, code: household.code, members }))
}

async fn get_household(State(s): State<Shared>, who: Member) -> ApiResult<Json<Household>> {
    Ok(Json(db::household(&s.pool, who.household_id).await?))
}

async fn rename_household(State(s): State<Shared>, who: Member, Json(req): Json<RenameReq>) -> ApiResult<Json<Household>> {
    let name = clean_name("name", &req.name, HOUSEHOLD_NAME_MAX)?;
    let _turn = turn(&s, who.household_id).await?;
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
    let name = clean_name("name", &req.name, MEMBER_NAME_MAX)?;
    let token = hex::encode(rand::random::<[u8; 32]>());
    let w = open_world(&s, household.id).await?;
    sign_in(w, token, &name).await
}

async fn sign_in(mut w: World, token: String, name: &str) -> ApiResult<Json<LoginRes>> {
    let Some(name) = w.create_session(&token, name).await? else {
        let text = format!("This household is full: {} people live here already.", db::MEMBERS);
        return Err(bad_request(&text));
    };
    if w.pet.find_egg(w.now) {
        w.add_event(w.now, &name, &format!("{name} found a little egg 🥚")).await?;
    }
    w.commit().await?;
    Ok(Json(LoginRes { token, name }))
}

#[derive(Deserialize)]
struct StartReq {
    key: String,
    /// 32 random bytes in hex, picked by the app, to log in with. Asking again with the same token starts nothing new.
    token: String,
    household: String,
    name: String,
    egg: String,
    tz: Option<String>,
}

fn too_many_starts() -> ApiError {
    let text = "So many new hamsters today! The nest is empty for now. Try again tomorrow.";
    ApiError(StatusCode::TOO_MANY_REQUESTS, text.into())
}

#[derive(Deserialize)]
struct CheckStartReq {
    key: String,
}

/// Whether a start link works, before anyone fills in names. A wrong key counts as in `start`.
async fn check_start(State(s): State<Shared>, headers: HeaderMap, Json(req): Json<CheckStartReq>) -> ApiResult<StatusCode> {
    let key = clean_text("link", &req.key)?;
    guarded(&s, &headers, db::household_by_start_key(&s.pool, key)).await?;
    if db::may_start(&s.pool, key).await? { Ok(StatusCode::NO_CONTENT) } else { Err(too_many_starts()) }
}

/// How long a start may wait for the ones before it.
const START_PATIENCE: Duration = Duration::from_secs(2);

/// Start a new household with the key from someone's link, and log in to it.
async fn start(State(s): State<Shared>, headers: HeaderMap, Json(req): Json<StartReq>) -> ApiResult<Json<LoginRes>> {
    let key = clean_text("link", &req.key)?;
    if hex::decode(&req.token).map_or(0, |t| t.len()) != 32 {
        return Err(bad_request("That didn't work. Open the link again."));
    }
    let household = clean_name("name for your household", &req.household, HOUSEHOLD_NAME_MAX)?;
    let name = clean_name("name for yourself", &req.name, MEMBER_NAME_MAX)?;
    let egg = clean_name("name for your hamster", &req.egg, PET_NAME_MAX)?;
    let tz = req.tz.and_then(|tz| tz.parse().ok()).unwrap_or(Tz::Europe__Copenhagen);
    guarded(&s, &headers, db::household_by_start_key(&s.pool, key)).await?;
    // Wait for our turn here, not in the database: everyone waiting there would hold on to a connection.
    let Ok(turn) = timeout(START_PATIENCE, s.starting.lock()).await else {
        let text = "The nest is very busy right now. Try again in a moment.";
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, text.into()));
    };
    let res = match db::start_household(&s.pool, &s.clock, key, &req.token, &household, tz, egg).await? {
        Start::New(w) => sign_in(*w, req.token, &name).await,
        Start::Before(name) => Ok(Json(LoginRes { token: req.token, name })),
        Start::TooMany => Err(too_many_starts()),
    };
    drop(turn);
    res
}

async fn get_state(State(s): State<Shared>, who: Member) -> ApiResult<Json<PetView>> {
    // Also for a look, so that an answer from before someone's action is never sent after the action's own.
    let _turn = turn(&s, who.household_id).await?;
    if let Some(mut w) = World::look(&s.pool, &s.clock, who.household_id).await? {
        return Ok(Json(view(&mut w, who.id).await?));
    }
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
    /// The pet it is meant for. Older versions of the app don't say, see `check_pet`.
    pet: Option<i64>,
}

/// Refuse something meant for a pet that has made room for a new egg since. Without an id there is no telling,
/// so once a pet has moved that is refused too.
fn check_pet(w: &World, meant: Option<i64>) -> ApiResult<()> {
    let stale = match meant {
        Some(id) => id != w.pet_id,
        None => w.has_meadow(),
    };
    if stale {
        return Err(conflict(format!("Someone just started a new egg! Say hello to {}.", w.pet.name)));
    }
    Ok(())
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
    let mut w = tend(&s, &who).await?;
    check_pet(&w, req.pet)?;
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

/// Ask the sitter to come now.
async fn call_sitter(State(s): State<Shared>, who: Member) -> ApiResult<Json<PetView>> {
    let mut w = open_world(&s, who.household_id).await?;
    if w.pet.stage == Stage::Egg {
        return Err(conflict(format!("{} hasn't hatched yet", w.pet.name)));
    }
    w.call_sitter(&who.name).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

/// Take over from the sitter, without doing anything else.
async fn back(State(s): State<Shared>, who: Member) -> ApiResult<Json<PetView>> {
    let mut w = tend(&s, &who).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GiftRes {
    item: &'static str,
    is_new: bool,
    state: PetView,
}

#[derive(Default, Deserialize)]
struct GiftReq {
    /// As in `ActionReq`.
    pet: Option<i64>,
    /// How many treasures the app can draw. Older versions don't say.
    known: Option<usize>,
}

/// Older versions of the app send no body at all.
async fn gift(State(s): State<Shared>, who: Member, req: Option<Json<GiftReq>>) -> ApiResult<Json<GiftRes>> {
    let Json(req) = req.unwrap_or_default();
    let mut w = tend(&s, &who).await?;
    check_pet(&w, req.pet)?;
    if w.pet.stage == Stage::Egg {
        return Err(conflict(format!("{} hasn't hatched yet", w.pet.name)));
    }
    let found: Vec<String> = db::treasures(&mut *w.tx, who.household_id).await?.into_iter().map(|t| t.item).collect();
    let item = gifts::daily(&found, req.known, &mut || rand::random::<f64>());
    let Some(is_new) = w.claim_gift(who.id, item).await? else {
        return Err(conflict("already opened today's gift"));
    };
    let text = format!("{} found {} for {}", w.pet.name, gifts::pretty_name(item), who.name);
    w.add_event(w.now, &who.name, &text).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(GiftRes { item, is_new, state }))
}

/// Open the present that a visitor left for the household.
async fn open_present(State(s): State<Shared>, who: Member) -> ApiResult<Json<GiftRes>> {
    let mut w = tend(&s, &who).await?;
    let Some(visitor) = w.present_from().await? else {
        return Err(conflict("Someone already opened this one."));
    };
    let found: Vec<String> = db::treasures(&mut *w.tx, who.household_id).await?.into_iter().map(|t| t.item).collect();
    let item = gifts::from_visitor(&found, &mut || rand::random::<f64>());
    let is_new = w.add_treasure(who.id, item).await?;
    w.pet.open_present(w.now);
    let text = format!("{} opened {visitor}'s present: {}", who.name, gifts::pretty_name(item));
    w.add_event(w.now, &who.name, &text).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(GiftRes { item, is_new, state }))
}

#[derive(Deserialize)]
struct HugReq {
    /// The pet that gives the hug.
    pet: i64,
    /// The housemate that gets it, or else it is for the visitor.
    housemate: Option<i64>,
}

/// Let the pet hug its visitor or its housemate.
async fn hug(State(s): State<Shared>, who: Member, Json(req): Json<HugReq>) -> ApiResult<Json<PetView>> {
    let mut w = tend(&s, &who).await?;
    check_pet(&w, Some(req.pet))?;
    if let Some(housemate) = req.housemate {
        check_housemate(&w, req.housemate)?;
        if w.pet.stage == Stage::Egg || w.pet.asleep {
            return Err(conflict(format!("Shh, let {} sleep a little longer.", w.pet.name)));
        }
        w.hug_housemate(&who.name, housemate).await?;
    } else if !w.hug(&who.name).await? {
        return Err(conflict("Your visitor just went home."));
    }
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

#[derive(Serialize)]
struct TreasuresRes {
    items: Vec<Treasure>,
}

async fn treasures(State(s): State<Shared>, who: Member) -> ApiResult<Json<TreasuresRes>> {
    Ok(Json(TreasuresRes { items: db::treasures(&s.pool, who.household_id).await? }))
}

#[derive(Deserialize)]
struct EggReq {
    /// The pet that is all grown up.
    pet: i64,
    /// The new pet's name.
    name: String,
    /// Whether the grown-up pet stays as the housemate. Older versions of the app only know the Meadow.
    #[serde(default)]
    stays: bool,
    /// The housemate that the app showed, if any.
    housemate: Option<i64>,
}

/// Refuse a choice about the housemate that was made while someone else changed it.
fn check_housemate(w: &World, seen: Option<i64>) -> ApiResult<()> {
    if w.housemate != seen {
        return Err(conflict("Someone just changed who lives at home. Have another look."));
    }
    Ok(())
}

/// Accept the new egg. The pet stays as its housemate, or moves to the Meadow, where any housemate then stays at home.
async fn accept_egg(State(s): State<Shared>, who: Member, Json(req): Json<EggReq>) -> ApiResult<Json<PetView>> {
    let name = clean_name("name", &req.name, PET_NAME_MAX)?;
    let mut w = tend(&s, &who).await?;
    check_pet(&w, Some(req.pet))?;
    if !w.pet.offers_egg(w.now) {
        return Err(conflict("There's no new egg yet."));
    }
    if req.stays || req.housemate.is_some() {
        check_housemate(&w, req.housemate)?;
    }
    w.start_egg(&who.name, name, req.stays).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HousemateReq {
    /// Who lives at home from now on. Null for nobody.
    pet: Option<i64>,
    /// Who does now, as far as the app knows.
    instead_of: Option<i64>,
}

/// Ask a pet to come home from the Meadow, or let the housemate go there. Asking for what is already so changes nothing.
async fn change_housemate(State(s): State<Shared>, who: Member, Json(req): Json<HousemateReq>) -> ApiResult<Json<PetView>> {
    let mut w = tend(&s, &who).await?;
    if req.pet != w.housemate {
        if req.pet.is_some_and(|id| !w.knows(id)) {
            return Err(nobody_there());
        }
        check_housemate(&w, req.instead_of)?;
        w.change_housemate(&who.name, req.pet).await?;
    }
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

/// A pet that has hatched, now or before.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PetCard {
    id: i64,
    name: String,
    form: Option<Form>,
    secret_form: Option<SecretForm>,
    fur: Option<Fur>,
    patch: Option<Fur>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    grey_patch: bool,
    hatched_at: DateTime<Utc>,
    moved_at: Option<DateTime<Utc>>,
    favourite_food: Option<Food>,
}

#[derive(Serialize)]
struct PetsRes {
    pets: Vec<PetCard>,
}

/// Each with whether it is the housemate.
async fn hatched_pets(s: &Shared, who: &Member) -> ApiResult<impl Iterator<Item = (PetCard, bool)>> {
    let pets = db::pets(&s.pool, who.household_id).await?;
    Ok(pets.into_iter().filter_map(|(id, sqlx::types::Json(p), moved_at, at_home)| Some((pet_card(id, p, moved_at)?, at_home))))
}

/// None for an egg.
fn pet_card(id: i64, p: Pet, moved_at: Option<DateTime<Utc>>) -> Option<PetCard> {
    Some(PetCard {
        id,
        patch: p.patch(),
        grey_patch: p.grey_patch(),
        name: p.name,
        form: p.form,
        secret_form: p.secret_form,
        fur: p.fur,
        hatched_at: p.hatched_at?,
        moved_at,
        favourite_food: p.favourite_food.filter(|_| p.favourite_known),
    })
}

/// Everyone the household has raised. The app works out the forms and colours it has seen from this.
async fn album(State(s): State<Shared>, who: Member) -> ApiResult<Json<PetsRes>> {
    let pets = hatched_pets(&s, &who).await?;
    Ok(Json(PetsRes { pets: pets.map(|(p, at_home)| PetCard { moved_at: p.moved_at.filter(|_| !at_home), ..p }).collect() }))
}

#[derive(Serialize)]
struct MeadowRes {
    /// The housemate too, or an older version of the app would miss it.
    pets: Vec<PetCard>,
    decorations: Vec<Decoration>,
}

async fn meadow(State(s): State<Shared>, who: Member) -> ApiResult<Json<MeadowRes>> {
    Ok(Json(MeadowRes {
        pets: hatched_pets(&s, &who).await?.map(|(p, _)| p).filter(|p| p.moved_at.is_some()).collect(),
        decorations: db::decorations(&s.pool, who.household_id).await?,
    }))
}

#[derive(Deserialize)]
struct DecorateReq {
    item: String,
    /// Where it goes, as in `Decoration`. Null takes it back.
    at: Option<(i16, i16)>,
}

#[derive(Serialize)]
struct DecorateRes {
    decorations: Vec<Decoration>,
}

/// Place, move or take back one of the household's treasures in the Meadow. The last one to move it wins.
async fn decorate(State(s): State<Shared>, who: Member, Json(req): Json<DecorateReq>) -> ApiResult<Json<DecorateRes>> {
    let item = clean_text("treasure", &req.item)?;
    let _turn = turn(&s, who.household_id).await?;
    match req.at {
        Some((x, y)) => {
            if !(0..=1000).contains(&x) || !(0..=1000).contains(&y) {
                return Err(bad_request("that's outside the Meadow"));
            }
            if !db::place(&s.pool, who.household_id, &Decoration { item: item.into(), x, y }).await? {
                return Err(ApiError(StatusCode::NOT_FOUND, "that one isn't in your treasure box".into()));
            }
        }
        None => db::take_back(&s.pool, who.household_id, item).await?,
    }
    Ok(Json(DecorateRes { decorations: db::decorations(&s.pool, who.household_id).await? }))
}

#[derive(Serialize)]
struct Diary {
    events: Vec<Event>,
}

async fn meadow_diary(State(s): State<Shared>, who: Member, Path(id): Path<i64>) -> ApiResult<Json<Diary>> {
    Ok(Json(Diary { events: db::meadow_diary(&s.pool, who.household_id, id).await? }))
}

fn nobody_there() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "nobody like that in your Meadow".into())
}

async fn meadow_cuddle(State(s): State<Shared>, who: Member, Path(id): Path<i64>) -> ApiResult<Json<Diary>> {
    let _turn = turn(&s, who.household_id).await?;
    let events = db::meadow_cuddle(&s.pool, &s.clock, &who, id).await?;
    let events = events.ok_or_else(nobody_there)?;
    Ok(Json(Diary { events }))
}

#[derive(Deserialize)]
struct RenameReq {
    name: String,
}

#[derive(Deserialize)]
struct RenamePetReq {
    name: String,
    /// As in `ActionReq`.
    pet: Option<i64>,
}

const PET_NAME_MAX: usize = 16;

async fn rename(State(s): State<Shared>, who: Member, Json(req): Json<RenamePetReq>) -> ApiResult<Json<PetView>> {
    let name = clean_name("name", &req.name, PET_NAME_MAX)?;
    let mut w = tend(&s, &who).await?;
    check_pet(&w, req.pet)?;
    let old = std::mem::replace(&mut w.pet.name, name.clone());
    w.add_event(w.now, &who.name, &format!("{} renamed {old} to {name}", who.name)).await?;
    let state = view(&mut w, who.id).await?;
    w.commit().await?;
    Ok(Json(state))
}

async fn get_friends(State(s): State<Shared>, who: Member) -> ApiResult<Json<Friends>> {
    Ok(Json(friends::friends(&s.pool, who.household_id).await?))
}

/// The friends after a change, or why there was no room for it.
async fn friends_if(s: &Shared, who: &Member, room: bool) -> ApiResult<Json<Friends>> {
    if !room {
        return Err(conflict("There's no room for more friends right now."));
    }
    Ok(Json(friends::friends(&s.pool, who.household_id).await?))
}

fn dead_friend_link() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "This link doesn't work any more. Ask for a new one.".into())
}

/// Whose friend link it is. A wrong key counts as a wrong code, but isn't a 401, which would mean being logged out.
async fn friend_by_key(s: &Shared, headers: &HeaderMap, key: &str) -> ApiResult<(i64, String)> {
    let found = guarded(s, headers, friends::household_by_key(&s.pool, clean_text("link", key)?)).await;
    found.map_err(|e| if e.0 == StatusCode::UNAUTHORIZED { dead_friend_link() } else { e })
}

#[derive(Deserialize)]
struct FriendLinkReq {
    key: String,
}

#[derive(Serialize)]
struct FriendLink {
    name: String,
    /// "new", "friends" already, or the household's "own".
    is: &'static str,
}

/// Whose friend link this is, before anyone says yes.
async fn check_friend(State(s): State<Shared>, headers: HeaderMap, who: Member, Json(req): Json<FriendLinkReq>) -> ApiResult<Json<FriendLink>> {
    let (id, name) = friend_by_key(&s, &headers, &req.key).await?;
    let is = if id == who.household_id {
        "own"
    } else if friends::are_friends(&s.pool, id, who.household_id).await? {
        "friends"
    } else {
        "new"
    };
    Ok(Json(FriendLink { name: friends::shown(&name), is }))
}

/// Say yes to a friend link. Sharing it was the other household's yes.
async fn befriend(State(s): State<Shared>, headers: HeaderMap, who: Member, Json(req): Json<FriendLinkReq>) -> ApiResult<Json<Friends>> {
    let (id, _) = friend_by_key(&s, &headers, &req.key).await?;
    if id == who.household_id {
        return Err(bad_request("That's your own link."));
    }
    let _turn = turn(&s, who.household_id).await?;
    let room = friends::accept_link(&s.pool, who.household_id, id, req.key.trim()).await?;
    friends_if(&s, &who, room.ok_or_else(dead_friend_link)?).await
}

#[derive(Deserialize)]
struct AskReq {
    yes: bool,
}

/// Whether to ask the household that shared the start link to be friends. It can be answered once.
async fn ask_friend(State(s): State<Shared>, who: Member, Json(req): Json<AskReq>) -> ApiResult<Json<Friends>> {
    let _turn = turn(&s, who.household_id).await?;
    if !friends::answer_offer(&s.pool, who.household_id, req.yes).await? {
        return Err(conflict("That didn't work today. Try again another day."));
    }
    get_friends(State(s), who).await
}

#[derive(Deserialize)]
struct AnswerReq {
    id: String,
    yes: bool,
}

/// Answer someone who would like to be friends.
async fn answer_friend(State(s): State<Shared>, who: Member, Json(req): Json<AnswerReq>) -> ApiResult<Json<Friends>> {
    let id = clean_text("friend", &req.id)?;
    let _turn = turn(&s, who.household_id).await?;
    let room = friends::answer_request(&s.pool, who.household_id, id, req.yes).await?;
    friends_if(&s, &who, room).await
}

#[derive(Deserialize)]
struct EndReq {
    id: String,
}

async fn end_friendship(State(s): State<Shared>, who: Member, Json(req): Json<EndReq>) -> ApiResult<Json<Friends>> {
    let id = clean_text("friend", &req.id)?;
    let _turn = turn(&s, who.household_id).await?;
    friends::end(&s.pool, who.household_id, id).await?;
    get_friends(State(s), who).await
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
    if req.endpoint.len() > 2048 || req.keys.p256dh.len() > 128 || req.keys.auth.len() > 64 {
        return Err(bad_request("That subscription is too long."));
    }
    if !push::known_service(&req.endpoint, &s.push_hosts) {
        return Err(bad_request("Hammi can't send notifications to this browser."));
    }
    for key in [&req.keys.p256dh, &req.keys.auth] {
        clean_text("subscription", key)?;
    }
    let sub = PushSub { endpoint: req.endpoint, p256dh: req.keys.p256dh, auth: req.keys.auth };
    let _turn = turn(&s, who.household_id).await?;
    db::upsert_push_sub(&s.pool, &who, &sub).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct UnsubscribeReq {
    endpoint: String,
}

async fn unsubscribe(State(s): State<Shared>, who: Member, Json(req): Json<UnsubscribeReq>) -> ApiResult<StatusCode> {
    let endpoint = clean_text("subscription", &req.endpoint)?;
    let _turn = turn(&s, who.household_id).await?;
    db::delete_push_sub(&s.pool, who.household_id, endpoint).await?;
    Ok(StatusCode::NO_CONTENT)
}
