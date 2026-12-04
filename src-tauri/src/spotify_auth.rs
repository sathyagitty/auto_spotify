//! Spotify OAuth (Authorization Code + PKCE) with a loopback redirect.
//! The refresh token lives in the OS keychain; the access token only in memory.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const AUTH_URL: &str = "https://accounts.spotify.com/authorize";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const SCOPES: &str = "user-modify-playback-state user-read-playback-state playlist-read-private";
const KEYRING_SERVICE: &str = "auto-spotify";
const KEYRING_USER: &str = "spotify-refresh-token";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(180);
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
const VERIFIER_CHARS: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";

struct CachedToken {
    token: String,
    expires_at: Instant,
}

static CACHE: Mutex<Option<CachedToken>> = Mutex::new(None);
/// Serializes refreshes so concurrent callers don't double-refresh a rotating token.
static REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub(crate) static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("http client")
});

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
}

#[derive(Debug, PartialEq)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// Client ID from the settings file, kept in memory so `client_id()` stays sync.
static SETTINGS_CLIENT_ID: Mutex<Option<String>> = Mutex::new(None);

/// Called at startup and whenever the user saves a new Client ID.
pub fn set_settings_client_id(id: Option<String>) {
    *SETTINGS_CLIENT_ID.lock().unwrap() = id;
}

/// First non-blank source wins: settings, then runtime env, then build-time value.
fn resolve(settings: Option<&str>, env: Option<&str>, build: Option<&str>) -> Option<String> {
    [settings, env, build]
        .into_iter()
        .find_map(|v| Some(v?.trim()).filter(|v| !v.is_empty()).map(String::from))
}

/// The Client ID in use, or None if nothing is configured.
pub fn effective_client_id() -> Option<String> {
    let settings = SETTINGS_CLIENT_ID.lock().unwrap().clone();
    let env = std::env::var("SPOTIFY_CLIENT_ID").ok();
    resolve(settings.as_deref(), env.as_deref(), option_env!("SPOTIFY_CLIENT_ID"))
}

fn client_id() -> Result<String, String> {
    effective_client_id().ok_or_else(|| "No Spotify Client ID set. Paste your Client ID in the app.".into())
}

fn random_string(len: usize) -> String {
    (0..len)
        .map(|_| VERIFIER_CHARS[rand::random_range(0..VERIFIER_CHARS.len())] as char)
        .collect()
}

fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn keyring_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| format!("keyring: {e}"))
}

/// Keyring calls block on D-Bus/OS APIs, so run them off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("keyring task: {e}"))?
}

async fn store_refresh_token(token: &str) -> Result<(), String> {
    let token = token.to_owned();
    blocking(move || keyring_entry()?.set_password(&token).map_err(|e| format!("keyring: {e}"))).await
}

/// Parses the query of a request target like `/callback?code=..&state=..`.
fn parse_callback(target: &str) -> Callback {
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut cb = Callback { code: None, state: None, error: None };
    if let Ok(url) = reqwest::Url::parse(&format!("http://localhost/?{query}")) {
        for (k, v) in url.query_pairs() {
            let v = Some(v.into_owned());
            match k.as_ref() {
                "code" => cb.code = v,
                "state" => cb.state = v,
                "error" => cb.error = v,
                _ => {}
            }
        }
    }
    cb
}

/// True only for the exact path `/callback`, optionally followed by a query.
fn is_callback_path(target: &str) -> bool {
    target == "/callback" || target.starts_with("/callback?")
}

