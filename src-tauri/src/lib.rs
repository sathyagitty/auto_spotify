mod apps;
mod desktop;
mod input;
mod pace;
mod pairs;
mod settings;
mod spotify_auth;
mod spotify_player;

use pace::{Level, PaceEngine};
use desktop::DesktopDebounce;
use pairs::{Debounce, Pair, Target};
use serde_json::json;
use settings::Settings;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, Wry};
use tauri_plugin_notification::NotificationExt;

const RETRY_BACKOFF: Duration = Duration::from_secs(30);

/// Auto lofi targets that played successfully this session, indexed by `Level as usize`.
/// `generation` changes whenever entries are cleared, so a play started before the clear
/// cannot store a stale target afterwards.
#[derive(Default)]
struct AutoCache {
    generation: u64,
    targets: [Option<(spotify_player::PlayTarget, Option<String>)>; 2],
}

struct AppState {
    auto_cache: Mutex<AutoCache>,
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    engine: Mutex<PaceEngine>,
    paused: AtomicBool,
    /// Process names seen by the 5 s scanner thread (read by the loop).
    running_apps: Arc<Mutex<Vec<String>>>,
    /// Copy of the pair the loop last announced as active (None when no pair is active).
    active_pair: Mutex<Option<Pair>>,
    /// (current 0-based, count) from the 500 ms desktop thread; None when unavailable.
    desktop: Arc<Mutex<Option<(u32, u32)>>>,
    /// Whether the current desktop has a rule (mirrors the last "desktop" announcement).
    desktop_rule_active: AtomicBool,
    /// Level whose playlist mapping just changed; the loop replays it if still current.
    remapped: Mutex<Option<Level>>,
    input_notice: Option<String>,
    pause_item: MenuItem<Wry>,
    now_playing_item: MenuItem<Wry>,
    /// playlist id -> name, filled by list_playlists, used for the switch notification.
    playlist_names: Mutex<std::collections::HashMap<String, String>>,
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Focus => "focus",
        Level::Power => "power",
    }
}

/// Priority: desktop rule, then the active app pair, then the pace level.
/// None means no layer gives a target (all off or pace off), so the music is left alone.
fn effective(desktop_rule: Option<&Target>, pair: Option<&Pair>, level: Option<Level>) -> Option<Target> {
    desktop_rule.or(pair.map(|p| &p.target)).cloned().or(level.map(|l| match l {
        Level::Focus => Target::Focus,
        Level::Power => Target::Power,
    }))
}

/// The pace level a mode target stands for; playlists have none.
fn mode_level(target: &Target) -> Option<Level> {
    match target {
        Target::Focus => Some(Level::Focus),
        Target::Power => Some(Level::Power),
        Target::Playlist(_) => None,
    }
}

/// (notification body, tray line) for a switch. The name falls back to the mode or "your playlist".
fn now_playing_text(name: Option<&str>, target: &Target, source: &str) -> (String, String) {
    let name = name.unwrap_or(match target {
        Target::Focus => "Focus mode",
        Target::Power => "Power mode",
        Target::Playlist(_) => "your playlist",
    });
    let mut tray = format!("Now playing: {name} ({source})");
    if tray.chars().count() > 60 {
        tray = tray.chars().take(59).collect::<String>() + "…";
    }
    (format!("Now playing: {name}\n{source}"), tray)
}

fn pause_label(paused: bool) -> &'static str {
    if paused { "Resume" } else { "Pause" }
}

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn apply_paused(app: &AppHandle, state: &AppState, paused: bool) {
    state.paused.store(paused, Ordering::Relaxed);
    let _ = state.pause_item.set_text(pause_label(paused));
    let _ = app.emit("paused", paused);
}

fn clear_auto_cache(state: &AppState, level: Option<Level>) {
    let mut c = state.auto_cache.lock().unwrap();
    c.generation += 1;
    match level {
        Some(l) => c.targets[l as usize] = None,
        None => c.targets = Default::default(),
    }
}

fn save_settings(state: &AppState, s: &Settings) -> Result<(), String> {
    settings::save(&state.settings_path, s)
}

