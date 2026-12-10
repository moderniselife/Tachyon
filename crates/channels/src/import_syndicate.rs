//! Import Syndicate's `channels.toml`: settings, per-show overrides, pools and channels become
//! Tachyon templates (the same format, with each channel carrying the pools it uses).

use serde_json::{json, Value};
use sqlx::PgPool;

use crate::classify::ShowOverride;
use crate::model::*;
use crate::store::*;

#[derive(Debug, Clone)]
pub struct SyndicateImport {
    pub settings: Settings,
    pub channels: Vec<NewChannel>,
    pub warnings: Vec<String>,
}

fn table_get<'a>(t: &'a toml::Table, k: &str) -> Option<&'a toml::Value> {
    t.get(k)
}

/// Parse a Syndicate config. Nothing is written.
pub fn parse_syndicate(text: &str) -> Result<SyndicateImport, String> {
    let root: toml::Table = text.parse().map_err(|e| format!("not valid TOML: {e}"))?;
    let mut warnings = vec![];

    let mut settings = Settings::default();
    if let Some(toml::Value::Table(s)) = table_get(&root, "settings") {
        let get_i = |k: &str| s.get(k).and_then(|v| v.as_integer());
        let get_s = |k: &str| s.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        if let Some(v) = get_s("day_start") {
            settings.day_start = v;
        }
        if let Some(v) = get_s("run_at") {
            settings.run_at = v;
        }
        if let Some(v) = get_s("seed") {
            settings.seed = v;
        }
        if let Some(v) = get_i("days_ahead") {
            settings.days_ahead = v;
        }
        if let Some(v) = get_i("align_minutes") {
            settings.align_minutes = v;
        }
        if let Some(v) = get_i("max_pad_minutes") {
            settings.max_pad_minutes = v;
        }
        if let Some(v) = get_i("max_overrun_minutes") {
            settings.max_overrun_minutes = v;
        }
        if let Some(v) = get_i("max_early_minutes") {
            settings.max_early_minutes = v;
        }
        if let Some(v) = get_i("movie_repeat_days") {
            settings.movie_repeat_days = v;
        }
        if let Some(v) = get_i("min_shows") {
            settings.min_shows = v as usize;
        }
    }
    if let Some(toml::Value::Table(shows)) = table_get(&root, "shows") {
        for (name, v) in shows {
            match v.clone().try_into::<ShowOverride>() {
                Ok(o) => {
                    settings.shows.insert(name.clone(), o);
                }
                Err(e) => warnings.push(format!("show override '{name}' ignored: {e}")),
            }
        }
    }

    let mut pools: std::collections::BTreeMap<String, Pool> = Default::default();
    if let Some(toml::Value::Table(p)) = table_get(&root, "pools") {
        for (name, v) in p {
            match v.clone().try_into::<Pool>() {
                Ok(pool) => {
                    pools.insert(name.clone(), pool);
                }
                Err(e) => warnings.push(format!("pool '{name}' ignored: {e}")),
            }
        }
    }

    let mut channels = vec![];
    let list = root
        .get("channels")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for (i, c) in list.into_iter().enumerate() {
        let toml::Value::Table(mut t) = c else {
            continue;
        };
        let number = t.remove("number").and_then(|v| v.as_integer()).unwrap_or(0) as i32;
        let name = t
            .remove("name")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        if number <= 0 || name.is_empty() {
            warnings.push(format!("channel #{} has no number or name: skipped", i + 1));
            continue;
        }
        let color = t
            .remove("color")
            .and_then(|v| v.as_str().map(str::to_owned));
        let color2 = t
            .remove("color2")
            .and_then(|v| v.as_str().map(str::to_owned));
        let group = t
            .remove("group")
            .and_then(|v| v.as_str().map(str::to_owned));
        let enabled = t
            .remove("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let mut template: Template = match toml::Value::Table(t).try_into() {
            Ok(t) => t,
            Err(e) => {
                warnings.push(format!(
                    "channel {number} {name}: template not understood ({e}): skipped"
                ));
                continue;
            }
        };
        template.normalize(&settings.day_start);
        for pn in template.pool_names() {
            if pn.starts_with("show:") {
                continue;
            }
            match pools.get(&pn) {
                Some(p) => {
                    template.pools.insert(pn, p.clone());
                }
                None => warnings.push(format!(
                    "channel {number} {name}: pool '{pn}' is not defined"
                )),
            }
        }
        let single = template.show.is_some()
            && template.all_slots().all(|s| {
                s.pool
                    .as_ref()
                    .is_some_and(|p| p.names().iter().all(|n| n.starts_with("show:")))
            });
        let classification = template
            .style
            .clone()
            .unwrap_or_else(|| "subscription".into());
        let classification =
            if ["fta", "subscription", "kids", "none"].contains(&classification.as_str()) {
                classification
            } else {
                "subscription".into()
            };
        let show_title = template.show.as_ref().map(|s| s.names().join("|"));
        let tv = serde_json::to_value(&template).map_err(|e| e.to_string())?;
        channels.push(NewChannel {
            number,
            name,
            logo: None,
            group_title: group,
            kind: Some(
                if single {
                    "single-show"
                } else {
                    "syndicate-template"
                }
                .into(),
            ),
            template: Some(tv),
            config: Some(json!({ "color": color, "color2": color2, "show": show_title })),
            brief: None,
            classification: Some(classification),
            enabled: Some(enabled),
            filler_list_ids: None,
            allow_friend_servers: None,
            origin: Some("syndicate".into()),
        });
    }
    Ok(SyndicateImport {
        settings,
        channels,
        warnings,
    })
}

