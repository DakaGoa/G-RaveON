//! Accounts and sync through the Supabase backend (REST + Auth). Signed-out use keeps working
//! exactly as before: everything lives on the device, and signing in merges it into the account.
use crate::{bridge, alerts::Search, Ctx, Saved};
use leptos::{prelude::*, task::spawn_local};
use rave_core::{Event, Feed, SUPABASE_KEY, SUPABASE_URL};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// Epoch ms when the access token expires.
    pub expires_at: f64,
    pub user_id: String,
    pub email: String,
}

#[derive(Clone, PartialEq, Default)]
pub struct Profile {
    pub name: String,
    pub calendar_public: bool,
    pub is_admin: bool,
}

/// status 0 = no answer (offline).
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

const SESSION_KEY: &str = "graveon.session.v1";

pub fn load_session() -> Option<Session> {
    bridge::load_json(SESSION_KEY)
}

fn store_session(s: &Option<Session>) {
    match s {
        Some(s) => bridge::store_json(SESSION_KEY, s),
        None => bridge::remove_key(SESSION_KEY),
    }
}

async fn call(method: &str, path: &str, body: Option<Value>, token: Option<&str>, prefer: Option<&str>) -> Result<Value, ApiError> {
    let mut headers = vec![("apikey", SUPABASE_KEY.to_string()), ("Content-Type", "application/json".to_string())];
    if let Some(t) = token {
        headers.push(("Authorization", format!("Bearer {t}")));
    }
    if let Some(p) = prefer {
        headers.push(("Prefer", p.to_string()));
    }
    let body = body.map(|b| wasm_bindgen::JsValue::from_str(&b.to_string()));
    let (status, text) = bridge::http(method, &format!("{SUPABASE_URL}{path}"), &headers, body.as_ref())
        .await
        .map_err(|_| ApiError { status: 0, message: "No connection. Try again when you're online.".into() })?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(v);
    }
    let message = ["msg", "error_description", "message", "error"]
        .iter()
        .find_map(|k| v[*k].as_str())
        .map(String::from)
        .unwrap_or_else(|| format!("The server answered {status}."));
    Err(ApiError { status, message })
}

fn session_from(v: &Value) -> Option<Session> {
    Some(Session {
        access_token: v["access_token"].as_str()?.into(),
        refresh_token: v["refresh_token"].as_str()?.into(),
        expires_at: bridge::now_ms() + v["expires_in"].as_f64().unwrap_or(3600.0) * 1000.0,
        user_id: v["user"]["id"].as_str()?.into(),
        email: v["user"]["email"].as_str().unwrap_or_default().into(),
    })
}

fn signed_in(ctx: Ctx, s: Session) {
    store_session(&Some(s.clone()));
    ctx.session.set(Some(s));
}

/// Ok(None): the account was created but its email address must be confirmed first.
pub async fn sign_up(ctx: Ctx, email: &str, password: &str) -> Result<Option<Session>, ApiError> {
    let path = format!("/auth/v1/signup?redirect_to={}", bridge::encode(&bridge::site_url()));
    let v = call("POST", &path, Some(json!({ "email": email, "password": password })), None, None).await?;
    let s = session_from(&v);
    if let Some(s) = &s {
        signed_in(ctx, s.clone());
    }
    Ok(s)
}

pub async fn sign_in(ctx: Ctx, email: &str, password: &str) -> Result<(), ApiError> {
    let v = call("POST", "/auth/v1/token?grant_type=password", Some(json!({ "email": email, "password": password })), None, None)
        .await?;
    let s = session_from(&v).ok_or(ApiError { status: 500, message: "Sign-in answer was incomplete.".into() })?;
    signed_in(ctx, s);
    Ok(())
}

/// The email-confirmation link lands on the site with tokens in the fragment.
pub async fn finish_redirect_sign_in(ctx: Ctx) {
    let (Some(access), Some(refresh)) = (bridge::hash_param("access_token"), bridge::hash_param("refresh_token")) else {
        return;
    };
    bridge::clear_hash();
    let expires_in: f64 = bridge::hash_param("expires_in").and_then(|e| e.parse().ok()).unwrap_or(3600.0);
    if let Ok(user) = call("GET", "/auth/v1/user", None, Some(&access), None).await {
        let v = json!({ "access_token": access, "refresh_token": refresh, "expires_in": expires_in, "user": user });
        if let Some(s) = session_from(&v) {
            signed_in(ctx, s);
            ctx.toast.set(Some("Email confirmed. You're signed in.".into()));
        }
    }
}

pub async fn sign_out(ctx: Ctx) {
    if let Some(s) = ctx.session.get_untracked() {
        let _ = call("POST", "/auth/v1/logout", None, Some(&s.access_token), None).await;
    }
    store_session(&None);
    ctx.session.set(None);
}

/// A valid session, refreshing the access token when it is about to expire. A rejected refresh signs out;
/// being offline does not.
pub async fn fresh(ctx: Ctx) -> Option<Session> {
    let s = ctx.session.get_untracked()?;
    if bridge::now_ms() < s.expires_at - 60_000.0 {
        return Some(s);
    }
    match call("POST", "/auth/v1/token?grant_type=refresh_token", Some(json!({ "refresh_token": s.refresh_token })), None, None)
        .await
    {
        Ok(v) => {
            let n = session_from(&v)?;
            signed_in(ctx, n.clone());
            Some(n)
        }
        Err(e) if e.status == 0 => None,
        Err(_) => {
            store_session(&None);
            ctx.session.set(None);
            ctx.toast.set(Some("Your sign-in expired. Please sign in again.".into()));
            None
        }
    }
}

