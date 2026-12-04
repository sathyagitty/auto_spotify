//! Lists the names of running processes (open apps) for app pairs.

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

pub struct AppScanner {
    sys: System,
}

impl AppScanner {
    /// `System::new` returns a `Result` in sysinfo 0.40.
    pub fn new() -> Result<Self, String> {
        let sys = System::new().map_err(|e| format!("process scanner init failed: {e}"))?;
        Ok(Self { sys })
    }

    /// Refreshes processes only and returns their names, trimmed, sorted and deduped.
    /// Case is kept as reported; matching is case-insensitive in pairs.rs.
    pub fn scan(&mut self) -> Vec<String> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().without_tasks(),
        );
        let mut names: Vec<String> = self
            .sys
            .processes()
            .values()
            .map(|p| p.name().to_string_lossy().trim().to_string())
            .filter(|n| !n.is_empty())
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_lists_running_processes() {
        let names = AppScanner::new().unwrap().scan();
        assert!(!names.is_empty());
        assert!(names.iter().all(|n| n == n.trim() && !n.is_empty()));
        assert!(names.windows(2).all(|w| w[0] < w[1]));
    }
}
