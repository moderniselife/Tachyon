//! Optional NATS JetStream intake: file events published on `tachyon.files.<source>` (or with a
//! full path that `path_map` resolves) are consumed by a durable pull consumer, so events sent
//! while Tachyon is down are replayed when it comes back.
//!
//! ```toml
//! [nats]
//! url = "nats://127.0.0.1:4222"
//! # stream = "TACHYON"          # created when missing, subjects tachyon.files.>
//! # consumer = "tachyon-ingest"
//! # max_age_days = 7
//! ```

use std::time::Duration;

use async_nats::jetstream::{self, consumer::pull, stream};
use futures::StreamExt;
use serde::Deserialize;
use tachyon_ingest::{decode_nats_message, FileEvent};

use crate::events::{apply, Events};

#[derive(Debug, Clone, Deserialize)]
pub struct NatsConfig {
    pub url: String,
    #[serde(default = "default_stream")]
    pub stream: String,
    #[serde(default = "default_consumer")]
    pub consumer: String,
    #[serde(default = "default_age")]
    pub max_age_days: u64,
    /// Credentials file (`.creds`) for NGS or a secured server.
    pub creds: Option<std::path::PathBuf>,
}

fn default_stream() -> String {
    "TACHYON".into()
}
fn default_consumer() -> String {
    "tachyon-ingest".into()
}
fn default_age() -> u64 {
    7
}

pub const SUBJECTS: &str = "tachyon.files.>";

/// Runs forever, reconnecting with back-off.
pub fn spawn(cfg: NatsConfig, events: Events) {
    tokio::spawn(async move {
        let mut delay = Duration::from_secs(2);
        loop {
            match run(&cfg, &events).await {
                Ok(()) => delay = Duration::from_secs(2),
                Err(e) => {
                    tracing::warn!(url = %cfg.url, error = %e, retry_in = delay.as_secs(), "NATS intake stopped");
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(120));
                }
            }
        }
    });
}

async fn run(cfg: &NatsConfig, events: &Events) -> anyhow::Result<()> {
    let mut opts = async_nats::ConnectOptions::new().name("tachyon");
    if let Some(c) = &cfg.creds {
        opts = opts.credentials_file(c).await?;
    }
    let client = opts.connect(&cfg.url).await?;
    let js = jetstream::new(client);
    let st = js
        .get_or_create_stream(stream::Config {
            name: cfg.stream.clone(),
            subjects: vec![SUBJECTS.into()],
            max_age: Duration::from_secs(cfg.max_age_days.max(1) * 86_400),
            ..Default::default()
        })
        .await?;
    let consumer: pull::Stream = {
        let c: jetstream::consumer::Consumer<pull::Config> = st
            .get_or_create_consumer(
                &cfg.consumer,
                pull::Config {
                    durable_name: Some(cfg.consumer.clone()),
                    ack_policy: jetstream::consumer::AckPolicy::Explicit,
                    max_ack_pending: 5000,
                    ..Default::default()
                },
            )
            .await?;
        c.stream()
            .max_messages_per_batch(500)
            .expires(Duration::from_secs(5))
            .messages()
            .await?
    };
    tracing::info!(url = %cfg.url, stream = %cfg.stream, consumer = %cfg.consumer, "NATS intake running");
    // Up to 500 events or 1 s per ingest batch.
    let mut chunks = Box::pin(consumer.ready_chunks(500));
    while let Some(chunk) = chunks.next().await {
        let mut batch: Vec<FileEvent> = Vec::with_capacity(chunk.len());
        let mut msgs = Vec::with_capacity(chunk.len());
        for m in chunk {
            let m = m?;
            match decode_nats_message(m.subject.as_str(), &m.payload) {
                Ok(ev) => batch.push(ev),
                Err(e) => {
                    tracing::warn!(subject = %m.subject, error = %e, "undecodable NATS event dropped")
                }
            }
            msgs.push(m);
        }
        match apply(events, batch).await {
            Ok((stats, unmapped)) => {
                tracing::debug!(?stats, unmapped, "NATS events ingested");
                for m in msgs {
                    let _ = m.ack().await;
                }
            }
            // Not acked: JetStream redelivers after the ack wait.
            Err(e) => {
                tracing::warn!(error = %e, "NATS events not ingested; they will be redelivered")
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults() {
        let c: NatsConfig = toml::from_str(r#"url = "nats://127.0.0.1:4222""#).unwrap();
        assert_eq!(
            (c.stream.as_str(), c.consumer.as_str(), c.max_age_days),
            ("TACHYON", "tachyon-ingest", 7)
        );
        assert!(c.creds.is_none());
    }

    #[test]
    fn subjects_cover_every_source() {
        assert_eq!(SUBJECTS, "tachyon.files.>");
        assert_eq!(
            tachyon_ingest::source_from_subject("tachyon.files.webdav"),
            Some("webdav")
        );
    }
}