#[tauri::command]
async fn get_state(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let logged_in = spotify_auth::access_token().await.is_ok();
    let s = state.settings.lock().unwrap().clone();
    Ok(json!({
        "focus": s.focus, "power": s.power,
        "focus_query": s.query_for(Level::Focus),
        "power_query": s.query_for(Level::Power),
        "sensitivity": s.sensitivity,
        "switch_sensitivity": s.switch_sensitivity,
        "features": { "pace": s.use_pace, "pairs": s.use_pairs, "desktops": s.use_desktops },
        "has_client_id": spotify_auth::effective_client_id().is_some(),
        "paused": state.paused.load(Ordering::Relaxed),
        "input_notice": state.input_notice,
        "logged_in": logged_in,
        "pairs": s.pairs,
        "active_pair": *state.active_pair.lock().unwrap(),
        "rule_active": state.desktop_rule_active.load(Ordering::Relaxed),
        "desktop": (*state.desktop.lock().unwrap()).map(|(current, count)| json!({ "current": current, "count": count })),
        "desktops": s.desktops,
    }))
}

#[tauri::command]
fn running_apps(state: State<'_, AppState>) -> Vec<String> {
    state.running_apps.lock().unwrap().clone()
}

/// Validates and appends a pair; rejects empty apps, an empty playlist id and a duplicate app set.
fn push_pair(pairs: &mut Vec<Pair>, apps: Vec<String>, target: Target) -> Result<(), String> {
    let apps = settings::normalize_apps(&apps);
    if apps.is_empty() {
        return Err("Pick at least one app.".into());
    }
    if matches!(&target, Target::Playlist(id) if id.trim().is_empty()) {
        return Err("Pick a playlist for this pair.".into());
    }
    let key = |a: &[String]| {
        let mut k: Vec<String> = a.iter().map(|s| s.to_lowercase()).collect();
        k.sort();
        k
    };
    if pairs.iter().any(|p| key(&p.apps) == key(&apps)) {
        return Err("A pair with these apps already exists.".into());
    }
    pairs.push(Pair { apps, target });
    Ok(())
}

fn pull_pair(pairs: &mut Vec<Pair>, index: usize) -> Result<(), String> {
    if index >= pairs.len() {
        return Err(format!("No pair at index {index}."));
    }
    pairs.remove(index);
    Ok(())
}

#[tauri::command]
fn add_pair(apps: Vec<String>, target: Target, state: State<'_, AppState>) -> Result<Vec<Pair>, String> {
    let mut s = state.settings.lock().unwrap();
    push_pair(&mut s.pairs, apps, target)?;
    save_settings(&state, &s)?;
    Ok(s.pairs.clone())
}

#[tauri::command]
fn remove_pair(index: usize, state: State<'_, AppState>) -> Result<Vec<Pair>, String> {
    let mut s = state.settings.lock().unwrap();
    pull_pair(&mut s.pairs, index)?;
    save_settings(&state, &s)?;
    Ok(s.pairs.clone())
}

/// Sets (or clears) the rule for a desktop: grows with None, trims trailing Nones.
fn put_desktop_rule(rules: &mut Vec<Option<Target>>, index: u32, target: Option<Target>) -> Result<(), String> {
    let index = index as usize;
    if index >= settings::MAX_DESKTOPS {
        return Err(format!("Desktop index must be below {}.", settings::MAX_DESKTOPS));
    }
    if matches!(&target, Some(Target::Playlist(id)) if id.trim().is_empty()) {
        return Err("Pick a playlist for this desktop.".into());
    }
    if rules.len() <= index {
        rules.resize(index + 1, None);
    }
    rules[index] = target;
    while rules.last().is_some_and(Option::is_none) {
        rules.pop();
    }
    Ok(())
}

#[tauri::command]
fn set_desktop_rule(index: u32, target: Option<Target>, state: State<'_, AppState>) -> Result<Vec<Option<Target>>, String> {
    let mut s = state.settings.lock().unwrap();
    put_desktop_rule(&mut s.desktops, index, target)?;
    save_settings(&state, &s)?;
    Ok(s.desktops.clone())
}

#[tauri::command]
async fn login(app: AppHandle) -> Result<(), String> {
    spotify_auth::login().await?;
    let _ = app.emit("auth", json!({ "logged_in": true }));
    Ok(())
}

#[tauri::command]
async fn logout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    spotify_auth::logout().await?;
    clear_auto_cache(&state, None);
    let _ = app.emit("auth", json!({ "logged_in": false }));
    Ok(())
}

