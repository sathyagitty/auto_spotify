//! Global input capture. Counts events only; key/button values are never stored.
#[cfg(not(target_os = "macos"))]
use rdev::{EventType, Key, listen};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// Per-second accumulators shared between the capture thread and the app loop.
#[derive(Default)]
pub struct Counters {
    keys: AtomicU32,
    clicks: AtomicU32,
    switches: AtomicU32,
    mouse_px: Mutex<f64>,
}

impl Counters {
    /// Returns (keys, clicks, mouse_px, switches) since the last call and resets them.
    pub fn take(&self) -> (u32, u32, f64, u32) {
        let mut px = self.mouse_px.lock().unwrap_or_else(|e| e.into_inner());
        let px_val = std::mem::take(&mut *px);
        (
            self.keys.swap(0, Ordering::Relaxed),
            self.clicks.swap(0, Ordering::Relaxed),
            px_val,
            self.switches.swap(0, Ordering::Relaxed),
        )
    }

    fn add_mouse(&self, d: f64) {
        *self.mouse_px.lock().unwrap_or_else(|e| e.into_inner()) += d;
    }
}

/// Keys relevant to window switching (Alt/Super/Meta + Tab). Nothing else is tracked.
#[derive(Clone, Copy)]
enum SwitchKey {
    Alt(bool),  // bool: right-hand key
    Meta(bool),
    Tab,
}

/// Detects Alt/Super + Tab shortcuts from key down/up events.
#[derive(Default)]
struct SwitchTracker {
    held: [bool; 4],
    tab_down: bool,
}

impl SwitchTracker {
    /// Feed one key down/up (not autorepeat). Returns true when it completes a switch.
    fn key(&mut self, key: SwitchKey, down: bool) -> bool {
        match key {
            SwitchKey::Alt(r) => self.held[r as usize] = down,
            SwitchKey::Meta(r) => self.held[2 + r as usize] = down,
            SwitchKey::Tab => {
                let fresh = down && !self.tab_down;
                self.tab_down = down;
                return fresh && self.held.iter().any(|&h| h);
            }
        }
        false
    }
}

/// True when the session is Wayland. Takes env values as params for testability.
fn is_wayland(session_type: Option<&str>, wayland_display: Option<&str>) -> bool {
    match session_type {
        Some("wayland") => true,
        Some("x11") => false,
        _ => wayland_display.is_some_and(|d| !d.is_empty()),
    }
}

/// Ok(Some(warning)) when only part of the input (keyboard or pointer) is readable.
pub fn start(counters: Arc<Counters>) -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    {
        let st = std::env::var("XDG_SESSION_TYPE").ok();
        let wd = std::env::var("WAYLAND_DISPLAY").ok();
        if is_wayland(st.as_deref(), wd.as_deref()) {
            return start_evdev(counters);
        }
    }
    #[cfg(target_os = "macos")]
    {
        const MISSING: &str = "Accessibility permission missing: grant Accessibility access to this app in System Settings > Privacy & Security, then restart it";
        if !macos_accessibility_client::accessibility::application_is_trusted_with_prompt() {
            return Err(MISSING.into());
        }
        start_macos_tap(counters).map_err(|()| MISSING.to_string())?;
        Ok(None)
    }
    #[cfg(not(target_os = "macos"))]
    {
        start_rdev(counters);
        Ok(None)
    }
}

/// What one evdev event means for the counters. Key codes are never kept.
#[cfg(target_os = "linux")]
#[derive(Debug, PartialEq)]
enum Classified {
    Key,
    Click,
    Dx(i32),
    Dy(i32),
    Ignore,
}

#[cfg(target_os = "linux")]
fn classify(ev: &evdev::InputEvent) -> Classified {
    use evdev::{EventType, RelativeAxisCode};
    match ev.event_type() {
        EventType::KEY if ev.value() == 1 => {
            match ev.code() {
                0x110..0x120 => Classified::Click,
                0..0x100 => Classified::Key,
                _ => Classified::Ignore,
            }
        }
        EventType::RELATIVE if ev.code() == RelativeAxisCode::REL_X.0 => Classified::Dx(ev.value()),
        EventType::RELATIVE if ev.code() == RelativeAxisCode::REL_Y.0 => Classified::Dy(ev.value()),
        _ => Classified::Ignore,
    }
}

/// Total pointer distance over a batch: sqrt(dx^2+dy^2) per SYN frame, summed.
#[cfg(target_os = "linux")]
fn mouse_distance(events: &[evdev::InputEvent]) -> f64 {
    let (mut dx, mut dy, mut total) = (0i64, 0i64, 0.0f64);
    for ev in events {
        if ev.event_type() == evdev::EventType::SYNCHRONIZATION {
            total += ((dx * dx + dy * dy) as f64).sqrt();
            (dx, dy) = (0, 0);
            continue;
        }
        match classify(ev) {
            Classified::Dx(v) => dx += v as i64,
            Classified::Dy(v) => dy += v as i64,
            _ => {}
        }
    }
    total
}

