//! App pairs: match running apps to a target, with a debounce. Pure, no I/O.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub const DEBOUNCE: Duration = Duration::from_secs(10);

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "kind", content = "id", rename_all = "lowercase")]
pub enum Target {
    Focus,
    Power,
    Playlist(String),
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Pair {
    #[serde(default)]
    pub name: String,
    pub apps: Vec<String>,
    pub target: Target,
}

/// The pair whose apps are all running (case-insensitive). Most apps wins; ties go to the first defined.
pub fn best_match<'a>(pairs: &'a [Pair], running: &[String]) -> Option<&'a Pair> {
    let running: Vec<String> = running.iter().map(|r| r.to_lowercase()).collect();
    let mut best: Option<(&Pair, usize)> = None;
    for p in pairs {
        let names: HashSet<String> = p.apps.iter().map(|a| a.to_lowercase()).collect();
        if names.is_empty() || !names.iter().all(|a| running.contains(a)) {
            continue;
        }
        if best.is_none_or(|(_, n)| names.len() > n) {
            best = Some((p, names.len()));
        }
    }
    best.map(|(p, _)| p)
}

/// Changes the active pair only after the candidate has stayed the same for `DEBOUNCE`.
#[derive(Default)]
pub struct Debounce {
    active: Option<Pair>,
    candidate: Option<Pair>,
    since: Option<Instant>,
}

impl Debounce {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed the current best match; returns the active pair.
    pub fn update(&mut self, now: Instant, candidate: Option<&Pair>) -> Option<&Pair> {
        if candidate != self.candidate.as_ref() {
            self.candidate = candidate.cloned();
            self.since = Some(now);
        }
        if self.candidate != self.active {
            if let Some(since) = self.since {
                if now.duration_since(since) >= DEBOUNCE {
                    self.active = self.candidate.clone();
                }
            }
        }
        self.active.as_ref()
    }