pub async fn profile(ctx: Ctx) -> Result<Profile, ApiError> {
    let s = fresh(ctx).await.ok_or(ApiError { status: 401, message: "Not signed in.".into() })?;
    let v = call("GET", &format!("/rest/v1/profiles?id=eq.{}&select=name,calendar_public,is_admin", s.user_id), None, Some(&s.access_token), None).await?;
    let p = &v[0];
    Ok(Profile {
        name: p["name"].as_str().unwrap_or_default().into(),
        calendar_public: p["calendar_public"].as_bool().unwrap_or(false),
        is_admin: p["is_admin"].as_bool().unwrap_or(false),
    })
}

pub async fn save_profile(ctx: Ctx, name: &str, calendar_public: bool) -> Result<(), ApiError> {
    let s = fresh(ctx).await.ok_or(ApiError { status: 401, message: "Not signed in.".into() })?;
    let body = json!({ "name": name.trim(), "calendar_public": calendar_public });
    call("PATCH", &format!("/rest/v1/profiles?id=eq.{}", s.user_id), Some(body), Some(&s.access_token), Some("return=minimal"))
        .await
        .map(|_| ())
}

/// How many accounts saved each event.
pub async fn going(ids: &[String]) -> BTreeMap<String, u64> {
    let Ok(v) = call("POST", "/rest/v1/rpc/going_counts", Some(json!({ "ids": ids })), None, None).await else {
        return BTreeMap::new();
    };
    v.as_array()
        .map(|rows| rows.iter().filter_map(|r| Some((r["event_id"].as_str()?.to_string(), r["going"].as_u64()?))).collect())
        .unwrap_or_default()
}

/// A public calendar: owner's name and saved events (empty when private or unknown).
pub async fn public_calendar(user_id: &str) -> Option<(String, Vec<Event>)> {
    let id = bridge::encode(user_id);
    let p = call("GET", &format!("/rest/v1/profiles?id=eq.{id}&select=name,calendar_public"), None, None, None).await.ok()?;
    let name = p[0]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("A raver").to_string();
    if !p[0]["calendar_public"].as_bool().unwrap_or(false) {
        return None;
    }
    let rows = call("GET", &format!("/rest/v1/saved_events?user_id=eq.{id}&select=event"), None, None, None).await.ok()?;
    let mut events: Vec<Event> = rows
        .as_array()?
        .iter()
        .filter_map(|r| serde_json::from_value(r["event"].clone()).ok())
        .collect();
    events.sort_by(|a, b| a.start.cmp(&b.start));
    Some((name, events))
}

#[derive(Clone, PartialEq)]
pub struct MySubmission {
    pub id: i64,
    pub title: String,
    pub status: String,
    pub start_at: String,
    /// All the fields the organiser can edit again (the database never sends their contact details back).
    pub data: Value,
}

pub async fn submit(ctx: Ctx, row: Value) -> Result<(), ApiError> {
    let s = fresh(ctx).await.ok_or(ApiError { status: 401, message: "Please sign in first.".into() })?;
    call("POST", "/rest/v1/submissions", Some(row), Some(&s.access_token), Some("return=minimal")).await.map(|_| ())
}