#[tauri::command]
async fn list_playlists(state: State<'_, AppState>) -> Result<Vec<spotify_player::Playlist>, String> {
    let list = spotify_player::my_playlists().await?;
    *state.playlist_names.lock().unwrap() = list.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
    Ok(list)
}

#[tauri::command]
fn set_mapping(level: String, playlist_id: Option<String>, state: State<'_, AppState>) -> Result<(), String> {
    let playlist_id = playlist_id.filter(|id| !id.is_empty());
    let mut s = state.settings.lock().unwrap();
    let changed = match level.as_str() {
        "focus" => { s.focus = playlist_id; Level::Focus }
        "power" => { s.power = playlist_id; Level::Power }
        _ => return Err(format!("unknown level: {level}")),
    };
    *state.remapped.lock().unwrap() = Some(changed);
    save_settings(&state, &s)
}

#[tauri::command]
async fn set_client_id(value: String, app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    let new = Some(value.trim().to_string()).filter(|v| !v.is_empty());
    let before = spotify_auth::effective_client_id();
    {
        let mut s = state.settings.lock().unwrap();
        s.client_id = new.clone();
        save_settings(&state, &s)?;
    }
    spotify_auth::set_settings_client_id(new);
    if spotify_auth::effective_client_id() != before {
        spotify_auth::logout().await?;
        clear_auto_cache(&state, None);
        let level = state.engine.lock().unwrap().level();
        *state.remapped.lock().unwrap() = Some(level);
        let _ = app.emit("auth", json!({ "logged_in": false }));
    }
    Ok(spotify_auth::effective_client_id().is_some())
}

#[tauri::command]
fn set_feature(name: String, on: bool, state: State<'_, AppState>) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    match name.as_str() {
        "pace" => s.use_pace = on,
        "pairs" => s.use_pairs = on,
        "desktops" => s.use_desktops = on,
        _ => return Err(format!("unknown feature: {name}")),
    }
    save_settings(&state, &s)
}

#[tauri::command]
fn set_query(level: String, query: String, state: State<'_, AppState>) -> Result<String, String> {
    let query = query.trim().to_string();
    let mut s = state.settings.lock().unwrap();
    let changed = match level.as_str() {
        "focus" => { s.focus_query = query; Level::Focus }
        "power" => { s.power_query = query; Level::Power }
        _ => return Err(format!("unknown level: {level}")),
    };
    clear_auto_cache(&state, Some(changed));
    *state.remapped.lock().unwrap() = Some(changed);
    save_settings(&state, &s)?;
    Ok(s.query_for(changed))
}

#[tauri::command]
fn set_switch_sensitivity(value: f64, state: State<'_, AppState>) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    s.switch_sensitivity = settings::sanitize_switch(value);
    save_settings(&state, &s)?;
    state.engine.lock().unwrap().set_switch_sensitivity(s.switch_sensitivity);
    Ok(())
}

#[tauri::command]
fn set_sensitivity(value: f64, state: State<'_, AppState>) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    s.sensitivity = settings::sanitize(value);
    save_settings(&state, &s)?;
    state.engine.lock().unwrap().set_sensitivity(s.sensitivity);
    Ok(())
}

#[tauri::command]
fn set_paused(paused: bool, app: AppHandle, state: State<'_, AppState>) {
    apply_paused(&app, &state, paused);
}

/// (target, source label, Ok(playlist name if known) or the error message)
type PlayResult = Arc<Mutex<Option<(Target, String, Result<Option<String>, String>)>>>;

