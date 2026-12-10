//! Never more than N streams at once to one friend's server, and what is streaming now.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Active {
    pub machine_id: String,
    pub session: String,
    pub started: Instant,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{server} is already streaming to {max} of your devices; try again when one has finished")]
pub struct Busy {
    pub server: String,
    pub max: usize,
}

#[derive(Debug)]
struct Entry {
    started: Instant,
    touched: Instant,
    /// Held by a guard that releases it when dropped (a channel's airing): not swept.
    guarded: bool,
}

#[derive(Debug, Default)]
struct State {
    /// machine id -> session -> entry
    by_machine: HashMap<String, HashMap<String, Entry>>,
}

#[derive(Debug, Clone, Default)]
pub struct Streams {
    inner: Arc<Mutex<State>>,
}

/// A stream slot that is given back when dropped.
pub struct Lease {
    inner: Arc<Mutex<State>>,
    machine: String,
    session: String,
}

impl std::fmt::Debug for Lease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lease({}/{})", self.machine, self.session)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        remove(&self.inner, &self.machine, &self.session);
    }
}

fn remove(inner: &Mutex<State>, machine: &str, session: &str) {
    let mut st = inner.lock().unwrap();
    if let Some(m) = st.by_machine.get_mut(machine) {
        m.remove(session);
        if m.is_empty() {
            st.by_machine.remove(machine);
        }
    }
}

impl Streams {
    fn take(
        &self,
        machine: &str,
        server: &str,
        session: &str,
        max: usize,
        guarded: bool,
    ) -> Result<(), Busy> {
        let mut st = self.inner.lock().unwrap();
        let m = st.by_machine.entry(machine.to_owned()).or_default();
        if !m.contains_key(session) && m.len() >= max.max(1) {
            return Err(Busy {
                server: server.to_owned(),
                max: max.max(1),
            });
        }
        let now = Instant::now();
        m.entry(session.to_owned())
            .and_modify(|e| e.touched = now)
            .or_insert(Entry {
                started: now,
                touched: now,
                guarded,
            });
        Ok(())
    }

    /// Takes a slot for a player session; it stays until [`Streams::release`] or until it has been
    /// idle for the sweep time (players report progress, which touches it).
    pub fn reserve(
        &self,
        machine: &str,
        server: &str,
        session: &str,
        max: usize,
    ) -> Result<(), Busy> {
        self.take(machine, server, session, max, false)
    }

    /// Takes a slot that is given back when the lease is dropped.
    pub fn lease(
        &self,
        machine: &str,
        server: &str,
        session: &str,
        max: usize,
    ) -> Result<Lease, Busy> {
        self.take(machine, server, session, max, true)?;
        Ok(Lease {
            inner: self.inner.clone(),
            machine: machine.to_owned(),
            session: session.to_owned(),
        })
    }

    pub fn touch(&self, session: &str) {
        let mut st = self.inner.lock().unwrap();
        for m in st.by_machine.values_mut() {
            if let Some(e) = m.get_mut(session) {
                e.touched = Instant::now();
            }
        }
    }

    /// Gives a session's slot back; true when it held one.
    pub fn release(&self, session: &str) -> bool {
        let mut st = self.inner.lock().unwrap();
        let mut found = false;
        for m in st.by_machine.values_mut() {
            found |= m.remove(session).is_some();
        }
        st.by_machine.retain(|_, m| !m.is_empty());
        found
    }

    /// Drops player sessions nobody has touched for `idle`; the sessions dropped.
    pub fn sweep(&self, idle: Duration) -> Vec<String> {
        let mut st = self.inner.lock().unwrap();
        let mut gone = Vec::new();
        for m in st.by_machine.values_mut() {
            m.retain(|s, e| {
                let keep = e.guarded || e.touched.elapsed() < idle;
                if !keep {
                    gone.push(s.clone());
                }
                keep
            });
        }
        st.by_machine.retain(|_, m| !m.is_empty());
        gone
    }

    pub fn count(&self, machine: &str) -> usize {
        self.inner
            .lock()
            .unwrap()
            .by_machine
            .get(machine)
            .map_or(0, |m| m.len())
    }

    pub fn holds(&self, session: &str) -> Option<String> {
        self.inner
            .lock()
            .unwrap()
            .by_machine
            .iter()
            .find(|(_, m)| m.contains_key(session))
            .map(|(k, _)| k.clone())
    }

    pub fn active(&self) -> Vec<Active> {
        let st = self.inner.lock().unwrap();
        let mut v: Vec<Active> = st
            .by_machine
            .iter()
            .flat_map(|(mach, m)| {
                m.iter().map(move |(s, e)| Active {
                    machine_id: mach.clone(),
                    session: s.clone(),
                    started: e.started,
                })
            })
            .collect();
        v.sort_by_key(|a| a.started);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_most_n_streams_per_server_and_servers_are_independent() {
        let s = Streams::default();
        s.reserve("m1", "Sam", "a", 2).unwrap();
        s.reserve("m1", "Sam", "b", 2).unwrap();
        let e = s.reserve("m1", "Sam", "c", 2).unwrap_err();
        assert_eq!(
            e,
            Busy {
                server: "Sam".into(),
                max: 2
            }
        );
        assert!(e.to_string().contains("Sam"));
        // the same session asking again is not a new stream
        s.reserve("m1", "Sam", "a", 2).unwrap();
        s.reserve("m2", "Kim", "c", 2).unwrap();
        assert_eq!(s.count("m1"), 2);
        assert!(s.release("a"));
        s.reserve("m1", "Sam", "c", 2).unwrap();
        assert!(!s.release("zzz"));
    }

    #[test]
    fn leases_free_the_slot_on_drop_and_sweeps_spare_them() {
        let s = Streams::default();
        let l = s.lease("m1", "Sam", "ch:1", 1).unwrap();
        assert!(s.reserve("m1", "Sam", "x", 1).is_err());
        assert!(s.sweep(Duration::ZERO).is_empty());
        assert_eq!(s.holds("ch:1").as_deref(), Some("m1"));
        drop(l);
        s.reserve("m1", "Sam", "x", 1).unwrap();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(s.sweep(Duration::from_millis(1)), vec!["x".to_owned()]);
        assert!(s.active().is_empty());
    }
}