pub async fn my_submissions(ctx: Ctx) -> Vec<MySubmission> {
    let Some(s) = fresh(ctx).await else { return Vec::new() };
    let Ok(v) = call("POST", "/rest/v1/rpc/my_submissions", Some(json!({})), Some(&s.access_token), None).await else {
        return Vec::new();
    };
    v.as_array()
        .map(|rows| {
            rows.iter()
                .map(|r| {
                    let data = r["data"].clone();
                    MySubmission {
                        id: r["id"].as_i64().unwrap_or_default(),
                        title: data["title"].as_str().unwrap_or_default().into(),
                        status: r["status"].as_str().unwrap_or_default().into(),
                        start_at: data["start_at"].as_str().unwrap_or_default().into(),
                        data,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---- Live data: approved submissions and admin edits show immediately, not after the next scan ----

const PUBLIC_SUBMISSION_COLUMNS: &str = "id,title,kind,start_at,end_at,start_utc,venue,city,country,genres,url,image,lineup,info,fee";

pub async fn apply_live(feed: &mut Feed) {
    let subs = call("GET", &format!("/rest/v1/submissions?select={PUBLIC_SUBMISSION_COLUMNS}&status=eq.approved"), None, None, None).await;
    let edits = call("GET", "/rest/v1/event_overrides?select=event_id,data,hidden", None, None, None).await;
    for r in subs.ok().as_ref().and_then(Value::as_array).into_iter().flatten() {
        if let Some(e) = rave_core::community_event(r) {
            match feed.events.iter_mut().find(|x| x.id == e.id) {
                Some(x) => *x = e,
                None => feed.events.push(e),
            }
        }
    }
    for r in edits.ok().as_ref().and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = r["event_id"].as_str() else { continue };
        if r["hidden"].as_bool() == Some(true) {
            feed.events.retain(|e| e.id != id);
        } else if let Some(x) = feed.events.iter_mut().find(|e| e.id == id) {
            *x = rave_core::apply_edit(x, &r["data"]);
        }
    }
    feed.events.sort_by(|a, b| a.start.cmp(&b.start));
}

pub enum ScanAnswer {
    Started,
    /// Minutes since the last requested scan.
    Recent(i64),
    NotConfigured,
    Failed(String),
}

/// "Update now": asks the backend to start a full rescan (one per 30 minutes for everyone).
pub async fn request_scan() -> ScanAnswer {
    match call("POST", "/functions/v1/request-scan", Some(json!({})), None, None).await {
        Ok(v) => match v["status"].as_str() {
            Some("started") => ScanAnswer::Started,
            Some("recent") => {
                let at = bridge::epoch_ms(v["requested_at"].as_str().unwrap_or_default());
                ScanAnswer::Recent(if at.is_nan() { 0 } else { ((bridge::now_ms() - at) / 60_000.0) as i64 })
            }
            _ => ScanAnswer::Failed("Unexpected answer.".into()),
        },
        Err(e) if e.status == 503 => ScanAnswer::NotConfigured,
        Err(e) => ScanAnswer::Failed(e.message),
    }
}

// ---- Admin (every function below is refused by the database for anyone else) ----

async fn admin_call(ctx: Ctx, function: &str, body: Value) -> Result<Value, ApiError> {
    let s = fresh(ctx).await.ok_or(ApiError { status: 401, message: "Please sign in again.".into() })?;
    call("POST", &format!("/rest/v1/rpc/{function}"), Some(body), Some(&s.access_token), None).await
}

/// Submissions with the given statuses, newest first, with all fields (including the submitter's contact).
pub async fn admin_rows(ctx: Ctx, statuses: &[&str]) -> Vec<Value> {
    admin_call(ctx, "admin_submissions", json!({ "statuses": statuses }))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

pub async fn update_submission(ctx: Ctx, id: i64, fields: Value) -> Result<(), ApiError> {
    admin_call(ctx, "admin_update_submission", json!({ "sub_id": id, "fields": fields })).await.map(|_| ())
}

/// An organiser correcting their own submission: the database only allows the account that sent it.
/// Answers `true` when the edit changed something and went back to review, `false` when the row was
/// already up to date and stayed as it was.
pub async fn update_my_submission(ctx: Ctx, id: i64, fields: Value) -> Result<bool, ApiError> {
    let s = fresh(ctx).await.ok_or(ApiError { status: 401, message: "Please sign in first.".into() })?;
    let reply = call(
        "POST",
        "/rest/v1/rpc/my_update_submission",
        Some(json!({ "sub_id": id, "fields": fields })),
        Some(&s.access_token),
        None,
    )
    .await?;
    reply
        .as_bool()
        .ok_or(ApiError { status: 500, message: "The server sent an unexpected reply.".into() })
}

/// Uploads the signed-in user's calendar (.ics text) to the public `calendars` bucket and returns the
/// link a calendar app can subscribe to. Only used for calendars the user made public.
pub async fn publish_calendar(ctx: Ctx, ics: &str) -> Result<String, ApiError> {
    let s = fresh(ctx).await.ok_or(ApiError { status: 401, message: "Sign in to publish your calendar.".into() })?;
    let path = format!("{}/g-raveon.ics", s.user_id);
    let headers = [
        ("apikey", SUPABASE_KEY.to_string()),
        ("Authorization", format!("Bearer {}", s.access_token)),
        ("Content-Type", "text/calendar".to_string()),
        ("x-upsert", "true".to_string()),
    ];
    let body = wasm_bindgen::JsValue::from_str(ics);
    match bridge::http("PUT", &format!("{SUPABASE_URL}/storage/v1/object/calendars/{path}"), &headers, Some(&body)).await {
        Ok((200..=299, _)) => Ok(format!("{SUPABASE_URL}/storage/v1/object/public/calendars/{path}")),
        Ok((_, text)) => Err(ApiError {
            status: 400,
            message: serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["message"].as_str().map(|m| format!("Could not publish the calendar: {m}")))
                .unwrap_or_else(|| "Could not publish the calendar. Try again.".into()),
        }),
        Err(_) => Err(ApiError { status: 0, message: "No connection. Try again when you're online.".into() }),
    }
}

/// Admin only: an event the admin adds is live at once (approved, owned by the admin account).
pub async fn admin_add_event(ctx: Ctx, fields: Value) -> Result<(), ApiError> {
    admin_call(ctx, "admin_add_event", json!({ "fields": fields })).await.map(|_| ())
}

pub async fn set_status(ctx: Ctx, id: i64, status: &str) -> Result<(), ApiError> {
    admin_call(ctx, "review_submission", json!({ "sub_id": id, "new_status": status })).await.map(|_| ())
}

pub async fn save_override(ctx: Ctx, event_id: &str, data: Value, hidden: bool) -> Result<(), ApiError> {
    admin_call(ctx, "admin_save_override", json!({ "ev_id": event_id, "ev_data": data, "ev_hidden": hidden })).await.map(|_| ())
}

pub async fn clear_override(ctx: Ctx, event_id: &str) -> Result<(), ApiError> {
    admin_call(ctx, "admin_clear_override", json!({ "ev_id": event_id })).await.map(|_| ())
}

pub async fn pending_count(ctx: Ctx) -> Option<u32> {
    admin_call(ctx, "pending_count", json!({})).await.ok().and_then(|v| v.as_u64()).map(|n| n as u32)
}

// ---- Contact: anyone can write to the site's inbox; only the admin can read it ----

/// Sends a message from the Contact form (works signed out: the database only allows the insert).
#[allow(dead_code)] // not every platform build offers the Contact form
pub async fn send_message(email: &str, body: &str) -> Result<(), ApiError> {
    let row = json!({ "email": email.trim(), "body": body.trim() });
    call("POST", "/rest/v1/contact_messages", Some(row), None, Some("return=minimal")).await.map(|_| ())
}

#[derive(Clone, PartialEq)]
pub struct Message {
    pub id: i64,
    pub email: String,
    pub body: String,
    pub handled: bool,
    pub created_at: String,
    /// The answer the admin sent from the inbox (empty until they answered).
    pub reply: String,
}

/// The inbox, newest first (the database answers an empty list for anyone but the admin).
pub async fn admin_messages(ctx: Ctx) -> Vec<Message> {
    admin_call(ctx, "admin_messages", json!({}))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            Some(Message {
                id: r["id"].as_i64()?,
                email: r["email"].as_str().unwrap_or_default().into(),
                body: r["body"].as_str().unwrap_or_default().into(),
                handled: r["handled"].as_bool().unwrap_or(false),
                created_at: r["created_at"].as_str().unwrap_or_default().into(),
                reply: r["reply"].as_str().unwrap_or_default().into(),
            })
        })
        .collect()
}

pub async fn set_message_handled(ctx: Ctx, id: i64, done: bool) -> Result<(), ApiError> {
    admin_call(ctx, "admin_set_message_handled", json!({ "msg_id": id, "done": done })).await.map(|_| ())
}

/// Records the answer in the inbox and marks the message handled.
pub async fn reply_message(ctx: Ctx, id: i64, reply: &str) -> Result<(), ApiError> {
    admin_call(ctx, "admin_reply_message", json!({ "msg_id": id, "msg_reply": reply })).await.map(|_| ())
}

/// EmailJS ids for answering from the inbox: the admin's own mailbox sends the reply.
#[derive(Clone, PartialEq, Default)]
pub struct MailSetup {
    pub service_id: String,
    pub template_id: String,
    pub public_key: String,
}

impl MailSetup {
    /// Whether the one-time EmailJS setup was finished.
    pub fn ready(&self) -> bool {
        !self.service_id.trim().is_empty()
            && !self.template_id.trim().is_empty()
            && !self.public_key.trim().is_empty()
    }
}

/// The ids the admin saved (all empty until email replies are set up).
pub async fn mail_setup() -> MailSetup {
    let v = call(
        "GET",
        "/rest/v1/mail_settings?id=eq.1&select=service_id,template_id,public_key",
        None,
        None,
        None,
    )
    .await;
    let Some(r) = v.ok().and_then(|v| v.as_array().and_then(|a| a.first().cloned())) else {
        return MailSetup::default();
    };
    MailSetup {
        service_id: r["service_id"].as_str().unwrap_or_default().into(),
        template_id: r["template_id"].as_str().unwrap_or_default().into(),
        public_key: r["public_key"].as_str().unwrap_or_default().into(),
    }
}

pub async fn save_mail_setup(ctx: Ctx, m: &MailSetup) -> Result<(), ApiError> {
    admin_call(
        ctx,
        "admin_save_mail",
        json!({
            "mail_service": m.service_id,
            "mail_template": m.template_id,
            "mail_key": m.public_key
        }),
    )
    .await
    .map(|_| ())
}

/// Sends the answer to the person who wrote, from the admin's own mailbox (EmailJS).
pub async fn email_reply(setup: &MailSetup, to: &str, subject: &str, message: &str) -> Result<(), ApiError> {
    let body = json!({
        "service_id": setup.service_id.trim(),
        "template_id": setup.template_id.trim(),
        "user_id": setup.public_key.trim(),
        "template_params": { "to_email": to.trim(), "subject": subject, "message": message },
    });
    match bridge::post_json("https://api.emailjs.com/api/v1.0/email/send", &body.to_string()).await {
        Ok((status, _)) if (200..300).contains(&status) => Ok(()),
        Ok((_, text)) => Err(ApiError {
            status: 502,
            message: if text.trim().is_empty() {
                "The mail service refused the reply.".into()
            } else {
                format!("The mail service refused the reply: {}", text.trim())
            },
        }),
        Err(e) => Err(ApiError { status: 0, message: format!("Could not reach the mail service. {e}") }),
    }
}

/// Unread messages in the inbox (0 for anyone but the admin).
pub async fn unread_messages(ctx: Ctx) -> Option<u32> {
    admin_call(ctx, "admin_unread_messages", json!({})).await.ok().and_then(|v| v.as_u64()).map(|n| n as u32)
}

/// One view of a tab or an event, counted at most once per app load and path. No identifiers:
/// just the path and the day (filled in by the database).
pub async fn record_view(path: &str) {
    std::thread_local! {
        static VIEWED: std::cell::RefCell<std::collections::HashSet<String>> =
            std::cell::RefCell::new(std::collections::HashSet::new());
    }
    if path.is_empty() || !VIEWED.with(|v| v.borrow_mut().insert(path.to_string())) {
        return;
    }
    let row = json!({ "path": path });
    let _ = call("POST", "/rest/v1/views", Some(row), None, Some("return=minimal")).await;
}

#[derive(Clone, PartialEq)]
pub struct ViewRow {
    pub path: String,
    pub hits: i64,
}

/// An organiser's public page: display name and approved events, never their contact details.
pub async fn organiser_page(user_id: &str) -> Option<(String, Vec<Event>)> {
    let v = call(
        "POST",
        "/rest/v1/rpc/organiser_events",
        Some(json!({ "org": user_id })),
        None,
        None,
    )
    .await
    .ok()?;
    let name = v["name"].as_str().unwrap_or_default().to_string();
    let events = v["events"].as_array()?.iter().filter_map(rave_core::community_event).collect();
    Some((name, events))
}

/// The approved claim on a venue page (the club that runs it), if one exists.
pub async fn venue_claim(key: &str) -> Option<(String, String)> {
    let k = bridge::encode(key);
    let v = call(
        "GET",
        &format!("/rest/v1/venue_claims?venue_key=eq.{k}&select=name,website&limit=1"),
        None,
        None,
        None,
    )
    .await
    .ok()?;
    let r = v.as_array()?.first()?;
    Some((
        r["name"].as_str().unwrap_or_default().to_string(),
        r["website"].as_str().unwrap_or_default().to_string(),
    ))
}

/// A club asking for its venue page to be verified. Anyone can send one; only the admin reads it.
pub async fn claim_venue(
    key: &str,
    venue: &str,
    city: &str,
    name: &str,
    email: &str,
    website: &str,
    note: &str,
) -> Result<(), ApiError> {
    let row = json!({
        "venue_key": key,
        "venue": venue.trim(),
        "city": city.trim(),
        "name": name.trim(),
        "email": email.trim(),
        "website": website.trim(),
        "note": note.trim()
    });
    call("POST", "/rest/v1/venue_claims", Some(row), None, Some("return=minimal")).await.map(|_| ())
}

#[derive(Clone, PartialEq)]
pub struct VenueClaim {
    pub id: i64,
    pub venue_key: String,
    pub name: String,
    pub email: String,
    pub website: String,
    pub note: String,
    pub status: String,
}

/// Admin only: every claim, newest first.
pub async fn admin_venue_claims(ctx: Ctx) -> Vec<VenueClaim> {
    admin_call(ctx, "admin_venue_claims", json!({}))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            Some(VenueClaim {
                id: r["id"].as_i64()?,
                venue_key: r["venue_key"].as_str().unwrap_or_default().into(),
                name: r["name"].as_str().unwrap_or_default().into(),
                email: r["email"].as_str().unwrap_or_default().into(),
                website: r["website"].as_str().unwrap_or_default().into(),
                note: r["note"].as_str().unwrap_or_default().into(),
                status: r["status"].as_str().unwrap_or_default().into(),
            })
        })
        .collect()
}

pub async fn set_venue_claim(ctx: Ctx, id: i64, status: &str) -> Result<(), ApiError> {
    admin_call(ctx, "admin_set_venue_claim", json!({ "claim_id": id, "new_status": status }))
        .await
        .map(|_| ())
}

/// Admin only: the most opened tabs and events over the last `days` days.
pub async fn admin_views(ctx: Ctx, days: i64) -> Vec<ViewRow> {
    admin_call(ctx, "admin_views", json!({ "days": days }))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| Some(ViewRow { path: r["path"].as_str()?.to_string(), hits: r["hits"].as_i64()? }))
        .collect()
}

