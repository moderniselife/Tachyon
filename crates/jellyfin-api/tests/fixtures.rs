//! Round-trip real-shaped Jellyfin JSON through the types.
//!
//! - "canonical" fixtures contain only fields the crate models, so
//!   parse -> serialize must give back exactly the same JSON (numbers compared as f64,
//!   since .NET writes `41` where serde writes `41.0` for a float field).
//! - "captured" fixtures also contain fields Tachyon does not model; they must still
//!   parse, and re-serializing must never invent a key or change a value.

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use tachyon_jellyfin_api::*;

fn load(name: &str) -> (String, Value) {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let v = serde_json::from_str(&text).unwrap();
    (text, v)
}

fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => serde_json::json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

fn roundtrip<T: Serialize + DeserializeOwned>(name: &str) -> T {
    let (text, orig) = load(name);
    let typed: T = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(norm(back), norm(orig), "{name} did not round-trip");
    // and through a string, as the server would write it
    let again: T = serde_json::from_str(&serde_json::to_string(&typed).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(&again).unwrap(),
        serde_json::to_value(&typed).unwrap()
    );
    typed
}

/// every key/value in `out` must be present and equal in `orig` (nulls in orig are dropped on write).
fn assert_subset(out: &Value, orig: &Value, path: &str) {
    match (out, orig) {
        (Value::Object(o), Value::Object(i)) => {
            for (k, v) in o {
                let iv = i
                    .get(k)
                    .unwrap_or_else(|| panic!("invented key {path}.{k}"));
                assert_subset(v, iv, &format!("{path}.{k}"));
            }
        }
        (Value::Array(o), Value::Array(i)) => {
            assert_eq!(o.len(), i.len(), "len at {path}");
            for (n, (a, b)) in o.iter().zip(i).enumerate() {
                assert_subset(a, b, &format!("{path}[{n}]"));
            }
        }
        (a, b) => assert_eq!(norm(a.clone()), norm(b.clone()), "value at {path}"),
    }
}

fn captured<T: Serialize + DeserializeOwned>(name: &str) -> T {
    let (text, orig) = load(name);
    let typed: T = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_subset(&serde_json::to_value(&typed).unwrap(), &orig, name);
    typed
}

#[test]
fn public_system_info() {
    let i: PublicSystemInfo = roundtrip("public_system_info.json");
    assert_eq!(i.product_name.as_deref(), Some(COMPAT_PRODUCT_NAME));
    assert_eq!(i.id.as_deref().map(str::len), Some(32));
    // helper constructor produces the same shape
    let made = PublicSystemInfo::new(
        "tachyon",
        "10.11.6",
        "5d1f3c1e0b8e4f0a9a7c2b6d4e8f1a30",
        "http://192.168.1.50:8096",
    );
    assert_eq!(made, i);
}

#[test]
fn authenticate_request_and_quick_connect() {
    let r: AuthenticateUserByName = roundtrip("authenticate_by_name_request.json");
    assert_eq!(r.username.as_deref(), Some("joe"));
    let q: QuickConnectResult = roundtrip("quick_connect_result.json");
    assert_eq!(q.code.len(), 6);
    assert!(!q.authenticated);
}

#[test]
fn authentication_result() {
    let a: AuthenticationResult = roundtrip("authentication_result.json");
    let u = a.user.unwrap();
    assert_eq!(u.id.to_string(), "9a1b2c3d4e5f60718293a4b5c6d7e8f9");
    assert!(u.policy.unwrap().is_administrator);
    assert_eq!(a.session_info.unwrap().user_id, u.id);
}

#[test]
fn default_user_policy_has_every_required_key() {
    let v = serde_json::to_value(UserDto {
        id: Guid(1),
        policy: Some(UserPolicy::default()),
        configuration: Some(UserConfiguration::default()),
        ..Default::default()
    })
    .unwrap();
    let (_, full) = load("authentication_result.json");
    let have = v["Policy"].as_object().unwrap();
    for k in full["User"]["Policy"].as_object().unwrap().keys() {
        // arrays that real servers send as [] may legitimately be absent from our default
        if matches!(
            k.as_str(),
            "BlockedTags"
                | "AllowedTags"
                | "AccessSchedules"
                | "BlockUnratedItems"
                | "EnableContentDeletionFromFolders"
                | "EnabledDevices"
                | "EnabledChannels"
                | "EnabledFolders"
                | "BlockedMediaFolders"
                | "BlockedChannels"
        ) {
            continue;
        }
        assert!(have.contains_key(k), "missing Policy.{k}");
    }
    let cfg = v["Configuration"].as_object().unwrap();
    for k in full["User"]["Configuration"].as_object().unwrap().keys() {
        if k == "SubtitleLanguagePreference" {
            continue;
        }
        assert!(cfg.contains_key(k), "missing Configuration.{k}");
    }
}

#[test]
fn movie_with_sources_streams_chapters() {
    let m: BaseItemDto = roundtrip("item_movie_full.json");
    assert_eq!(m.item_type, BaseItemKind::Movie);
    assert_eq!(m.run_time_ticks.map(ticks_to_ms), Some(596_448));
    let src = &m.media_sources.as_ref().unwrap()[0];
    assert_eq!(src.id.as_deref(), Some(m.id.to_string().as_str()));
    assert_eq!(
        src.etag.as_deref(),
        Some("9f8e7d6c5b4a39281706f5e4d3c2b1a0")
    );
    let streams = src.media_streams.as_ref().unwrap();
    assert_eq!(streams.len(), 3);
    assert_eq!(streams[0].stream_type, MediaStreamType::Video);
    assert_eq!(streams[0].video_range_type, VideoRangeType::HDR10);
    assert_eq!(
        streams[1].audio_spatial_format,
        AudioSpatialFormat::DolbyAtmos
    );
    assert_eq!(
        streams[2].delivery_method,
        Some(SubtitleDeliveryMethod::External)
    );
    assert_eq!(
        m.user_data.as_ref().unwrap().playback_position_ticks,
        1_800_000_000
    );
    assert_eq!(
        m.provider_ids.as_ref().unwrap()["Tmdb"].as_deref(),
        Some("10378")
    );
}

