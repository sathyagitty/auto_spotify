//! Spotify Web API: list the user's playlists and start one on a device.

use crate::pairs::Target;
use crate::spotify_auth::{HTTP, access_token, invalidate_token};
use reqwest::{Response, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const API: &str = "https://api.spotify.com/v1";
const MAX_PAGES: usize = 100;
const NO_DEVICE_MSG: &str = "Open Spotify on any device, then try again.";

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Playlist {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
struct PlaylistPage {
    items: Vec<Option<RawPlaylist>>,
    next: Option<String>,
}

#[derive(Deserialize)]
struct RawPlaylist {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Devices {
    devices: Vec<Device>,
}

#[derive(Deserialize)]
struct Device {
    id: Option<String>,
    #[serde(default)]
    is_active: bool,
}

/// Picks the active device with an id, else the first device with an id.
fn pick_device(devices: &[Device]) -> Option<&str> {
    devices
        .iter()
        .find(|d| d.is_active && d.id.is_some())
        .or_else(|| devices.iter().find(|d| d.id.is_some()))
        .and_then(|d| d.id.as_deref())
}

/// Seconds to wait after a 429 (Retry-After, default 1, capped at 30).
fn retry_after(resp: &Response) -> Duration {
    let secs = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(1)
        .min(30);
    Duration::from_secs(secs)
}

/// A `next` page link is only followed if it stays on the API (the bearer token goes with it).
fn next_allowed(next: &str) -> bool {
    next.starts_with(&format!("{API}/"))
}

async fn get(url: &str) -> Result<Response, String> {
    let (mut refreshed, mut rate_limited) = (false, false);
    loop {
        let token = access_token().await?;
        let resp = HTTP
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Spotify request failed: {e}"))?;
        if resp.status() == StatusCode::UNAUTHORIZED && !refreshed {
            refreshed = true;
            invalidate_token();
            continue;
        }
        if resp.status() == StatusCode::TOO_MANY_REQUESTS && !rate_limited {
            rate_limited = true;
            tokio::time::sleep(retry_after(&resp)).await;
            continue;
        }
        return Ok(resp);
    }
}

pub async fn my_playlists() -> Result<Vec<Playlist>, String> {
    let mut out = Vec::new();
    let mut url = format!("{API}/me/playlists?limit=50");
    for _ in 0..MAX_PAGES {
        let resp = get(&url).await?;
        if !resp.status().is_success() {
            return Err(format!("Spotify returned {} while loading playlists", resp.status()));
        }
        let page: PlaylistPage = resp
            .json()
            .await
            .map_err(|e| format!("bad playlists response: {e}"))?;
        out.extend(page.items.into_iter().flatten().map(|p| Playlist { id: p.id, name: p.name }));
        match page.next {
            Some(next) if next_allowed(&next) => url = next,
            _ => return Ok(out),
        }
    }
    Ok(out)
}

async fn find_device() -> Result<Option<String>, String> {
    let resp = get(&format!("{API}/me/player/devices")).await?;
    if !resp.status().is_success() {
        return Err(format!("Spotify returned {} while listing devices", resp.status()));
    }
    let d: Devices = resp.json().await.map_err(|e| format!("bad devices response: {e}"))?;
    Ok(pick_device(&d.devices).map(str::to_string))
}

/// What to play: a context (playlist) uri, or an explicit list of track uris.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayTarget {
    Context(String),
    Tracks(Vec<String>),
}

/// Why a play request failed; callers need to tell the first three apart from the rest.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayError {
    /// Message starts with `LOGIN_REQUIRED:`; the UI must prompt a re-login.
    LoginRequired(String),
    Premium,
    NoDevice,
    Other(String),
}

impl std::fmt::Display for PlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayError::LoginRequired(m) | PlayError::Other(m) => f.write_str(m),
            PlayError::Premium => f.write_str("Spotify Premium is required to switch playlists."),
            PlayError::NoDevice => f.write_str(NO_DEVICE_MSG),
        }
    }
}

impl From<String> for PlayError {
    fn from(m: String) -> Self {
        if m.starts_with("LOGIN_REQUIRED:") {
            PlayError::LoginRequired(m)
        } else {
            PlayError::Other(m)
        }
    }
}

pub async fn play_playlist(id: &str) -> Result<(), String> {
    play(&PlayTarget::Context(format!("spotify:playlist:{id}")))
        .await
        .map_err(|e| e.to_string())
}

pub async fn play(target: &PlayTarget) -> Result<(), PlayError> {
    let body = match target {
        PlayTarget::Context(uri) => serde_json::json!({ "context_uri": uri }),
        PlayTarget::Tracks(uris) => serde_json::json!({ "uris": uris }),
    };
    let mut device: Option<String> = None;
    let (mut refreshed, mut device_tried, mut rate_limited) = (false, false, false);
    loop {
        let token = access_token().await?;
        let mut url = Url::parse(&format!("{API}/me/player/play")).map_err(|e| e.to_string())?;
        if let Some(d) = &device {
            url.query_pairs_mut().append_pair("device_id", d);
        }
        let resp = HTTP
            .put(url)
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Spotify request failed: {e}"))?;
        let status = resp.status();
        match status.as_u16() {
            204 | 202 => return Ok(()),
            401 if !refreshed => {
                refreshed = true;
                invalidate_token();
            }
            404 if !device_tried => {
                device_tried = true;
                device = Some(find_device().await?.ok_or(PlayError::NoDevice)?);
            }
            429 if !rate_limited => {
                rate_limited = true;
                tokio::time::sleep(retry_after(&resp)).await;
            }
            code => {
                let body = resp.text().await.unwrap_or_default();
                return Err(play_error(code, &body));
            }
        }
    }
}

