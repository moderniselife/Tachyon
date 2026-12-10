//! Route table. Every path is lower case (see `case_insensitive` in the crate root); where
//! Jellyfin has both a current and a legacy route they share a handler.

mod images;
mod library;
mod play;
mod system;
mod userdata;

use axum::body::Bytes;
use axum::routing::{get, post};
use axum::Router;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::JfState;

/// Upper-cases the first letter of every object key (`userId` -> `UserId`), so request bodies
/// written in camelCase by older or hand-rolled clients deserialize into the PascalCase types.
pub(crate) fn pascalize(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| {
                    let mut c = k.chars();
                    let key = match c.next() {
                        Some(f) => f.to_uppercase().chain(c).collect(),
                        None => k,
                    };
                    (key, pascalize(v))
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(pascalize).collect()),
        other => other,
    }
}

/// A JSON body, tolerant of camelCase keys, an empty body and a wrong content type.
/// `None` when the body is empty or does not parse.
pub(crate) fn lenient_json<T: DeserializeOwned>(body: &Bytes) -> Option<T> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| serde_json::from_value(pascalize(v)).ok())
}

pub(crate) fn json_value(body: &Bytes) -> Value {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Value::Null;
    }
    serde_json::from_slice::<Value>(body)
        .map(pascalize)
        .unwrap_or(Value::Null)
}

