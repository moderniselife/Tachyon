//! Replays Home's recommendations on a real profile's data, to see what someone actually gets.
//! Not part of the normal run: export a profile (see docs/recommendations.md) and run
//! `TACHYON_REPLAY=/path/replay.json cargo test -p tachyon-api --test replay -- --ignored --nocapture`.
//! The export stays on your machine; never commit one.

use std::collections::HashMap;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;
use tachyon_api::discover::*;

fn ts(v: &Value) -> Option<DateTime<Utc>> {
    v.as_i64().and_then(|s| Utc.timestamp_opt(s, 0).single())
}

#[test]
#[ignore]
fn replay_home() {
    let Ok(path) = std::env::var("TACHYON_REPLAY") else {
        eprintln!("set TACHYON_REPLAY");
        return;
    };
    let v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let now = Utc::now();
    let mut names: HashMap<i64, String> = HashMap::new();
    let items: Vec<Item> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let id = r[0].as_i64().unwrap();
            names.insert(id, r[13].as_str().unwrap_or("").to_string());
            item_from_row(
                (
                    id,
                    r[1].as_str().unwrap().to_string(),
                    r[2].as_i64(),
                    r[3].as_i64(),
                    r[4].as_i64().map(|x| x as i32),
                    r[5].clone(),
                    r[6].as_f64(),
                    None,
                    r[7].as_bool().unwrap_or(false),
                    ts(&r[8]).unwrap_or(now),
                    r[9].clone(),
                    r[10].as_i64().map(|x| x as i32),
                    r[11].as_str().map(str::to_string),
                    r[12].as_str().map(str::to_string),
                    // the dump predates keywords: nothing seasonal
                    Value::Array(vec![]),
                    String::new(),
                ),
                0,
                now,
            )
        })
        .collect();
    let u = Universe::new(items);
    let watched: Vec<Watched> = v["watched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r[0].as_i64().unwrap(),
                r[1].as_bool().unwrap(),
                r[2].as_i64().unwrap(),
                r[3].as_i64().unwrap(),
                r[4].as_i64().unwrap(),
                ts(&r[5]),
            )
        })
        .collect();
    let mut marks: Vec<Mark> = vec![];
    for f in v["favs"].as_array().into_iter().flatten() {
        marks.push((f.as_i64().unwrap(), true, true, None));
    }
    for r in v["ratings"].as_array().into_iter().flatten() {
        marks.push((
            r[0].as_i64().unwrap(),
            true,
            false,
            r[1].as_i64().map(|x| x as i16),
        ));
    }
    let taste = v["taste"].as_array().map(|t| {
        let l = |x: &Value| {
            x.as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        };
        (l(&t[0]), l(&t[1]))
    });
    let sig = signals_from(taste, &marks, &watched, &[], now);
    let name = |id: &i64| {
        let it = u.get(*id);
        format!(
            "{} [{}{}{}]",
            names.get(id).cloned().unwrap_or_default(),
            it.and_then(|i| i.year)
                .map(|y| y.to_string())
                .unwrap_or_default(),
            it.and_then(|i| i.age)
                .map(|a| format!(" {a}+"))
                .unwrap_or_default(),
            if it.is_some_and(for_children) {
                " KIDS"
            } else {
                ""
            }
        )
    };
    let (young, grown) = audience(&u, &sig);
    println!(
        "audience: kids {young:.1}, grown-up {grown:.1}, kid majority {}",
        kid_majority(&u, &sig)
    );
    println!(
        "top seeds: {}",
        sig.seeds
            .iter()
            .take(15)
            .map(|(id, w)| format!("{} {w:.1}", name(id)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let l = home_layout(&u, &sig, &|_| true, 20261215, false, &[], &names).unwrap();
    println!(
        "\nBILLBOARD: {:?}",
        l.pick.map(|(id, r)| format!("{} ({r})", name(&id)))
    );
    println!(
        "\nTOP PICKS:\n  {}",
        l.top.iter().map(name).collect::<Vec<_>>().join("\n  ")
    );
    for r in &l.picked {
        println!(
            "\n{}:\n  {}",
            r.title,
            r.items
                .iter()
                .map(|i| name(&i.0))
                .collect::<Vec<_>>()
                .join("\n  ")
        );
    }
    println!(
        "\nFOR THE KIDS:\n  {}",
        l.kids.iter().map(name).collect::<Vec<_>>().join("\n  ")
    );
}