#[cfg(target_os = "linux")]
fn switch_key(code: u16) -> Option<SwitchKey> {
    use evdev::KeyCode;
    match KeyCode::new(code) {
        KeyCode::KEY_LEFTALT => Some(SwitchKey::Alt(false)),
        KeyCode::KEY_RIGHTALT => Some(SwitchKey::Alt(true)),
        KeyCode::KEY_LEFTMETA => Some(SwitchKey::Meta(false)),
        KeyCode::KEY_RIGHTMETA => Some(SwitchKey::Meta(true)),
        KeyCode::KEY_TAB => Some(SwitchKey::Tab),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn start_evdev(counters: Arc<Counters>) -> Result<Option<String>, String> {
    use evdev::{KeyCode, RelativeAxisCode};
    let is_kb = |d: &evdev::Device| {
        d.supported_keys().is_some_and(|k| k.contains(KeyCode::KEY_A))
    };
    let is_ptr = |d: &evdev::Device| {
        d.supported_relative_axes()
            .is_some_and(|r| r.contains(RelativeAxisCode::REL_X))
    };
    let devices: Vec<evdev::Device> = evdev::enumerate()
        .map(|(_, d)| d)
        .filter(|d| is_kb(d) || is_ptr(d))
        .collect();
    let (has_kb, has_ptr) = (devices.iter().any(is_kb), devices.iter().any(is_ptr));
    if devices.is_empty() {
        return Err("No readable input devices in /dev/input. Run `sudo usermod -aG input $USER`, then log out and back in.".into());
    }
    for mut dev in devices {
        let counters = Arc::clone(&counters);
        std::thread::spawn(move || {
            let mut tracker = SwitchTracker::default();
            loop {
                let events = match dev.fetch_events() {
                    Ok(e) => e,
                    Err(e) => {
                        eprintln!("input device stopped: {e}");
                        return;
                    }
                };
                let events: Vec<_> = events.collect();
                for ev in &events {
                    if ev.event_type() == evdev::EventType::KEY && ev.value() != 2 {
                        if let Some(k) = switch_key(ev.code()) {
                            if tracker.key(k, ev.value() == 1) {
                                counters.switches.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                    match classify(ev) {
                        Classified::Key => {
                            counters.keys.fetch_add(1, Ordering::Relaxed);
                        }
                        Classified::Click => {
                            counters.clicks.fetch_add(1, Ordering::Relaxed);
                        }
                        _ => {}
                    }
                }
                let d = mouse_distance(&events);
                if d > 0.0 {
                    counters.add_mouse(d);
                }
            }
        });
    }
    Ok(match (has_kb, has_ptr) {
        (true, false) => Some("Only keyboards are readable; mouse movement and clicks are not being counted.".into()),
        (false, true) => Some("Only pointing devices are readable; typing is not being counted.".into()),
        _ => None,
    })
}

#[cfg(not(target_os = "macos"))]
fn rdev_switch_key(k: Key) -> Option<SwitchKey> {
    match k {
        Key::Alt => Some(SwitchKey::Alt(false)),
        Key::AltGr => Some(SwitchKey::Alt(true)),
        Key::MetaLeft => Some(SwitchKey::Meta(false)),
        Key::MetaRight => Some(SwitchKey::Meta(true)),
        Key::Tab => Some(SwitchKey::Tab),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
fn start_rdev(counters: Arc<Counters>) {
    std::thread::spawn(move || {
        let mut last: Option<(f64, f64)> = None;
        let mut tracker = SwitchTracker::default();
        let res = listen(move |ev| match ev.event_type {
            EventType::KeyPress(k) => {
                counters.keys.fetch_add(1, Ordering::Relaxed);
                if let Some(k) = rdev_switch_key(k) {
                    if tracker.key(k, true) {
                        counters.switches.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            EventType::KeyRelease(k) => {
                if let Some(k) = rdev_switch_key(k) {
                    tracker.key(k, false);
                }
            }
            EventType::ButtonPress(_) => {
                counters.clicks.fetch_add(1, Ordering::Relaxed);
            }
            EventType::MouseMove { x, y } => {
                if let Some((px, py)) = last {
                    counters.add_mouse(((x - px).powi(2) + (y - py).powi(2)).sqrt());
                }
                last = Some((x, y));
            }
            _ => {}
        });
        if let Err(e) = res {
            eprintln!("input capture stopped: {e:?}");
        }
    });
}

/// macOS virtual keycodes (kVK_*) for the switch-relevant keys. Never maps characters.
#[cfg(target_os = "macos")]
fn mac_switch_key(keycode: i64) -> Option<SwitchKey> {
    match keycode {
        58 => Some(SwitchKey::Alt(false)),
        61 => Some(SwitchKey::Alt(true)),
        55 => Some(SwitchKey::Meta(false)),
        54 => Some(SwitchKey::Meta(true)),
        48 => Some(SwitchKey::Tab),
        _ => None,
    }
}

/// For a FlagsChanged event on a modifier key: is it now pressed? Uses CGEventFlags bits.
#[cfg(target_os = "macos")]
fn mac_modifier_down(key: SwitchKey, flags: u64) -> bool {
    const ALTERNATE: u64 = 0x0008_0000;
    const COMMAND: u64 = 0x0010_0000;
    match key {
        SwitchKey::Alt(_) => flags & ALTERNATE != 0,
        SwitchKey::Meta(_) => flags & COMMAND != 0,
        SwitchKey::Tab => false,
    }
}

/// Listen-only CGEventTap. Unlike rdev it never converts keys to strings, which
/// macOS requires to happen on the main queue. Err(()) if the tap can't be created.
#[cfg(target_os = "macos")]
fn start_macos_tap(counters: Arc<Counters>) -> Result<(), ()> {
    use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
    use core_graphics::event::{
        CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
        CallbackResult, EventField,
    };
    use core_foundation::base::TCFType;
    use core_foundation::mach_port::CFMachPortRef;
    use std::sync::atomic::AtomicUsize;
    unsafe extern "C" {
        // core-graphics 0.25 only exposes this through CGEventTap::enable (needs the tap itself).
        fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let port = Arc::new(AtomicUsize::new(0));
        let cb_port = Arc::clone(&port);
        let state = Mutex::new((None::<(f64, f64)>, SwitchTracker::default()));
        let tap = CGEventTap::new(
            CGEventTapLocation::HID,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            vec![
                CGEventType::MouseMoved,
                CGEventType::LeftMouseDragged,
                CGEventType::RightMouseDragged,
                CGEventType::OtherMouseDragged,
                CGEventType::LeftMouseDown,
                CGEventType::RightMouseDown,
                CGEventType::OtherMouseDown,
                CGEventType::KeyDown,
                CGEventType::KeyUp,
                CGEventType::FlagsChanged,
            ],
            move |_, ty, ev| {
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                let (last, tracker) = &mut *st;
                let keycode = || ev.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                match ty {
                    CGEventType::KeyDown => {
                        counters.keys.fetch_add(1, Ordering::Relaxed);
                        if let Some(k) = mac_switch_key(keycode()) {
                            if tracker.key(k, true) {
                                counters.switches.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                    CGEventType::KeyUp => {
                        if let Some(k) = mac_switch_key(keycode()) {
                            tracker.key(k, false);
                        }
                    }
                    CGEventType::FlagsChanged => {
                        if let Some(k) = mac_switch_key(keycode()) {
                            let down = mac_modifier_down(k, ev.get_flags().bits());
                            if down {
                                counters.keys.fetch_add(1, Ordering::Relaxed);
                            }
                            tracker.key(k, down);
                        }
                    }
                    CGEventType::LeftMouseDown
                    | CGEventType::RightMouseDown
                    | CGEventType::OtherMouseDown => {
                        counters.clicks.fetch_add(1, Ordering::Relaxed);
                    }
                    CGEventType::MouseMoved
                    | CGEventType::LeftMouseDragged
                    | CGEventType::RightMouseDragged
                    | CGEventType::OtherMouseDragged => {
                        let p = ev.location();
                        if let Some((px, py)) = *last {
                            counters.add_mouse(((p.x - px).powi(2) + (p.y - py).powi(2)).sqrt());
                        }
                        *last = Some((p.x, p.y));
                    }
                    CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                        let p = cb_port.load(Ordering::Acquire) as CFMachPortRef;
                        if !p.is_null() {
                            unsafe { CGEventTapEnable(p, true) };
                        }
                    }
                    _ => {}
                }
                CallbackResult::Keep
            },
        );
        let Ok(tap) = tap else {
            let _ = tx.send(Err(()));
            return;
        };
        let Ok(source) = tap.mach_port().create_runloop_source(0) else {
            let _ = tx.send(Err(()));
            return;
        };
        CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
        port.store(tap.mach_port().as_concrete_TypeRef() as usize, Ordering::Release);
        tap.enable();
        let _ = tx.send(Ok(()));
        CFRunLoop::run_current();
        eprintln!("input capture stopped");
    });
    rx.recv().unwrap_or(Err(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_accumulates_then_resets() {
        let c = Counters::default();
        c.keys.fetch_add(3, Ordering::Relaxed);
        c.clicks.fetch_add(2, Ordering::Relaxed);
        c.add_mouse(1.5);
        c.add_mouse(2.0);
        c.switches.fetch_add(1, Ordering::Relaxed);
        assert_eq!(c.take(), (3, 2, 3.5, 1));
        assert_eq!(c.take(), (0, 0, 0.0, 0));
    }

    #[test]
    fn switch_tracker() {
        use SwitchKey::*;
        let mut t = SwitchTracker::default();
        assert!(!t.key(Tab, true)); // no modifier
        t.key(Tab, false);
        t.key(Alt(false), true);
        assert!(t.key(Tab, true)); // Alt+Tab
        assert!(!t.key(Tab, true)); // repeat while held
        t.key(Tab, false);
        assert!(t.key(Tab, true)); // Tab again with Alt still held
        t.key(Tab, false);
        t.key(Alt(false), false);
        assert!(!t.key(Tab, true)); // Alt released
        t.key(Tab, false);
        t.key(Meta(true), true);
        assert!(t.key(Tab, true)); // Super+Tab
    }

    #[test]
    fn session_detection() {
        assert!(is_wayland(Some("wayland"), None));
        assert!(!is_wayland(Some("x11"), Some("wayland-0")));
        assert!(is_wayland(None, Some("wayland-0")));
        assert!(is_wayland(Some("tty"), Some("wayland-0")));
        assert!(!is_wayland(None, Some("")));
        assert!(!is_wayland(None, None));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_keycode_and_flag_mapping() {
        assert!(matches!(mac_switch_key(48), Some(SwitchKey::Tab)));
        assert!(matches!(mac_switch_key(55), Some(SwitchKey::Meta(false))));
        assert!(matches!(mac_switch_key(54), Some(SwitchKey::Meta(true))));
        assert!(matches!(mac_switch_key(58), Some(SwitchKey::Alt(false))));
        assert!(matches!(mac_switch_key(61), Some(SwitchKey::Alt(true))));
        assert!(mac_switch_key(0).is_none());
        assert!(mac_modifier_down(SwitchKey::Meta(false), 0x0010_0000));
        assert!(!mac_modifier_down(SwitchKey::Meta(false), 0x0008_0000));
        assert!(mac_modifier_down(SwitchKey::Alt(true), 0x0008_0000));
        assert!(!mac_modifier_down(SwitchKey::Alt(true), 0));
    }

    #[cfg(target_os = "linux")]
    mod evdev_tests {
        use super::super::*;
        use evdev::{EventType, InputEvent, KeyCode, RelativeAxisCode};

        fn key(code: KeyCode, v: i32) -> InputEvent {
            InputEvent::new(EventType::KEY.0, code.0, v)
        }

        #[test]
        fn key_press_counted() {
            assert_eq!(classify(&key(KeyCode::KEY_A, 1)), Classified::Key);
        }

        #[test]
        fn release_and_repeat_ignored() {
            assert_eq!(classify(&key(KeyCode::KEY_A, 0)), Classified::Ignore);
            assert_eq!(classify(&key(KeyCode::KEY_A, 2)), Classified::Ignore);
        }

        #[test]
        fn btn_left_is_click() {
            assert_eq!(classify(&key(KeyCode::BTN_LEFT, 1)), Classified::Click);
            assert_eq!(classify(&key(KeyCode::BTN_LEFT, 0)), Classified::Ignore);
        }

        #[test]
        fn rel_axes_classified_for_distance() {
            let x = InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, 3);
            let y = InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, -4);
            assert_eq!(classify(&x), Classified::Dx(3));
            assert_eq!(classify(&y), Classified::Dy(-4));
        }

        #[test]
        fn non_keyboard_buttons_ignored() {
            assert_eq!(classify(&key(KeyCode::BTN_TOUCH, 1)), Classified::Ignore);
            assert_eq!(classify(&key(KeyCode::BTN_TOOL_FINGER, 1)), Classified::Ignore);
            assert_eq!(classify(&key(KeyCode::BTN_TRIGGER, 1)), Classified::Ignore);
        }

        fn rel(axis: RelativeAxisCode, v: i32) -> InputEvent {
            InputEvent::new(EventType::RELATIVE.0, axis.0, v)
        }
        fn syn() -> InputEvent {
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0)
        }

        #[test]
        fn distance_per_frame_not_cancelled() {
            let evs = [
                rel(RelativeAxisCode::REL_X, 3),
                rel(RelativeAxisCode::REL_Y, 4),
                syn(),
                rel(RelativeAxisCode::REL_X, -3),
                rel(RelativeAxisCode::REL_Y, -4),
                syn(),
                rel(RelativeAxisCode::REL_X, 6),
                syn(),
            ];
            assert_eq!(mouse_distance(&evs), 16.0);
        }
    }
}