#[test]
fn episodes_query_result() {
    let r: BaseItemDtoQueryResult = roundtrip("episodes_query_result.json");
    assert_eq!(r.total_record_count, 8);
    let e = &r.items[0];
    assert_eq!(e.item_type, BaseItemKind::Episode);
    assert_eq!((e.parent_index_number, e.index_number), (Some(1), Some(1)));
    assert!(e.user_data.as_ref().unwrap().played);
}

#[test]
fn user_views_captured_with_unmodeled_fields() {
    let r: BaseItemDtoQueryResult = captured("user_views_captured.json");
    assert_eq!(r.items.len(), 2);
    assert_eq!(r.items[0].collection_type, Some(CollectionType::Movies));
    assert_eq!(r.items[1].collection_type, Some(CollectionType::Tvshows));
    assert_eq!(r.items[0].item_type, BaseItemKind::CollectionFolder);
}

#[test]
fn playback_info_request_with_device_profile() {
    let r: PlaybackInfoDto = roundtrip("playback_info_request.json");
    let p = r.device_profile.unwrap();
    assert_eq!(p.direct_play_profiles.len(), 2);
    assert_eq!(
        p.direct_play_profiles[0].profile_type,
        DlnaProfileType::Video
    );
    assert_eq!(p.transcoding_profiles[0].protocol, MediaStreamProtocol::Hls);
    let c = &p.codec_profiles[0].conditions;
    assert_eq!(c[0].property, ProfileConditionValue::VideoBitDepth);
    assert_eq!(c[1].condition, ProfileConditionType::EqualsAny);
    assert_eq!(
        p.subtitle_profiles[0].method,
        SubtitleDeliveryMethod::External
    );
    assert_eq!(r.start_time_ticks, Some(1_800_000_000));
}

#[test]
fn playback_info_response() {
    let r: PlaybackInfoResponse = roundtrip("playback_info_response.json");
    assert_eq!(r.play_session_id.as_deref(), Some("2f8c9a7e11d94b0f"));
    let s = &r.media_sources[0];
    assert_eq!(s.transcoding_sub_protocol, MediaStreamProtocol::Hls);
    assert!(s
        .transcoding_url
        .as_deref()
        .unwrap()
        .starts_with("/videos/"));
}

#[test]
fn playback_reports() {
    let s: PlaybackStartInfo = roundtrip("playback_start.json");
    assert_eq!(s.play_method, PlayMethod::DirectPlay);
    let p: PlaybackProgressInfo = roundtrip("playback_progress.json");
    assert!(p.is_paused);
    assert_eq!(p.play_method, PlayMethod::Transcode);
    assert_eq!(ticks_to_ms(p.position_ticks.unwrap()), 12_345_678);
    let e: PlaybackStopInfo = roundtrip("playback_stop.json");
    assert!(!e.failed);
    assert_eq!(e.position_ticks, Some(5_900_000_000));
}

#[test]
fn search_hints_and_branding() {
    let s: SearchHintResult = roundtrip("search_hints.json");
    assert_eq!(s.search_hints[0].hint_type, Some(BaseItemKind::Movie));
    let _: BrandingOptionsDto = roundtrip("branding.json");
}

#[test]
fn tolerant_of_sparse_and_extended_client_bodies() {
    // Swiftfin-style start report: only some fields, plus a field we do not know.
    let s: PlaybackStartInfo = serde_json::from_str(
        r#"{"ItemId":"C7E4B1A0-2D9F-4E8A-8B3A-6F5D1C0E9B72","PositionTicks":null,"SomethingNew":{"a":1}}"#,
    )
    .unwrap();
    assert_eq!(s.item_id.to_string(), "c7e4b1a02d9f4e8a8b3a6f5d1c0e9b72");
    assert_eq!(s.position_ticks, None);
    // Unknown item kind and unknown profile condition property do not fail the whole body.
    let i: BaseItemDto = serde_json::from_str(
        r#"{"Id":"00000000000000000000000000000001","Type":"Brand New Kind"}"#,
    )
    .unwrap();
    assert_eq!(i.item_type, BaseItemKind::Unknown);
    let k: BaseItemKind = serde_json::from_str("\"Brand New Kind\"").unwrap();
    assert_eq!(k, BaseItemKind::Unknown);
    let pc: ProfileCondition = serde_json::from_str(
        r#"{"Condition":"Equals","Property":"SomeFutureThing","Value":"1","IsRequired":true}"#,
    )
    .unwrap();
    assert_eq!(pc.property, ProfileConditionValue::Unknown);
}

#[test]
fn optional_fields_are_omitted_not_null() {
    let v = serde_json::to_value(BaseItemDto {
        id: Guid(5),
        item_type: BaseItemKind::Series,
        ..Default::default()
    })
    .unwrap();
    let o = v.as_object().unwrap();
    assert_eq!(o.len(), 2, "{v}");
    assert_eq!(v["Id"], "00000000000000000000000000000005");
    assert_eq!(v["Type"], "Series");
    let lr = serde_json::to_value(BaseItemDtoQueryResult::default()).unwrap();
    assert_eq!(
        lr,
        serde_json::json!({"Items":[],"TotalRecordCount":0,"StartIndex":0})
    );
}
