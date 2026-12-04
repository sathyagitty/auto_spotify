//! Virtual desktop detection (Linux X11/Xwayland via root window properties) and the 5 s debounce.

use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_secs(5);

/// Reports the desktop index as active only after it stayed the same for `DEBOUNCE`.
#[derive(Default)]
pub struct DesktopDebounce {
    active: Option<u32>,
    candidate: Option<u32>,
    since: Option<Instant>,
}

impl DesktopDebounce {
    pub fn update(&mut self, now: Instant, current: Option<u32>) -> Option<u32> {
        if current != self.candidate {
            self.candidate = current;
            self.since = Some(now);
        }
        if self.candidate != self.active && self.since.is_some_and(|s| now.duration_since(s) >= DEBOUNCE) {
            self.active = self.candidate;
        }
        self.active
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::time::{Duration, Instant};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, Window};
    use x11rb::rust_connection::RustConnection;

    const RECONNECT: Duration = Duration::from_secs(30);

    struct Conn {
        conn: RustConnection,
        root: Window,
        current: u32,
        count: u32,
    }

    pub struct DesktopReader {
        conn: Option<Conn>,
        retry_at: Option<Instant>,
    }

    fn connect() -> Option<Conn> {
        std::env::var_os("DISPLAY")?;
        let (conn, screen) = RustConnection::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atom = |name: &[u8]| conn.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom);
        let current = atom(b"_NET_CURRENT_DESKTOP")?;
        let count = atom(b"_NET_NUMBER_OF_DESKTOPS")?;
        Some(Conn { conn, root, current, count })
    }

    impl Conn {
        fn cardinal(&self, atom: u32) -> Option<u32> {
            let reply = self.conn.get_property(false, self.root, atom, AtomEnum::CARDINAL, 0, 1).ok()?.reply().ok()?;
            reply.value32()?.next()
        }
    }

    impl DesktopReader {
        pub fn new() -> Self {
            DesktopReader { conn: None, retry_at: None }
        }

        /// (current 0-based, count); None when X is unavailable or the properties are missing.
        pub fn current(&mut self) -> Option<(u32, u32)> {
            if self.conn.is_none() {
                if self.retry_at.is_some_and(|t| Instant::now() < t) {
                    return None;
                }
                self.conn = connect();
                if self.conn.is_none() {
                    self.retry_at = Some(Instant::now() + RECONNECT);
                    return None;
                }
            }
            let c = self.conn.as_ref()?;
            // `cardinal` returns None on a dead connection or missing property; drop the
            // connection so it is re-established (at most every 30 s).
            match (c.cardinal(c.current), c.cardinal(c.count)) {
                (Some(cur), Some(n)) => Some((cur, n)),
                _ => {
                    self.conn = None;
                    self.retry_at = Some(Instant::now() + RECONNECT);
                    None
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    //! Experimental: private CoreGraphics/SkyLight symbols resolved at runtime; any miss means "unsupported".
    use core_foundation::array::{CFArray, CFArrayRef};
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use std::ffi::{CStr, c_void};
    use std::mem::transmute;

    type MainConn = unsafe extern "C" fn() -> i32;
    type ActiveSpace = unsafe extern "C" fn(i32) -> u64;
    type DisplaySpaces = unsafe extern "C" fn(i32) -> CFArrayRef;
    type Dict = CFDictionary<CFString, CFType>;

    pub struct DesktopReader {
        fns: Option<(MainConn, ActiveSpace, DisplaySpaces)>,
    }

    /// Looks up the first framework/prefix pair that exports all three functions.
    fn resolve() -> Option<(MainConn, ActiveSpace, DisplaySpaces)> {
        let libs: [(&CStr, &str); 2] = [
            (c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", "SLS"),
            (c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics", "CGS"),
        ];
        for (path, prefix) in libs {
            // SAFETY: dlopen with a valid NUL-terminated path; a null result is handled.
            let h = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
            if h.is_null() {
                continue;
            }
            let sym = |name: &str| {
                let n = std::ffi::CString::new(format!("{prefix}{name}")).ok()?;
                // SAFETY: `h` is a live handle and `n` is NUL-terminated; a null result is handled.
                let p = unsafe { libc::dlsym(h, n.as_ptr()) };
                (!p.is_null()).then_some(p)
            };
            if let (Some(a), Some(b), Some(c)) =
                (sym("MainConnectionID"), sym("GetActiveSpace"), sym("CopyManagedDisplaySpaces"))
            {
                // SAFETY: these private functions have the documented-by-reverse-engineering
                // signatures declared above (cid -> id, cid -> space id, cid -> owned CFArray).
                return Some(unsafe {
                    (transmute::<*mut c_void, MainConn>(a), transmute::<*mut c_void, ActiveSpace>(b), transmute::<*mut c_void, DisplaySpaces>(c))
                });
            }
        }
        None
    }

    fn int(d: &Dict, key: &str) -> Option<i64> {
        d.find(&CFString::new(key))?.downcast::<CFNumber>()?.to_i64()
    }

    impl DesktopReader {
        pub fn new() -> Self {
            DesktopReader { fns: resolve() }
        }

        /// (current 0-based, count of normal desktops on the active display); None if unsupported,
        /// on a fullscreen space, or if the active space is not found.
        pub fn current(&mut self) -> Option<(u32, u32)> {
            let (conn, active, spaces) = self.fns?;
            // SAFETY: the resolved functions take/return plain integers; the array is owned
            // (Copy rule), so wrapping it under the create rule releases it exactly once.
            let (active, displays) = unsafe {
                let cid = conn();
                let raw = spaces(cid);
                if raw.is_null() {
                    return None;
                }
                (active(cid), CFArray::<Dict>::wrap_under_create_rule(raw))
            };
            let key = CFString::new("Spaces");
            for display in displays.iter() {
                let Some(list) = display.find(&key).and_then(|v| v.downcast::<CFArray>()) else { continue };
                // SAFETY: the "Spaces" array holds dictionaries; retaining (Get rule) re-types the same array.
                let list = unsafe { CFArray::<Dict>::wrap_under_get_rule(list.as_concrete_TypeRef()) };
                let mut ids = Vec::new();
                let mut found = None;
                for space in list.iter() {
                    let id = int(&space, "id64").or_else(|| int(&space, "ManagedSpaceID"))? as u64;
                    if id == active {
                        found = Some((ids.len(), int(&space, "type")?));
                    }
                    if int(&space, "type") == Some(0) {
                        ids.push(id);
                    }
                }
                if let Some((idx, kind)) = found {
                    return (kind == 0).then_some((idx as u32, ids.len() as u32));
                }
            }
            None
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod imp {
    pub struct DesktopReader;

    impl DesktopReader {
        pub fn new() -> Self {
            DesktopReader
        }
        pub fn current(&mut self) -> Option<(u32, u32)> {
            None
        }
    }
}

pub use imp::DesktopReader;

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(t: Instant, s: u64) -> Instant {
        t + Duration::from_secs(s)
    }

    #[test]
    fn activates_after_5s() {
        let t = Instant::now();
        let mut d = DesktopDebounce::default();
        assert_eq!(d.update(t, Some(1)), None);
        assert_eq!(d.update(secs(t, 4), Some(1)), None);
        assert_eq!(d.update(secs(t, 5), Some(1)), Some(1));
    }

    #[test]
    fn quick_pass_through_changes_nothing() {
        let t = Instant::now();
        let mut d = DesktopDebounce::default();
        d.update(t, Some(0));
        assert_eq!(d.update(secs(t, 5), Some(0)), Some(0));
        assert_eq!(d.update(secs(t, 6), Some(1)), Some(0));
        assert_eq!(d.update(secs(t, 8), Some(0)), Some(0));
        assert_eq!(d.update(secs(t, 20), Some(0)), Some(0));
    }

    #[test]
    fn move_waits_5s_and_unavailable_clears() {
        let t = Instant::now();
        let mut d = DesktopDebounce::default();
        d.update(t, Some(0));
        d.update(secs(t, 5), Some(0));
        assert_eq!(d.update(secs(t, 6), Some(2)), Some(0));
        assert_eq!(d.update(secs(t, 10), Some(2)), Some(0));
        assert_eq!(d.update(secs(t, 11), Some(2)), Some(2));
        assert_eq!(d.update(secs(t, 12), None), Some(2));
        assert_eq!(d.update(secs(t, 17), None), None);
    }

    #[test]
    #[ignore = "needs a running X/Xwayland display"]
    fn real_read() {
        println!("desktop = {:?}", DesktopReader::new().current());
    }
}