// ---- The start-up banner: an advertised event, filled in by the admin only ----

#[derive(Clone, PartialEq, Default)]
pub struct Banner {
    pub title: String,
    pub subtitle: String,
    pub image: String,
    pub url: String,
    pub active: bool,
    /// The event it advertises, when the admin turned it on from that event's editor.
    pub event_id: String,
}

/// The banner shown when the site or app opens (public data: None when it was never filled in).
pub async fn banner() -> Option<Banner> {
    let v = call("GET", "/rest/v1/promo_banner?id=eq.1&select=title,subtitle,image,url,active,event_id", None, None, None).await.ok()?;
    let r = v.as_array()?.first()?;
    Some(Banner {
        title: r["title"].as_str().unwrap_or_default().into(),
        subtitle: r["subtitle"].as_str().unwrap_or_default().into(),
        image: r["image"].as_str().unwrap_or_default().into(),
        url: r["url"].as_str().unwrap_or_default().into(),
        active: r["active"].as_bool().unwrap_or(false),
        event_id: r["event_id"].as_str().unwrap_or_default().into(),
    })
}

/// Admin only (the database refuses everyone else).
pub async fn save_banner(ctx: Ctx, b: &Banner) -> Result<(), ApiError> {
    admin_call(
        ctx,
        "admin_save_banner",
        json!({
            "b_title": b.title,
            "b_subtitle": b.subtitle,
            "b_image": b.image,
            "b_url": b.url,
            "b_active": b.active,
            "b_event_id": b.event_id
        }),
    )
    .await
    .map(|_| ())
}

