//! The pre-dubbing task: popular titles are dubbed ahead of time in the owner's time window
//! (Settings, AI, Dubbing), so they start at once. All the work is in `tachyon_ai::dub::predub`;
//! this loop decides when to look, and gives way to people: it does nothing while anyone is
//! playing anything (see `Viewers`), and a title in the middle of being dubbed is let go within a
//! couple of seconds of someone pressing Play. What it made stays in the cache and the next
//! pass carries on from there.

use std::sync::Arc;
use std::time::Duration;

use tachyon_ai::dub::predub::PassEnd;
use tachyon_ai::AiService;

use crate::admin_hooks::Tasks;

/// Look again this often while there is nothing to do (switched off, or outside the window).
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Someone is watching: look again after this.
const WATCHED: Duration = Duration::from_secs(60);
/// The budget share is used up: look again after this (the month may have turned).
const CAPPED: Duration = Duration::from_secs(30 * 60);
/// A provider failed: try again after this.
const RETRY: Duration = Duration::from_secs(10 * 60);
/// Everything is dubbed: new popular titles may appear.
const FINISHED: Duration = Duration::from_secs(30 * 60);

/// How long ago someone last played something, for them to count as watching now. The apps
/// report about every ten seconds while playing.
const WATCHING_WITHIN: Duration = Duration::from_secs(120);

pub fn spawn(ai: Arc<AiService>, viewers: Arc<tachyon_api::viewers::Viewers>, tasks: Arc<Tasks>) {
    tasks.register(
        "ai-predub",
        "AI pre-dubbing",
        "Dubs the most played titles ahead of time, in the time window and inside the monthly budget set under Settings, AI, Dubbing. Waits while anyone is watching, keeps a fifth of the budget for viewers, and carries on where it stopped. Does nothing until pre-dubbing is switched on.",
        "continuous",
        None,
        false,
    );
    tokio::spawn(async move {
        // let the server settle after a start
        tokio::time::sleep(Duration::from_secs(120)).await;
        loop {
            let wait = match ai.dubbing().cloned() {
                Some(m) if ai.settings().dubbing.pre_dub.enabled => {
                    let v = viewers.clone();
                    let busy = move || v.any(WATCHING_WITHIN, |_, _| true);
                    if busy() {
                        WATCHED
                    } else {
                        tasks.start("ai-predub");
                        let r = ai
                            .run_pre_dub(&*m, &busy, || chrono::Local::now().time())
                            .await;
                        let text = format!(
                            "{} dubbed, {} already cached; {}",
                            r.dubbed,
                            r.cached,
                            r.end.text()
                        );
                        tasks.finish("ai-predub", text);
                        match r.end {
                            // more to do after a short breather
                            PassEnd::Viewers => WATCHED,
                            PassEnd::Budget => CAPPED,
                            PassEnd::Failed(_) => RETRY,
                            PassEnd::Finished => FINISHED,
                            PassEnd::Off | PassEnd::Outside => IDLE,
                        }
                    }
                }
                _ => IDLE,
            };
            tasks.schedule_at(
                "ai-predub",
                chrono::Utc::now() + chrono::Duration::from_std(wait).unwrap_or_default(),
            );
            tokio::time::sleep(wait).await;
        }
    });
}
