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

#[cfg(not(target_os = "linux"))]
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