// ---- Paid promotion: an event highlighted at the top of the list, glowing, or both ----

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Promotion {
    pub featured: bool,
    pub glow: bool,
    /// Last day it shows ("YYYY-MM-DD"); empty means it runs until cleared.
    pub until: String,
    /// YouTube link or video id played on the highlighted card; empty means no video.
    pub youtube: String,
}

impl Promotion {
    /// A paid spot stops by itself the day after its end date.
    pub fn active(&self, today: &str) -> bool {
        self.until.is_empty() || self.until.as_str() >= today
    }
}

/// Which events are promoted (public data: the admin sets it, everyone sees it).
pub async fn promotions() -> HashMap<String, Promotion> {
    call("GET", "/rest/v1/promotions?select=event_id,featured,glow,until_date,youtube", None, None, None)
        .await
        .ok()
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = r["event_id"].as_str()?.to_string();
            Some((
                id,
                Promotion {
                    featured: r["featured"].as_bool().unwrap_or(false),
                    glow: r["glow"].as_bool().unwrap_or(false),
                    until: r["until_date"].as_str().unwrap_or_default().into(),
                    youtube: r["youtube"].as_str().unwrap_or_default().into(),
                },
            ))
        })
        .collect()
}

/// Admin only: highlight (one event at a time), glow, or drop the promotion entirely.
/// `until` is the last day it shows ("YYYY-MM-DD"), or None to run until cleared; `youtube` is the
/// video played on the highlighted card, or None for no video.
pub async fn admin_set_promotion(
    ctx: Ctx,
    event_id: &str,
    featured: bool,
    glow: bool,
    until: Option<&str>,
    youtube: Option<&str>,
) -> Result<(), ApiError> {
    admin_call(
        ctx,
        "admin_set_promotion_v2",
        json!({
            "ev_id": event_id,
            "ev_featured": featured,
            "ev_glow": glow,
            "ev_until": until,
            "ev_youtube": youtube
        }),
    )
    .await
    .map(|_| ())
}