    /// Drop the active pair at once if it is no longer among `pairs`.
    pub fn drop_if_removed(&mut self, pairs: &[Pair]) {
        if self.active.as_ref().is_some_and(|a| !pairs.contains(a)) {
            self.active = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(apps: &[&str], target: Target) -> Pair {
        Pair { name: "n".into(), apps: apps.iter().map(|s| s.to_string()).collect(), target }
    }
    fn run(apps: &[&str]) -> Vec<String> {
        apps.iter().map(|s| s.to_string()).collect()
    }
    fn secs(t0: Instant, s: u64) -> Instant {
        t0 + Duration::from_secs(s)
    }

    #[test]
    fn case_insensitive() {
        let pairs = [pair(&["Code"], Target::Focus)];
        assert_eq!(best_match(&pairs, &run(&["code"])), Some(&pairs[0]));
        let pairs = [pair(&["code"], Target::Focus)];
        assert_eq!(best_match(&pairs, &run(&["CODE"])), Some(&pairs[0]));
    }

    #[test]
    fn partial_does_not_match() {
        let pairs = [pair(&["a", "b"], Target::Focus)];
        assert_eq!(best_match(&pairs, &run(&["a"])), None);
    }

    #[test]
    fn most_apps_wins() {
        let pairs = [pair(&["a"], Target::Focus), pair(&["a", "b"], Target::Power)];
        assert_eq!(best_match(&pairs, &run(&["a", "b"])), Some(&pairs[1]));
    }

    #[test]
    fn duplicate_names_do_not_inflate_specificity() {
        let dup = pair(&["code", "Code"], Target::Focus);
        let real = pair(&["a", "b"], Target::Power);
        let pairs = [dup.clone(), real];
        assert_eq!(best_match(&pairs, &run(&["code", "a", "b"])), Some(&pairs[1]));
        let pairs = [pair(&["code"], Target::Power), dup];
        assert_eq!(best_match(&pairs, &run(&["code"])), Some(&pairs[0]));
    }

    #[test]
    fn tie_first_defined() {
        let pairs = [pair(&["a"], Target::Focus), pair(&["b"], Target::Power)];
        assert_eq!(best_match(&pairs, &run(&["b", "a"])), Some(&pairs[0]));
    }

    #[test]
    fn none_cases() {
        assert_eq!(best_match(&[], &run(&["a"])), None);
        let pairs = [pair(&["a"], Target::Focus)];
        assert_eq!(best_match(&pairs, &[]), None);
    }

    #[test]
    fn empty_apps_never_match() {
        let pairs = [pair(&[], Target::Focus)];
        assert_eq!(best_match(&pairs, &run(&["a"])), None);
        assert_eq!(best_match(&pairs, &[]), None);
    }

    #[test]
    fn json_shape() {
        let p = pair(&["a"], Target::Playlist("x".into()));
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v, serde_json::json!({"name":"n","apps":["a"],"target":{"kind":"playlist","id":"x"}}));
        let f = serde_json::to_value(Target::Focus).unwrap();
        assert_eq!(f, serde_json::json!({"kind":"focus"}));
        let back: Pair = serde_json::from_value(v).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn holds_10s_before_active() {
        let t = Instant::now();
        let a = pair(&["a"], Target::Focus);
        let mut d = Debounce::new();
        assert_eq!(d.update(t, Some(&a)), None);
        assert_eq!(d.update(secs(t, 9), Some(&a)), None);
        assert_eq!(d.update(secs(t, 10), Some(&a)), Some(&a));
    }

    #[test]
    fn flicker_on_changes_nothing() {
        let t = Instant::now();
        let a = pair(&["a"], Target::Focus);
        let mut d = Debounce::new();
        d.update(t, Some(&a));
        d.update(secs(t, 5), None);
        // Restarted the clock at t+6; not active at t+15.
        assert_eq!(d.update(secs(t, 6), Some(&a)), None);
        assert_eq!(d.update(secs(t, 15), Some(&a)), None);
        assert_eq!(d.update(secs(t, 16), Some(&a)), Some(&a));
    }

    #[test]
    fn flicker_off_changes_nothing() {
        let t = Instant::now();
        let a = pair(&["a"], Target::Focus);
        let mut d = Debounce::new();
        d.update(t, Some(&a));
        d.update(secs(t, 10), Some(&a));
        assert_eq!(d.update(secs(t, 11), None), Some(&a));
        assert_eq!(d.update(secs(t, 15), Some(&a)), Some(&a));
        assert_eq!(d.update(secs(t, 30), Some(&a)), Some(&a));
    }

    #[test]
    fn unmatch_waits_10s() {
        let t = Instant::now();
        let a = pair(&["a"], Target::Focus);
        let mut d = Debounce::new();
        d.update(t, Some(&a));
        d.update(secs(t, 10), Some(&a));
        assert_eq!(d.update(secs(t, 11), None), Some(&a));
        assert_eq!(d.update(secs(t, 20), None), Some(&a));
        assert_eq!(d.update(secs(t, 21), None), None);
    }

    #[test]
    fn switch_a_to_b_waits_10s() {
        let t = Instant::now();
        let a = pair(&["a"], Target::Focus);
        let b = pair(&["b"], Target::Power);
        let mut d = Debounce::new();
        d.update(t, Some(&a));
        d.update(secs(t, 10), Some(&a));
        assert_eq!(d.update(secs(t, 11), Some(&b)), Some(&a));
        assert_eq!(d.update(secs(t, 20), Some(&b)), Some(&a));
        assert_eq!(d.update(secs(t, 21), Some(&b)), Some(&b));
    }

    #[test]
    fn compares_by_value_not_index() {
        let t = Instant::now();
        let a = pair(&["a"], Target::Focus);
        let mut d = Debounce::new();
        // Same value held from a different slice position keeps the clock running.
        let first = vec![pair(&["x"], Target::Power), a.clone()];
        let second = vec![a.clone()];
        d.update(t, Some(&first[1]));
        assert_eq!(d.update(secs(t, 10), Some(&second[0])), Some(&a));
    }

    #[test]
    fn drop_if_removed_is_immediate() {
        let t = Instant::now();
        let a = pair(&["a"], Target::Focus);
        let b = pair(&["b"], Target::Power);
        let mut d = Debounce::new();
        d.update(t, Some(&a));
        d.update(secs(t, 10), Some(&a));
        d.drop_if_removed(&[a.clone(), b.clone()]);
        assert_eq!(d.update(secs(t, 11), Some(&a)), Some(&a));
        d.drop_if_removed(&[b]);
        assert_eq!(d.active, None);
    }
}