/// Maps a final (non-retryable) play response to an error. `body` is the response text.
fn play_error(status: u16, body: &str) -> PlayError {
    match status {
        401 => PlayError::LoginRequired("LOGIN_REQUIRED: Spotify rejected the login. Please log in again.".into()),
        403 => {
            let (reason, message) = error_details(body);
            if reason.as_deref() == Some("PREMIUM_REQUIRED") {
                PlayError::Premium
            } else {
                PlayError::Other(format!("Spotify refused playback (403): {message}"))
            }
        }
        _ => PlayError::Other(format!("Spotify returned {status} when starting playback")),
    }
}

/// `error.reason` and a short `error.message` from a Spotify error body.
fn error_details(body: &str) -> (Option<String>, String) {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let reason = v["error"]["reason"].as_str().map(str::to_string);
    let message = v["error"]["message"].as_str().unwrap_or("no details").chars().take(200).collect();
    (reason, message)
}

/// (uri, name) of playlists not owned by Spotify; null items are skipped.
fn user_playlists(search: &serde_json::Value) -> Vec<(String, String)> {
    let Some(items) = search["playlists"]["items"].as_array() else { return Vec::new() };
    items
        .iter()
        .filter(|p| p["owner"]["id"].as_str() != Some("spotify"))
        .filter_map(|p| Some((format!("spotify:playlist:{}", p["id"].as_str()?), p["name"].as_str()?.to_string())))
        .collect()
}

/// Track uris from a track search; null items are skipped.
fn track_uris(search: &serde_json::Value) -> Vec<String> {
    let Some(items) = search["tracks"]["items"].as_array() else { return Vec::new() };
    items.iter().filter_map(|t| t["uri"].as_str()).map(str::to_string).collect()
}

fn pick_random<T>(mut v: Vec<T>) -> Option<T> {
    if v.is_empty() {
        return None;
    }
    let i = rand::random_range(0..v.len());
    Some(v.swap_remove(i))
}

fn shuffle<T>(v: &mut [T]) {
    for i in (1..v.len()).rev() {
        v.swap(i, rand::random_range(0..=i));
    }
}

async fn search(query: &str, kind: &str, offset: u32) -> Result<serde_json::Value, String> {
    let mut url = Url::parse(&format!("{API}/search")).map_err(|e| e.to_string())?;
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("type", kind)
        .append_pair("limit", "10") // Spotify caps search at 10 since Feb 2026
        .append_pair("offset", &offset.to_string());
    let resp = get(url.as_str()).await?;
    if !resp.status().is_success() {
        return Err(format!("Spotify returned {} while searching", resp.status()));
    }
    resp.json().await.map_err(|e| format!("bad search response: {e}"))
}

/// (uri, name) of a random non-Spotify playlist matching the query, if any.
pub async fn search_playlists(query: &str) -> Result<Option<(String, String)>, String> {
    Ok(pick_random(user_playlists(&search(query, "playlist", 0).await?)))
}

/// Shuffled track uris from the first two result pages (up to 20).
pub async fn search_tracks(query: &str) -> Result<Vec<String>, String> {
    let mut uris = track_uris(&search(query, "track", 0).await?);
    uris.extend(track_uris(&search(query, "track", 10).await?));
    shuffle(&mut uris);
    Ok(uris)
}

/// Plays a random user-made playlist for the query; if that fails for a reason other than
/// login, Premium or no device, plays shuffled search-result tracks instead.
/// Returns what was played (and the playlist name, if known) so the caller can cache it.
pub async fn play_auto(query: &str) -> Result<(PlayTarget, Option<String>), PlayError> {
    if let Some((uri, name)) = search_playlists(query).await? {
        let target = PlayTarget::Context(uri);
        match play(&target).await {
            Ok(()) => return Ok((target, Some(name))),
            Err(e @ (PlayError::LoginRequired(_) | PlayError::Premium | PlayError::NoDevice)) => return Err(e),
            Err(_) => {}
        }
    }
    let uris = search_tracks(query).await?;
    if uris.is_empty() {
        return Err(PlayError::Other(format!("No Spotify results for \"{query}\".")));
    }
    let target = PlayTarget::Tracks(uris);
    play(&target).await?;
    Ok((target, None))
}

/// Remembers the last target that played successfully so it is not re-sent.
#[derive(Default)]
pub struct Switcher {
    last: Option<Target>,
}

impl Switcher {
    pub fn needs_switch(&self, target: &Target) -> bool {
        self.last.as_ref() != Some(target)
    }

    /// Forget the last played target so the current one is played again.
    pub fn reset(&mut self) {
        self.last = None;
    }