#[derive(Clone, PartialEq)]
pub struct Edit {
    pub event_id: String,
    pub data: Value,
    pub hidden: bool,
    pub updated_at: String,
}

const FLYER_MAX_BYTES: f64 = 5.0 * 1024.0 * 1024.0;

/// Uploads a flyer to the public `flyers` bucket (into the uploader's own folder) and returns its link.
pub async fn upload_flyer(ctx: Ctx, file: web_sys::File) -> Result<String, String> {
    let Some(s) = fresh(ctx).await else { return Err("Sign in to upload a flyer.".into()) };
    let kind = file.type_();
    let ext = match kind.as_str() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => return Err("Choose a JPG, PNG, WebP or GIF image.".into()),
    };
    if file.size() > FLYER_MAX_BYTES {
        return Err("This image is larger than 5 MB. Choose a smaller one.".into());
    }
    let path = format!("{}/{}-{}.{ext}", s.user_id, bridge::now_ms() as u64, (js_sys::Math::random() * 1e9) as u64);
    let headers = [("apikey", SUPABASE_KEY.to_string()), ("Authorization", format!("Bearer {}", s.access_token)), ("Content-Type", kind)];
    match bridge::http("POST", &format!("{SUPABASE_URL}/storage/v1/object/flyers/{path}"), &headers, Some(&file.into())).await {
        Ok((200..=299, _)) => Ok(format!("{SUPABASE_URL}/storage/v1/object/public/flyers/{path}")),
        Ok((_, text)) => Err(serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["message"].as_str().map(|m| format!("The upload failed: {m}")))
            .unwrap_or_else(|| "The upload failed. Try again.".into())),
        Err(_) => Err("No connection. Try again when you're online.".into()),
    }
}

const VIDEO_MAX_BYTES: f64 = 25.0 * 1024.0 * 1024.0;

/// Uploads a video for the signed-in admin into the public `videos` bucket (or `flyers` when the
/// project has no `videos` bucket yet), into the uploader's own folder, and returns its link.
pub async fn upload_event_video(ctx: Ctx, file: web_sys::File) -> Result<String, String> {
    let Some(s) = fresh(ctx).await else { return Err("Sign in to upload a video.".into()) };
    let kind = file.type_();
    let ext = match kind.as_str() {
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        _ => return Err("Choose an MP4, WebM or MOV video.".into()),
    };
    if file.size() > VIDEO_MAX_BYTES {
        return Err("This video is larger than 25 MB. Choose a shorter one.".into());
    }
    let path = format!("{}/{}-{}.{ext}", s.user_id, bridge::now_ms() as u64, (js_sys::Math::random() * 1e9) as u64);
    let headers = [("apikey", SUPABASE_KEY.to_string()), ("Authorization", format!("Bearer {}", s.access_token)), ("Content-Type", kind)];
    for bucket in ["videos", "flyers"] {
        let body = file.clone().into();
        match bridge::http("POST", &format!("{SUPABASE_URL}/storage/v1/object/{bucket}/{path}"), &headers, Some(&body)).await {
            Ok((200..=299, _)) => return Ok(format!("{SUPABASE_URL}/storage/v1/object/public/{bucket}/{path}")),
            Ok((_, text)) => {
                let text = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["message"].as_str().map(str::to_string));
                // A bucket that does not exist yet, or one that will not take this video, is worth
                // skipping; any other refusal stands.
                if text
                    .as_deref()
                    .is_some_and(|m| m.contains("Bucket not found") || m.contains("is not supported"))
                {
                    continue;
                }
                return Err(text.map(|m| format!("The upload failed: {m}")).unwrap_or_else(|| "The upload failed. Try again.".into()));
            }
            Err(_) => return Err("No connection. Try again when you're online.".into()),
        }
    }
    Err("This site has no storage for videos yet: create a public `videos` bucket in Supabase (MP4, WebM and MOV) to take them. For now, paste a YouTube or video link instead.".into())
}

const TRACK_MAX_BYTES: f64 = 15.0 * 1024.0 * 1024.0;

