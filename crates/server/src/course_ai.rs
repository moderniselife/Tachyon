//! Runs the AI's course assistant (see `tachyon_api::course_ai`) in the background while AI
//! organisation is on: details, sections and groupings for courses the scan made.

use std::sync::Arc;
use std::time::Duration;

use tachyon_ai::{AiService, Feature};
use tachyon_catalog::Catalog;

use crate::admin_hooks::{ServerAdmin, Tasks};

const EVERY: Duration = Duration::from_secs(30 * 60);
const BATCH: i64 = 10;

pub fn spawn(ai: Arc<AiService>, catalog: Catalog, admin: Arc<ServerAdmin>, tasks: Arc<Tasks>) {
    tasks.register(
        "ai-courses",
        "AI course assistant",
        "Suggests a clean title, instructor, description and category for courses, splits flat courses into sections and groups loose lessons. Sure suggestions are applied; the rest wait in Review, Courses. Runs while AI organisation is on.",
        "interval",
        Some(EVERY),
        false,
    );
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(420)).await;
        loop {
            if ai.feature_on(Feature::Organise) {
                tasks.start("ai-courses");
                let r = match tachyon_api::course_ai::pass(&ai, &catalog, &*admin, BATCH).await {
                    Ok(v) => format!(
                        "queued {}, applied {}",
                        v["queued"].as_u64().unwrap_or(0),
                        v["autoApplied"].as_u64().unwrap_or(0)
                    ),
                    Err(e) => format!("stopped: {}", e.message),
                };
                tasks.finish("ai-courses", r);
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}