pub fn router<S: Clone + Send + Sync + 'static>(state: JfState) -> Router<S> {
    let r = Router::new()
        // system, branding, users
        .route("/system/info/public", get(system::info_public))
        .route("/system/info", get(system::info))
        .route("/system/ping", get(system::ping).post(system::ping))
        .route("/branding/configuration", get(system::branding))
        .route("/branding/css", get(system::css))
        .route("/branding/css.css", get(system::css))
        .route(
            "/users/authenticatebyname",
            post(system::authenticate_by_name),
        )
        .route(
            "/users/authenticatewithquickconnect",
            post(system::quick_connect_denied),
        )
        .route("/users/me", get(system::me))
        .route("/users/public", get(system::users_public))
        .route("/users", get(system::users))
        .route("/users/:uid", get(system::user_by_id))
        .route("/quickconnect/enabled", get(system::quick_connect_enabled))
        .route(
            "/quickconnect/initiate",
            post(system::quick_connect_denied).get(system::quick_connect_denied),
        )
        .route("/quickconnect/connect", get(system::quick_connect_denied))
        .route(
            "/quickconnect/authorize",
            post(system::quick_connect_denied),
        )
        .route(
            "/displaypreferences/:id",
            get(system::display_prefs).post(system::set_display_prefs),
        )
        .route("/sessions", get(system::sessions))
        .route("/sessions/capabilities", post(system::no_content))
        .route("/sessions/capabilities/full", post(system::no_content))
        .route("/sessions/logout", post(system::no_content))
        .route("/sessions/playing/ping", post(system::no_content))
        .route("/playback/bitratetest", get(system::bitrate_test))
        .route("/socket", get(system::socket))
        .route("/web/configurationpages", get(system::empty_array))
        .route("/plugins", get(system::empty_array))
        .route("/devices", get(system::empty_result))
        .route("/localization/options", get(system::empty_array))
        .route("/localization/cultures", get(system::empty_array))
        .route("/localization/countries", get(system::empty_array))
        .route("/library/virtualfolders", get(system::empty_array))
        .route("/library/mediafolders", get(library::views))
        // browsing
        .route("/userviews", get(library::views))
        .route("/users/:uid/views", get(library::views_legacy))
        .route("/items", get(library::items))
        .route("/users/:uid/items", get(library::items_legacy))
        .route("/items/latest", get(library::latest))
        .route("/users/:uid/items/latest", get(library::latest_legacy))
        .route("/useritems/resume", get(library::resume))
        .route("/users/:uid/items/resume", get(library::resume_legacy))
        .route("/items/filters", get(system::item_filters))
        .route("/items/filters2", get(system::item_filters2))
        .route("/items/suggestions", get(system::empty_result))
        .route("/users/:uid/suggestions", get(system::empty_result))
        .route("/items/:id", get(library::item))
        .route("/users/:uid/items/:id", get(library::item_legacy))
        .route("/items/:id/similar", get(system::empty_result_item))
        .route("/items/:id/intros", get(system::empty_result))
        .route("/items/:id/localtrailers", get(system::empty_array))
        .route("/items/:id/specialfeatures", get(system::empty_array))
        .route("/items/:id/thememedia", get(system::theme_media))
        .route("/items/:id/images", get(system::empty_array))
        .route("/users/:uid/items/:id/intros", get(system::empty_result))
        .route(
            "/users/:uid/items/:id/localtrailers",
            get(system::empty_array),
        )
        .route(
            "/users/:uid/items/:id/specialfeatures",
            get(system::empty_array),
        )
        .route("/shows/nextup", get(library::next_up))
        .route("/shows/:id/seasons", get(library::seasons))
        .route("/shows/:id/episodes", get(library::episodes))
        .route("/search/hints", get(library::search_hints))
        .route("/mediasegments/:id", get(system::empty_result))
        .route("/genres", get(system::empty_result))
        .route("/studios", get(system::empty_result))
        .route("/persons", get(system::empty_result))
        .route("/artists", get(system::empty_result))
        .route("/musicgenres", get(system::empty_result))
        .route("/playlists", get(system::empty_result))
        // images (anonymous)
        .route("/items/:id/images/:ty", get(images::image))
        .route("/items/:id/images/:ty/:index", get(images::image_indexed))
        .route(
            "/items/:id/images/:ty/:index/:tag/:format/:max_width/:max_height/:percent/:unplayed",
            get(images::image_legacy),
        )
        .route("/users/:uid/images/:ty", get(images::no_image))
        .route("/userimage", get(images::no_image_query))
        .route(
            "/videos/:id/trickplay/:width/*rest",
            get(images::no_image_trickplay),
        )
        // playback
        .route(
            "/items/:id/playbackinfo",
            get(play::playback_info).post(play::playback_info),
        )
        .route(
            "/videos/:id/:file",
            get(play::video_stream).head(play::video_stream),
        )
        .route(
            "/audio/:id/:file",
            get(play::video_stream).head(play::video_stream),
        )
        .route(
            "/items/:id/download",
            get(play::download).head(play::download),
        )
        .route("/sessions/playing", post(play::start))
        .route("/sessions/playing/progress", post(play::progress))
        .route("/sessions/playing/stopped", post(play::stopped))
        .route(
            "/users/:uid/playingitems/:id",
            post(play::start_legacy).delete(play::stopped_legacy),
        )
        .route(
            "/users/:uid/playingitems/:id/progress",
            post(play::progress_legacy),
        )
        // played / favorites / user data
        .route(
            "/userplayeditems/:id",
            post(userdata::mark_played).delete(userdata::mark_unplayed),
        )
        .route(
            "/users/:uid/playeditems/:id",
            post(userdata::mark_played_legacy).delete(userdata::mark_unplayed_legacy),
        )
        .route(
            "/userfavoriteitems/:id",
            post(userdata::favorite).delete(userdata::unfavorite),
        )
        .route(
            "/users/:uid/favoriteitems/:id",
            post(userdata::favorite_legacy).delete(userdata::unfavorite_legacy),
        )
        .route("/useritems/:id/userdata", post(userdata::update))
        .route(
            "/users/:uid/items/:id/userdata",
            post(userdata::update_legacy),
        );
    // No fallback here: the server composes this router with the web app's own fallback and
    // answers unmatched Jellyfin paths with `JfError::not_found` (see `is_jellyfin_path`).
    r.with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camel_case_bodies_parse() {
        let b = Bytes::from_static(br#"{"username":"joe","pw":"x","deviceProfile":{"name":"d"}}"#);
        let v = json_value(&b);
        assert_eq!(v["Username"], "joe");
        assert_eq!(v["DeviceProfile"]["Name"], "d");
        let dto: tachyon_jellyfin_api::PlaybackInfoDto = lenient_json(&Bytes::from_static(
            br#"{"userId":"74636879000300000000000000000001","maxStreamingBitrate":5}"#,
        ))
        .unwrap_or_default();
        assert!(dto.user_id.is_some());
        assert_eq!(
            lenient_json::<tachyon_jellyfin_api::PlaybackInfoDto>(&Bytes::new()),
            None
        );
        assert_eq!(
            lenient_json::<tachyon_jellyfin_api::PlaybackInfoDto>(&Bytes::from_static(b"not json")),
            None
        );
    }
}