/// Uploads an MP3 for the signed-in admin into the public `audio` bucket (or `flyers` when the
/// project has no `audio` bucket yet), into the uploader's own folder, and returns its link.
pub async fn upload_event_track(ctx: Ctx, file: web_sys::File) -> Result<String, String> {
    let Some(s) = fresh(ctx).await else { return Err("Sign in to upload a track.".into()) };
    // Android's picker often reports no type at all, so the file name decides too.
    let kind = file.type_();
    if !file.name().to_lowercase().ends_with(".mp3") && kind != "audio/mpeg" && kind != "audio/mp3" {
        return Err("Choose an MP3 file.".into());
    }
    if file.size() > TRACK_MAX_BYTES {
        return Err("This track is larger than 15 MB. Choose a shorter one.".into());
    }
    let path = format!("{}/{}-{}.mp3", s.user_id, bridge::now_ms() as u64, (js_sys::Math::random() * 1e9) as u64);
    // Sent whatever the picker claimed, so the stored object is served as playable audio.
    let headers = [("apikey", SUPABASE_KEY.to_string()), ("Authorization", format!("Bearer {}", s.access_token)), ("Content-Type", "audio/mpeg".to_string())];
    for bucket in ["audio", "flyers"] {
        let body = file.clone().into();
        match bridge::http("POST", &format!("{SUPABASE_URL}/storage/v1/object/{bucket}/{path}"), &headers, Some(&body)).await {
            Ok((200..=299, _)) => return Ok(format!("{SUPABASE_URL}/storage/v1/object/public/{bucket}/{path}")),
            Ok((_, text)) => {
                let text = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["message"].as_str().map(str::to_string));
                // A bucket that does not exist yet, or one that will not take an MP3, is worth
                // skipping; any other refusal stands.
                if text
                    .as_deref()
                    .is_some_and(|m| m.contains("Bucket not found") || m.contains("is not supported"))
                {
                    continue;
                }
                return Err(text.map(|m| format!("The upload failed: {m}")).unwrap_or_else(|| "The upload failed. Try again.".into()));
            }
            Err(_) => return Err("No connection. Try again when you're online.".into()),
        }
    }
    Err("No bucket here takes MP3s yet. In Supabase → Storage create a public bucket named `audio` that allows audio/mpeg, then upload again (or paste a link to the MP3).".into())
}

/// All admin edits (public data: they are applied for everyone).
pub async fn edits() -> Vec<Edit> {
    call("GET", "/rest/v1/event_overrides?select=event_id,data,hidden,updated_at&order=updated_at.desc", None, None, None)
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            Some(Edit {
                event_id: r["event_id"].as_str()?.into(),
                hidden: r["hidden"].as_bool().unwrap_or(false),
                updated_at: r["updated_at"].as_str().unwrap_or_default().into(),
                data: r["data"].clone(),
            })
        })
        .collect()
}

// ---- Sync: calendar, followed artists and saved searches follow the account across devices ----

#[derive(Default)]
struct Synced {
    saved: BTreeMap<String, u32>,
    follows: BTreeSet<String>,
    searches: BTreeMap<String, String>,
}

pub fn install_sync(ctx: Ctx) {
    let ready = RwSignal::new(false);
    let synced = StoredValue::new_local(Synced::default());

    // On sign-in (or start-up with a session): merge the account's data into this device.
    Effect::new(move |_| match ctx.session.with(|s| s.as_ref().map(|s| s.user_id.clone())) {
        Some(_) if !ready.get_untracked() => spawn_local(async move { pull(ctx, ready, synced).await }),
        None => ready.set(false),
        _ => {}
    });

    // Afterwards: push every change.
    Effect::new(move |_| {
        let saved = ctx.saved.get();
        let follows = ctx.follows.get();
        let searches = ctx.searches.get();
        if ready.get() {
            spawn_local(async move { push(ctx, synced, saved, follows, searches).await });
        }
    });

    // Safety net: coming back to the tab uploads anything still pending.
    let _ = window_event_listener(leptos::ev::focus, move |_| {
        if ready.get_untracked() {
            spawn_local(push_current(ctx, synced));
        }
    });
}

async fn push_current(ctx: Ctx, synced: StoredValue<Synced, LocalStorage>) {
    push(ctx, synced, ctx.saved.get_untracked(), ctx.follows.get_untracked(), ctx.searches.get_untracked()).await
}

async fn pull(ctx: Ctx, ready: RwSignal<bool>, synced: StoredValue<Synced, LocalStorage>) {
    let Some(s) = fresh(ctx).await else { return };
    let t = Some(s.access_token.as_str());
    let got = async {
        Ok::<_, ApiError>((
            call("GET", "/rest/v1/saved_events?select=event,remind_h", None, t, None).await?,
            call("GET", "/rest/v1/follows?select=artist", None, t, None).await?,
            call("GET", "/rest/v1/searches?select=name,filters", None, t, None).await?,
        ))
    }
    .await;
    let (saved, follows, searches) = match got {
        Ok(v) => v,
        Err(e) => {
            ctx.toast.set(Some(format!("Couldn't sync your account: {e}")));
            return;
        }
    };
    let mut server = Synced::default();
    let remote_saved: Vec<Saved> = saved
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let event: Event = serde_json::from_value(r["event"].clone()).ok()?;
            let remind_h = r["remind_h"].as_u64().unwrap_or(24) as u32;
            server.saved.insert(event.id.clone(), remind_h);
            Some(Saved { event, remind_h })
        })
        .collect();
    let remote_follows: Vec<String> = follows.as_array().into_iter().flatten().filter_map(|r| r["artist"].as_str().map(String::from)).collect();
    server.follows = remote_follows.iter().cloned().collect();
    let remote_searches: Vec<Search> = searches
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let name = r["name"].as_str()?.to_string();
            server.searches.insert(name.clone(), r["filters"].to_string());
            Some(Search { name, filters: serde_json::from_value(r["filters"].clone()).ok()? })
        })
        .collect();

    // Union with what this device has; on conflicts the device's version wins (it is the newest edit).
    ctx.saved.update(|local| {
        for r in remote_saved {
            if !local.iter().any(|l| l.event.id == r.event.id) {
                local.push(r);
            }
        }
    });
    ctx.follows.update(|local| {
        for a in remote_follows {
            if !local.contains(&a) {
                local.push(a);
            }
        }
    });
    ctx.searches.update(|local| {
        for r in remote_searches {
            if !local.iter().any(|l| l.name == r.name) {
                local.push(r);
            }
        }
    });
    synced.set_value(server);
    ready.set(true);
    // Upload whatever only this device had, directly rather than through the change watcher.
    push_current(ctx, synced).await;
}