async fn run_loop(app: AppHandle, counters: Arc<input::Counters>) {
    let mut switcher = spotify_player::Switcher::default();
    let mut retry_at: Option<Instant> = None;
    let mut in_flight = false;
    let mut pending_remap: Option<Level> = None;
    let mut debounce = Debounce::new();
    let mut announced: Option<Pair> = None;
    let mut desktop_debounce = DesktopDebounce::default();
    let mut announced_desktop: Option<(Option<(u32, u32)>, bool)> = None;
    let finished: PlayResult = Arc::new(Mutex::new(None));
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let state = app.state::<AppState>();
        let (keys, clicks, px, switches) = counters.take();
        let paused = state.paused.load(Ordering::Relaxed);
        let (score, level) = {
            let mut engine = state.engine.lock().unwrap();
            let level = if paused { None } else { Some(engine.tick(keys, clicks, px, switches)) };
            (engine.score(), level)
        };
        let _ = app.emit("pace", json!({
            "score": score,
            "level": level.map(level_name),
            "paused": paused,
        }));

        if let Some((played, source, result)) = finished.lock().unwrap().take() {
            in_flight = false;
            match result {
                Ok(name) => {
                    switcher.mark_played(&played);
                    let (body, tray) = now_playing_text(name.as_deref(), &played, &source);
                    let _ = state.now_playing_item.set_text(tray);
                    if let Err(e) = app.notification().builder().title("Auto Spotify").body(body).show() {
                        eprintln!("notification failed: {e}");
                    }
                    retry_at = None;
                    let _ = app.emit("status", "");
                }
                Err(msg) => {
                    retry_at = Some(Instant::now() + RETRY_BACKOFF);
                    if msg.starts_with("LOGIN_REQUIRED:") {
                        let _ = app.emit("auth", json!({ "logged_in": false }));
                    }
                    let _ = app.emit("status", msg);
                }
            }
        }

        if let Some(l) = state.remapped.lock().unwrap().take() {
            pending_remap = Some(l);
        }
        // Paused: the debounce is left untouched (state kept, nothing plays); it resumes on unpause.
        let Some(level) = level else { continue };

        let running = state.running_apps.lock().unwrap().clone();
        let (pairs, use_pace, use_pairs, use_desktops) = {
            let s = state.settings.lock().unwrap();
            (s.pairs.clone(), s.use_pace, s.use_pairs, s.use_desktops)
        };
        debounce.drop_if_removed(&pairs);
        let active = debounce.update(Instant::now(), pairs::best_match(&pairs, &running)).cloned();
        let active = if use_pairs { active } else { None };
        if active != announced {
            *state.active_pair.lock().unwrap() = active.clone();
            let _ = app.emit("pair", active.as_ref().map(|p| json!({ "apps": p.apps, "target": p.target })));
            announced = active.clone();
        }
        let desktop = *state.desktop.lock().unwrap();
        let settled = desktop_debounce.update(Instant::now(), desktop.map(|(c, _)| c));
        let desktop_rule = {
            let s = state.settings.lock().unwrap();
            settled
                .filter(|_| use_desktops)
                .and_then(|i| s.desktops.get(i as usize).cloned().flatten())
        };
        let announce = (desktop, desktop_rule.is_some());
        state.desktop_rule_active.store(announce.1, Ordering::Relaxed);
        if announced_desktop != Some(announce) {
            if let Some((current, count)) = desktop {
                let _ = app.emit("desktop", json!({ "current": current, "count": count, "rule_active": announce.1 }));
            } else {
                let _ = app.emit("desktop", json!({ "current": null, "count": null, "rule_active": false }));
            }
            announced_desktop = Some(announce);
        }
        let Some(target) = effective(desktop_rule.as_ref(), active.as_ref(), use_pace.then_some(level)) else {
            continue;
        };

        if !in_flight {
            let remap = pending_remap.take();
            if remap.is_some() && remap == mode_level(&target) {
                switcher.reset();
                retry_at = None;
            }
        }
        if in_flight || !switcher.needs_switch(&target) || retry_at.is_some_and(|t| Instant::now() < t) {
            continue;
        }
        let (playlist, query) = match mode_level(&target) {
            Some(l) => {
                let s = state.settings.lock().unwrap();
                (s.playlist_for(l).map(str::to_owned), s.query_for(l))
            }
            None => (None, String::new()),
        };
        // Read the cache entry and its generation together so a later clear invalidates this play.
        let (cached, generation) = {
            let c = state.auto_cache.lock().unwrap();
            (mode_level(&target).and_then(|l| c.targets[l as usize].clone()), c.generation)
        };
        let source = match (&desktop_rule, &active, settled) {
            (Some(_), _, Some(i)) => format!("Desktop {}", i + 1),
            (None, Some(p), _) => format!("App pair: {}", p.apps.join(" + ")),
            _ => match target {
                Target::Power => "Power mode".to_string(),
                _ => "Focus mode".to_string(),
            },
        };
        in_flight = true;
        let finished = finished.clone();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let name_of = |id: &str| app.state::<AppState>().playlist_names.lock().unwrap().get(id).cloned();
            let result = match (mode_level(&target), playlist, cached) {
                (None, _, _) => match &target {
                    Target::Playlist(id) => spotify_player::play_playlist(id).await.map(|()| name_of(id)),
                    _ => unreachable!("modes have a level"),
                },
                // A manual mapping beats auto lofi.
                (Some(_), Some(id), _) => spotify_player::play_playlist(&id).await.map(|()| name_of(&id)),
                (Some(level), None, Some((cached, name))) => match spotify_player::play(&cached).await {
                    Ok(()) => Ok(name),
                    Err(e) => {
                        // A dead cached target would otherwise be retried forever.
                        if !matches!(
                            e,
                            spotify_player::PlayError::LoginRequired(_)
                                | spotify_player::PlayError::Premium
                                | spotify_player::PlayError::NoDevice
                        ) {
                            clear_auto_cache(&app.state::<AppState>(), Some(level));
                        }
                        Err(e.to_string())
                    }
                },
                (Some(level), None, None) => match spotify_player::play_auto(&query).await {
                    Ok((played, name)) => {
                        let state = app.state::<AppState>();
                        let mut c = state.auto_cache.lock().unwrap();
                        if c.generation == generation {
                            c.targets[level as usize] = Some((played, name.clone()));
                        }
                        Ok(name)
                    }
                    Err(e) => Err(e.to_string()),
                },
            };
            *finished.lock().unwrap() = Some((target, source, result));
        });
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let settings_path = app.path().app_config_dir()?.join("settings.json");
            let settings = settings::load(&settings_path);
            spotify_auth::set_settings_client_id(settings.client_id.clone());

            let counters = Arc::new(input::Counters::default());
            let (input_notice, input_error) = match input::start(counters.clone()) {
                Ok(warning) => (warning, None),
                Err(e) => (Some(e.clone()), Some(e)),
            };
            if let Some(e) = input_error {
                eprintln!("input capture failed: {e}");
            }

            let now_playing_item = MenuItem::with_id(app, "now_playing", "Now playing: —", false, None::<&str>)?;
            let show = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
            let pause_item = MenuItem::with_id(app, "pause", pause_label(false), true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&now_playing_item, &show, &pause_item, &quit])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_window(app),
                    "pause" => {
                        let state = app.state::<AppState>();
                        let paused = !state.paused.load(Ordering::Relaxed);
                        apply_paused(app, &state, paused);
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            let running_apps = Arc::new(Mutex::new(Vec::new()));
            {
                let running_apps = running_apps.clone();
                std::thread::spawn(move || {
                    let mut scanner = match apps::AppScanner::new() {
                        Ok(s) => s,
                        Err(e) => {
                            eprintln!("app scanner unavailable, pairs disabled: {e}");
                            return;
                        }
                    };
                    loop {
                        *running_apps.lock().unwrap() = scanner.scan();
                        std::thread::sleep(Duration::from_secs(5));
                    }
                });
            }

            let desktop = Arc::new(Mutex::new(None));
            {
                let desktop = desktop.clone();
                std::thread::spawn(move || {
                    let mut reader = desktop::DesktopReader::new();
                    loop {
                        *desktop.lock().unwrap() = reader.current();
                        std::thread::sleep(Duration::from_millis(500));
                    }
                });
            }

            app.manage(AppState {
                auto_cache: Mutex::new(AutoCache::default()),
                engine: Mutex::new({
                    let mut e = PaceEngine::new(settings.sensitivity);
                    e.set_switch_sensitivity(settings.switch_sensitivity);
                    e
                }),
                settings: Mutex::new(settings),
                settings_path,
                paused: AtomicBool::new(false),
                running_apps,
                active_pair: Mutex::new(None),
                desktop,
                desktop_rule_active: AtomicBool::new(false),
                remapped: Mutex::new(None),
                input_notice,
                pause_item,
                now_playing_item,
                playlist_names: Mutex::new(Default::default()),
            });
            tauri::async_runtime::spawn(run_loop(app.handle().clone(), counters));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state, login, logout, list_playlists, set_mapping, set_query, set_client_id, set_feature, set_sensitivity, set_switch_sensitivity, set_paused,
            running_apps, add_pair, remove_pair, set_desktop_rule
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_playing_text_names_and_truncates() {
        let (body, tray) = now_playing_text(Some("Lofi"), &Target::Focus, "Desktop 2");
        assert_eq!(body, "Now playing: Lofi\nDesktop 2");
        assert_eq!(tray, "Now playing: Lofi (Desktop 2)");
        let (body, tray) = now_playing_text(None, &Target::Power, "Power mode");
        assert_eq!(body, "Now playing: Power mode\nPower mode");
        assert_eq!(tray, "Now playing: Power mode (Power mode)");
        assert!(now_playing_text(None, &Target::Playlist("x".into()), "s").0.starts_with("Now playing: your playlist"));
        let long = "x".repeat(100);
        let tray = now_playing_text(Some(&long), &Target::Focus, "Focus mode").1;
        assert_eq!(tray.chars().count(), 60);
        assert!(tray.ends_with('…'));
    }

    #[test]
    fn desktop_rule_beats_pair_beats_pace() {
        let p = Pair { apps: vec!["a".into()], target: Target::Playlist("x".into()) };
        let rule = Target::Power;
        let (f, pw) = (Some(Level::Focus), Some(Level::Power));
        assert_eq!(effective(Some(&rule), Some(&p), f), Some(Target::Power));
        assert_eq!(effective(None, Some(&p), f), Some(Target::Playlist("x".into())));
        assert_eq!(effective(None, None, pw), Some(Target::Power));
        assert_eq!(effective(None, None, f), Some(Target::Focus));
    }

    #[test]
    fn toggled_off_layers_give_none_or_next_layer() {
        let p = Pair { apps: vec!["a".into()], target: Target::Playlist("x".into()) };
        let rule = Target::Power;
        // Desktops off (rule None): the pair wins; pairs also off: pace; pace also off: nothing.
        assert_eq!(effective(None, Some(&p), Some(Level::Focus)), Some(Target::Playlist("x".into())));
        assert_eq!(effective(None, None, Some(Level::Focus)), Some(Target::Focus));
        assert_eq!(effective(None, None, None), None);
        // Pace off alone: rules and pairs still apply.
        assert_eq!(effective(Some(&rule), None, None), Some(Target::Power));
        assert_eq!(effective(None, Some(&p), None), Some(Target::Playlist("x".into())));
    }

    #[test]
    fn put_desktop_rule_grows_trims_and_validates() {
        let mut v = Vec::new();
        put_desktop_rule(&mut v, 2, Some(Target::Focus)).unwrap();
        assert_eq!(v, vec![None, None, Some(Target::Focus)]);
        put_desktop_rule(&mut v, 0, Some(Target::Power)).unwrap();
        put_desktop_rule(&mut v, 2, None).unwrap();
        assert_eq!(v, vec![Some(Target::Power)]);
        assert!(put_desktop_rule(&mut v, 32, Some(Target::Focus)).is_err());
        assert!(put_desktop_rule(&mut v, 1, Some(Target::Playlist(" ".into()))).is_err());
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn mode_level_maps_modes_only() {
        assert_eq!(mode_level(&Target::Focus), Some(Level::Focus));
        assert_eq!(mode_level(&Target::Power), Some(Level::Power));
        assert_eq!(mode_level(&Target::Playlist("x".into())), None);
    }

    fn names(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn push_pair_validates() {
        let mut v = Vec::new();
        assert!(push_pair(&mut v, names(&[" ", ""]), Target::Focus).is_err());
        assert!(push_pair(&mut v, names(&["a"]), Target::Playlist(" ".into())).is_err());
        push_pair(&mut v, names(&["Code", "Slack"]), Target::Focus).unwrap();
        // Same set, different order/case, different target: still a duplicate.
        assert!(push_pair(&mut v, names(&["slack", "CODE"]), Target::Power).is_err());
        push_pair(&mut v, names(&["Code"]), Target::Power).unwrap();
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn pull_pair_checks_bounds() {
        let mut v = vec![Pair { apps: names(&["a"]), target: Target::Focus }];
        assert!(pull_pair(&mut v, 1).is_err());
        pull_pair(&mut v, 0).unwrap();
        assert!(v.is_empty());
    }
}