/// Waits for a `/callback` request carrying the expected state, answers it, and returns it.
/// Requests with another path or state are ignored.
async fn wait_for_callback(listener: TcpListener, state: &str) -> Result<Callback, String> {
    loop {
        let (mut sock, _) = listener.accept().await.map_err(|e| format!("accept: {e}"))?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        let read = tokio::time::timeout(Duration::from_secs(5), async {
            while buf.len() < 16 * 1024 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match sock.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
        })
        .await;
        let text = String::from_utf8_lossy(&buf);
        let target = text.lines().next().and_then(|l| l.split(' ').nth(1));
        let cb = match (read, target) {
            (Ok(()), Some(t)) if is_callback_path(t) => Some(parse_callback(t)),
            _ => None,
        };
        match cb {
            Some(cb) if cb.state.as_deref() == Some(state) => {
                let body = "<!doctype html><html><body><p>You can close this tab.</p></body></html>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
                return Ok(cb);
            }
            _ => {
                // Stray or foreign request (favicon, wrong state): ignore and keep waiting.
                let _ = sock
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
        }
    }
}

async fn token_request(form: &[(&str, &str)]) -> Result<TokenResponse, String> {
    let resp = HTTP
        .post(TOKEN_URL)
        .form(form)
        .send()
        .await
        .map_err(|e| format!("token request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("token endpoint returned {status}: {body}"));
    }
    resp.json().await.map_err(|e| format!("bad token response: {e}"))
}

fn cache_access_token(t: &TokenResponse) {
    *CACHE.lock().unwrap() = Some(CachedToken {
        token: t.access_token.clone(),
        expires_at: Instant::now() + Duration::from_secs(t.expires_in),
    });
}

/// Runs the full browser login flow and stores the tokens.
pub async fn login() -> Result<(), String> {
    let client_id = client_id()?;
    let verifier = random_string(64);
    let state = random_string(32);

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("bind: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let mut url = reqwest::Url::parse(AUTH_URL).map_err(|e| e.to_string())?;
    url.query_pairs_mut()
        .append_pair("client_id", &client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &code_challenge(&verifier))
        .append_pair("scope", SCOPES)
        .append_pair("state", &state);
    tauri_plugin_opener::open_url(url.as_str(), None::<&str>)
        .map_err(|e| format!("could not open browser: {e}"))?;

    let cb = tokio::time::timeout(LOGIN_TIMEOUT, wait_for_callback(listener, &state))
        .await
        .map_err(|_| "login timed out".to_string())??;
    // The listener was moved into wait_for_callback and is closed now.

    if let Some(err) = cb.error {
        return Err(format!("authorization failed: {err}"));
    }
    let code = cb.code.ok_or("callback had no code")?;

    let t = token_request(&[
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect_uri),
        ("client_id", &client_id),
        ("code_verifier", &verifier),
    ])
    .await?;
    let refresh = t.refresh_token.as_deref().ok_or("no refresh token in response")?;
    store_refresh_token(refresh).await?;
    cache_access_token(&t);
    Ok(())
}

fn cached_token() -> Option<String> {
    let cache = CACHE.lock().unwrap();
    let c = cache.as_ref()?;
    (c.expires_at > Instant::now() + EXPIRY_MARGIN).then(|| c.token.clone())
}

/// Returns a valid access token, refreshing it when it expires within 60 s.
pub async fn access_token() -> Result<String, String> {
    if let Some(t) = cached_token() {
        return Ok(t);
    }
    let _guard = REFRESH_LOCK.lock().await;
    // Another caller may have refreshed while we waited for the lock.
    if let Some(t) = cached_token() {
        return Ok(t);
    }
    let client_id = client_id()?;
    let refresh = blocking(|| {
        keyring_entry()?
            .get_password()
            .map_err(|e| format!("not logged in ({e})"))
    })
    .await?;
    let t = token_request(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", &refresh),
        ("client_id", &client_id),
    ])
    .await;
    let t = match t {
        Ok(t) => t,
        Err(e) if e.contains("invalid_grant") => {
            let _ = logout().await;
            return Err(format!("LOGIN_REQUIRED: {e}"));
        }
        Err(e) => return Err(e),
    };
    if let Some(new) = t.refresh_token.as_deref() {
        store_refresh_token(new).await?;
    }
    cache_access_token(&t);
    Ok(t.access_token)
}

/// Drops the cached access token so the next `access_token()` refreshes.
pub(crate) fn invalidate_token() {
    *CACHE.lock().unwrap() = None;
}

/// Deletes the stored refresh token and drops the cached access token.
pub async fn logout() -> Result<(), String> {
    *CACHE.lock().unwrap() = None;
    blocking(|| match keyring_entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("keyring: {e}")),
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_id_precedence() {
        assert_eq!(resolve(Some("s"), Some("e"), Some("b")).as_deref(), Some("s"));
        assert_eq!(resolve(None, Some("e"), Some("b")).as_deref(), Some("e"));
        assert_eq!(resolve(None, None, Some("b")).as_deref(), Some("b"));
        assert_eq!(resolve(Some("  "), Some(" e "), Some("b")).as_deref(), Some("e"));
        assert_eq!(resolve(Some(""), Some("\t"), Some(" ")), None);
        assert_eq!(resolve(None, None, None), None);
    }

    #[test]
    fn challenge_matches_rfc7636_appendix_b() {
        // Vector from RFC 7636 Appendix B.
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn challenge_is_base64url_sha256() {
        let v = random_string(64);
        assert_eq!(v.len(), 64);
        assert!(v.bytes().all(|b| VERIFIER_CHARS.contains(&b)));
        let c = code_challenge(&v);
        assert_eq!(c.len(), 43);
        assert!(!c.contains(['+', '/', '=']));
        let digest = Sha256::digest(v.as_bytes());
        assert_eq!(URL_SAFE_NO_PAD.decode(&c).unwrap(), digest.as_slice());
    }

    #[test]
    fn parses_code_and_state() {
        let cb = parse_callback("/callback?code=AQB%2Fx&state=abc123");
        assert_eq!(cb.code.as_deref(), Some("AQB/x"));
        assert_eq!(cb.state.as_deref(), Some("abc123"));
        assert_eq!(cb.error, None);
    }

    #[test]
    fn callback_path_is_matched_exactly() {
        assert!(is_callback_path("/callback?code=abc&state=s"));
        assert!(is_callback_path("/callback"));
        assert!(!is_callback_path("/callbackx?code=abc"));
        assert!(!is_callback_path("/favicon.ico"));
        assert!(!is_callback_path("/callback/x"));
    }

    #[test]
    fn parses_access_denied() {
        let cb = parse_callback("/callback?error=access_denied&state=abc123");
        assert_eq!(cb.error.as_deref(), Some("access_denied"));
        assert_eq!(cb.code, None);
    }
}
