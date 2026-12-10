//! Which channels the recorder is using on which tuner. A tuner slot is a channel, not a
//! connection: viewers and recordings of the same channel share one.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

#[derive(Default)]
pub struct Slots {
    recordings: Mutex<HashMap<i64, (i64, i64)>>,
}

impl Slots {
    pub fn add_recording(&self, recording: i64, tuner: i64, channel: i64) {
        self.recordings
            .lock()
            .unwrap()
            .insert(recording, (tuner, channel));
    }

    pub fn remove_recording(&self, recording: i64) {
        self.recordings.lock().unwrap().remove(&recording);
    }

    /// Channels being recorded on the tuner.
    pub fn channels(&self, tuner: i64) -> HashSet<i64> {
        self.recordings
            .lock()
            .unwrap()
            .values()
            .filter(|(t, _)| *t == tuner)
            .map(|(_, c)| *c)
            .collect()
    }

    pub fn recording_count(&self, tuner: i64) -> usize {
        self.recordings
            .lock()
            .unwrap()
            .values()
            .filter(|(t, _)| *t == tuner)
            .count()
    }
}
