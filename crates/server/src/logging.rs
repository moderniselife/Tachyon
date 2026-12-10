//! A `tracing` layer that copies every event into the admin panel's in-memory log buffer.

use std::fmt::Write as _;

use tachyon_api::logbuf::{Level, LogBuffer};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::Layer;

pub struct LogLayer;

#[derive(Default)]
struct Visitor {
    message: String,
    fields: String,
}

impl Visitor {
    fn field(&mut self, name: &str, value: &dyn std::fmt::Debug) {
        if name == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.fields, " {name}={value:?}");
        }
    }
}

impl Visit for Visitor {
    fn record_str(&mut self, f: &Field, v: &str) {
        if f.name() == "message" {
            self.message.push_str(v);
        } else {
            let _ = write!(self.fields, " {}={v}", f.name());
        }
    }
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        self.field(f.name(), v);
    }
}

fn level(l: &tracing::Level) -> Level {
    match *l {
        tracing::Level::TRACE => Level::Trace,
        tracing::Level::DEBUG => Level::Debug,
        tracing::Level::INFO => Level::Info,
        tracing::Level::WARN => Level::Warn,
        tracing::Level::ERROR => Level::Error,
    }
}

impl<S: Subscriber> Layer<S> for LogLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let mut v = Visitor::default();
        event.record(&mut v);
        let mut text = v.message;
        text.push_str(&v.fields);
        LogBuffer::global().push(level(meta.level()), meta.target(), text.trim().to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tachyon_api::logbuf::LogFilter;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn events_land_in_the_buffer_with_fields() {
        let sub = tracing_subscriber::registry().with(LogLayer);
        tracing::subscriber::with_default(sub, || {
            tracing::info!(source = "rd", n = 3, "layer-test indexed {}", "a.mkv");
            tracing::warn!(target: "tachyon::probe", "layer-test slow");
        });
        let lines = LogBuffer::global().query(
            &LogFilter {
                text: Some("layer-test".into()),
                ..Default::default()
            },
            10,
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].level, Level::Info);
        assert!(
            lines[0].message.starts_with("layer-test indexed a.mkv"),
            "{}",
            lines[0].message
        );
        assert!(
            lines[0].message.contains("source=\"rd\"") || lines[0].message.contains("source=rd"),
            "{}",
            lines[0].message
        );
        assert!(lines[0].message.contains("n=3"));
        assert_eq!(lines[1].level, Level::Warn);
        assert_eq!(lines[1].target, "tachyon::probe");
    }
}