/// Uploads everything on this device to the account ("Sync now"), reporting what happened.
pub async fn sync_now(ctx: Ctx) -> Result<String, ApiError> {
    let s = fresh(ctx).await.ok_or(ApiError { status: 401, message: "Please sign in again.".into() })?;
    let t = Some(s.access_token.as_str());
    let merge = Some("resolution=merge-duplicates,return=minimal");
    let (saved, follows, searches) = (ctx.saved.get_untracked(), ctx.follows.get_untracked(), ctx.searches.get_untracked());
    if !saved.is_empty() {
        let rows: Vec<Value> = saved.iter().map(|x| json!({ "user_id": s.user_id, "event_id": x.event.id, "event": x.event, "remind_h": x.remind_h })).collect();
        call("POST", "/rest/v1/saved_events", Some(json!(rows)), t, merge).await?;
    }
    if !follows.is_empty() {
        let rows: Vec<Value> = follows.iter().map(|a| json!({ "user_id": s.user_id, "artist": a })).collect();
        call("POST", "/rest/v1/follows", Some(json!(rows)), t, merge).await?;
    }
    if !searches.is_empty() {
        let rows: Vec<Value> = searches.iter().map(|x| json!({ "user_id": s.user_id, "name": x.name, "filters": x.filters })).collect();
        call("POST", "/rest/v1/searches", Some(json!(rows)), t, merge).await?;
    }
    let on_server = call("GET", "/rest/v1/saved_events?select=event_id", None, t, None).await?.as_array().map_or(0, Vec::len);
    Ok(format!(
        "Synced. Your account now has {on_server} saved {} (this device: {} saved, {} artists, {} alerts).",
        if on_server == 1 { "event" } else { "events" },
        saved.len(),
        follows.len(),
        searches.len()
    ))
}

async fn push(ctx: Ctx, synced: StoredValue<Synced, LocalStorage>, saved: Vec<Saved>, follows: Vec<String>, searches: Vec<Search>) {
    let Some(s) = fresh(ctx).await else { return };
    let t = Some(s.access_token.as_str());
    let uid = s.user_id.clone();
    let now = Synced {
        saved: saved.iter().map(|x| (x.event.id.clone(), x.remind_h)).collect(),
        follows: follows.iter().cloned().collect(),
        searches: searches.iter().map(|x| (x.name.clone(), serde_json::to_string(&x.filters).unwrap_or_default())).collect(),
    };
    let (up_saved, del_saved, up_follow, del_follow, up_search, del_search) = synced.with_value(|old| {
        (
            saved.iter().filter(|x| old.saved.get(&x.event.id) != Some(&x.remind_h)).cloned().collect::<Vec<_>>(),
            old.saved.keys().filter(|id| !now.saved.contains_key(*id)).cloned().collect::<Vec<_>>(),
            now.follows.difference(&old.follows).cloned().collect::<Vec<_>>(),
            old.follows.difference(&now.follows).cloned().collect::<Vec<_>>(),
            searches.iter().filter(|x| old.searches.get(&x.name) != now.searches.get(&x.name)).cloned().collect::<Vec<_>>(),
            old.searches.keys().filter(|n| !now.searches.contains_key(*n)).cloned().collect::<Vec<_>>(),
        )
    });
    let in_list = |items: &[String]| format!("in.({})", items.iter().map(|i| format!("\"{}\"", i.replace('"', "\\\""))).collect::<Vec<_>>().join(","));
    let merge = Some("resolution=merge-duplicates,return=minimal");
    let mut results = Vec::new();
    if !up_saved.is_empty() {
        let rows: Vec<Value> = up_saved.iter().map(|x| json!({ "user_id": uid, "event_id": x.event.id, "event": x.event, "remind_h": x.remind_h })).collect();
        results.push(call("POST", "/rest/v1/saved_events", Some(json!(rows)), t, merge).await);
    }
    if !del_saved.is_empty() {
        results.push(call("DELETE", &format!("/rest/v1/saved_events?event_id={}", bridge::encode(&in_list(&del_saved))), None, t, None).await);
    }
    if !up_follow.is_empty() {
        let rows: Vec<Value> = up_follow.iter().map(|a| json!({ "user_id": uid, "artist": a })).collect();
        results.push(call("POST", "/rest/v1/follows", Some(json!(rows)), t, merge).await);
    }
    if !del_follow.is_empty() {
        results.push(call("DELETE", &format!("/rest/v1/follows?artist={}", bridge::encode(&in_list(&del_follow))), None, t, None).await);
    }
    if !up_search.is_empty() {
        let rows: Vec<Value> = up_search.iter().map(|x| json!({ "user_id": uid, "name": x.name, "filters": x.filters })).collect();
        results.push(call("POST", "/rest/v1/searches", Some(json!(rows)), t, merge).await);
    }
    if !del_search.is_empty() {
        results.push(call("DELETE", &format!("/rest/v1/searches?name={}", bridge::encode(&in_list(&del_search))), None, t, None).await);
    }
    match results.into_iter().find_map(Result::err) {
        None => synced.set_value(now),
        // Not silent: the person should know their change isn't in the account yet.
        Some(e) => ctx.toast.set(Some(format!("Couldn't save that to your account: {e}"))),
    }
}