#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub run_id: i64,
    pub created: usize,
    pub updated: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

/// Import into the database: channels are created (or updated, when an earlier Syndicate import made them);
/// settings and show overrides are saved. A channel that an admin made by hand is never overwritten.
pub async fn import_syndicate(pool: &PgPool, text: &str) -> Result<ImportSummary, ChannelError> {
    let parsed = parse_syndicate(text).map_err(ChannelError::Invalid)?;
    let run_id: i64 = sqlx::query_scalar(
        "INSERT INTO vchannel_import_runs (source) VALUES ('syndicate') RETURNING id",
    )
    .fetch_one(pool)
    .await?;
    let mut sum = ImportSummary {
        run_id,
        warnings: parsed.warnings.clone(),
        ..Default::default()
    };
    let mut report: Vec<Value> = parsed
        .warnings
        .iter()
        .map(|w| json!({"status": "warning", "note": w}))
        .collect();

    // keep the planner knobs the admin set elsewhere (timezone) but take Syndicate's settings and overrides
    let mut settings = parsed.settings.clone();
    settings.timezone = load_settings(pool).await.timezone;
    save_settings(pool, &settings).await?;

    for n in parsed.channels {
        let existing: Option<(i64, String)> =
            sqlx::query_as("SELECT id, origin FROM vchannels WHERE number = $1")
                .bind(n.number)
                .fetch_optional(pool)
                .await?;
        match existing {
            None => {
                let c = create_channel(pool, n).await?;
                sum.created += 1;
                report.push(json!({"status": "created", "number": c.number, "name": c.name, "kind": c.kind}));
            }
            Some((id, origin)) if origin == "syndicate" => {
                let patch = json!({"name": n.name, "kind": n.kind, "template": n.template, "config": n.config, "classification": n.classification, "enabled": n.enabled});
                let c = update_channel(
                    pool,
                    id,
                    &ChannelPatch(patch.as_object().cloned().unwrap_or_default()),
                )
                .await?;
                sum.updated += 1;
                report.push(json!({"status": "updated", "number": c.number, "name": c.name}));
            }
            Some(_) => {
                sum.skipped += 1;
                report.push(json!({"status": "skipped", "number": n.number, "name": n.name, "note": "a channel with this number was made by hand"}));
            }
        }
    }
    sqlx::query("UPDATE vchannel_import_runs SET finished_at = now(), ok = true, summary = $2, report = $3 WHERE id = $1")
        .bind(run_id)
        .bind(json!({"created": sum.created, "updated": sum.updated, "skipped": sum.skipped, "warnings": sum.warnings.len()}))
        .bind(Value::Array(report))
        .execute(pool)
        .await?;
    Ok(sum)
}