    /// Call only after the play succeeded.
    pub fn mark_played(&mut self, target: &Target) {
        self.last = Some(target.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switcher_marks_only_on_success() {
        let mut s = Switcher::default();
        let pl = Target::Playlist("x".into());
        assert!(s.needs_switch(&Target::Focus));
        // A failed play never calls mark_played, so it stays pending.
        assert!(s.needs_switch(&Target::Focus));
        s.mark_played(&Target::Focus);
        assert!(!s.needs_switch(&Target::Focus));
        assert!(s.needs_switch(&Target::Power));
        assert!(s.needs_switch(&pl));
        s.mark_played(&pl);
        assert!(!s.needs_switch(&pl));
        assert!(s.needs_switch(&Target::Focus));
        s.reset();
        assert!(s.needs_switch(&pl));
    }

    #[test]
    fn next_url_host_check() {
        assert!(next_allowed("https://api.spotify.com/v1/me/playlists?offset=50&limit=50"));
        assert!(!next_allowed("https://evil.example/v1/me/playlists"));
        assert!(!next_allowed("https://api.spotify.com.evil.example/v1/x"));
        assert!(!next_allowed("http://api.spotify.com/v1/me/playlists"));
    }

    fn sample() -> serde_json::Value {
        serde_json::json!({
            "playlists": { "items": [
                null,
                { "id": "own1", "name": "One", "owner": { "id": "someone" } },
                { "id": "sp1", "owner": { "id": "spotify" } },
                null,
                { "id": "own2", "name": "Two", "owner": { "id": "other" } }
            ]},
            "tracks": { "items": [ null, { "uri": "spotify:track:a" }, { "uri": "spotify:track:b" } ] }
        })
    }

    #[test]
    fn playlists_skip_null_and_spotify_owned() {
        assert_eq!(
            user_playlists(&sample()).iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>(),
            ["spotify:playlist:own1", "spotify:playlist:own2"]
        );
        assert_eq!(user_playlists(&sample())[0].1, "One");
    }

    #[test]
    fn empty_or_missing_results() {
        let empty = serde_json::json!({ "playlists": { "items": [] }, "tracks": { "items": [null] } });
        assert!(user_playlists(&empty).is_empty());
        assert!(track_uris(&empty).is_empty());
        assert!(user_playlists(&serde_json::json!({})).is_empty());
        assert!(track_uris(&serde_json::json!({ "tracks": null })).is_empty());
        assert_eq!(pick_random(Vec::<u8>::new()), None);
    }

    #[test]
    fn tracks_and_pick() {
        assert_eq!(track_uris(&sample()), ["spotify:track:a", "spotify:track:b"]);
        let picked = pick_random(user_playlists(&sample())).unwrap();
        assert!(picked.0.starts_with("spotify:playlist:own"));
        let mut v: Vec<u32> = (0..20).collect();
        shuffle(&mut v);
        v.sort();
        assert_eq!(v, (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn play_error_from_string() {
        assert!(matches!(PlayError::from("LOGIN_REQUIRED: x".to_string()), PlayError::LoginRequired(_)));
        assert!(matches!(PlayError::from("boom".to_string()), PlayError::Other(_)));
    }

    #[test]
    fn error_body_parsing() {
        let body = r#"{"error":{"status":403,"message":"Premium needed","reason":"PREMIUM_REQUIRED"}}"#;
        assert_eq!(error_details(body), (Some("PREMIUM_REQUIRED".into()), "Premium needed".into()));
        assert_eq!(error_details("not json"), (None, "no details".into()));
        let long = format!(r#"{{"error":{{"message":"{}"}}}}"#, "x".repeat(500));
        assert_eq!(error_details(&long).1.len(), 200);
    }

    #[test]
    fn status_mapping() {
        let premium = r#"{"error":{"reason":"PREMIUM_REQUIRED","message":"m"}}"#;
        let other = r#"{"error":{"reason":"UNKNOWN","message":"blocked"}}"#;
        assert_eq!(play_error(403, premium), PlayError::Premium);
        assert_eq!(play_error(403, other), PlayError::Other("Spotify refused playback (403): blocked".into()));
        assert!(matches!(play_error(401, ""), PlayError::LoginRequired(m) if m.starts_with("LOGIN_REQUIRED:")));
        assert!(matches!(play_error(404, ""), PlayError::Other(m) if m.contains("404")));
    }

    #[test]
    fn search_url_is_encoded() {
        let mut url = Url::parse("https://api.spotify.com/v1/search").unwrap();
        url.query_pairs_mut().append_pair("q", "lofi & chill");
        assert_eq!(url.query(), Some("q=lofi+%26+chill"));
    }

    #[test]
    fn device_choice() {
        let dev = |id: Option<&str>, a| Device { id: id.map(String::from), is_active: a };
        assert_eq!(pick_device(&[dev(Some("a"), false), dev(Some("b"), true)]), Some("b"));
        assert_eq!(pick_device(&[dev(None, true), dev(Some("c"), false)]), Some("c"));
        assert_eq!(pick_device(&[dev(None, false)]), None);
    }
}
