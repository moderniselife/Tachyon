//! The organisation assistant's background pass: every few hours, when the feature is on, ask
//! the configured model about files that are unmatched or look mis-filed and queue proposals.
//! Nothing is applied unless auto-apply is enabled and the confidence clears its threshold.

use std::sync::Arc;
use std::time::Duration;

use tachyon_ai::{AiService, Feature};

use crate::admin_hooks::Tasks;

const EVERY: Duration = Duration::from_secs(6 * 3600);

pub fn spawn(ai: Arc<AiService>, tasks: Arc<Tasks>) {
    tasks.register(
        "ai-organise",
        "AI organisation review",
        "Asks the configured language model about unmatched or mis-filed files and queues its proposals for review. Does nothing until AI organisation is switched on.",
        "interval",
        Some(EVERY),
        false,
    );
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(600)).await;
        loop {
            if ai.feature_on(Feature::Organise) {
                tasks.start("ai-organise");
                let r = match ai.scan(25).await {
                    Ok(v) => format!(
                        "reviewed {}, queued {}, applied {}",
                        v["reviewed"], v["queued"], v["autoApplied"]
                    ),
                    Err(e) => format!("skipped: {e}"),
                };
                tasks.finish("ai-organise", r);
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}
