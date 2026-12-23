//! Who is playing what, right now. The files being read say the same most of the time, but not when
//! someone has only just pressed Play, or when their player is minutes ahead and reads nothing.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Open sessions of people (never the health canary's): the file each plays and when its player
/// last said it was playing. The apps report about every ten seconds.
#[derive(Default)]
pub struct Viewers(Mutex<HashMap<String, Viewer>>);

struct Viewer {
    source: String,
    path: String,
    seen: Instant,
}

impl Viewers {
    pub fn started(&self, session: &str, source: String, path: String) {
        let mut v = self.0.lock().unwrap();
        // players that went away without a word
        v.retain(|_, x| x.seen.elapsed() < Duration::from_secs(6 * 3600));
        v.insert(
            session.to_owned(),
            Viewer {
                source,
                path,
                seen: Instant::now(),
            },
        );
    }

    /// The player reported that it is playing. One that is paused says nothing here: a film
    /// paused for the night is not being watched.
    pub fn playing(&self, session: &str) {
        if let Some(x) = self.0.lock().unwrap().get_mut(session) {
            x.seen = Instant::now();
        }
    }

    pub fn ended(&self, session: &str) {
        self.0.lock().unwrap().remove(session);
    }

    /// Whether anyone played a file that `wanted` says yes to (source, path) within `d`.
    pub fn any(&self, d: Duration, wanted: impl Fn(&str, &str) -> bool) -> bool {
        self.0
            .lock()
            .unwrap()
            .values()
            .any(|x| x.seen.elapsed() < d && wanted(&x.source, &x.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_viewer_counts_from_play_to_stop() {
        let v = Viewers::default();
        let on = |s: &str| v.any(Duration::from_secs(60), |x, _| x == s);
        assert!(!on("dav"));
        v.started("a", "dav".into(), "f.mkv".into());
        assert!(on("dav") && !on("other"));
        std::thread::sleep(Duration::from_millis(30));
        assert!(
            !v.any(Duration::from_millis(20), |_, _| true),
            "quiet since"
        );
        v.playing("a");
        assert!(v.any(Duration::from_millis(20), |_, _| true));
        v.ended("a");
        v.playing("a");
        assert!(!on("dav"));
    }
}
