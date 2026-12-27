//! Seasonal titles (Christmas films, Halloween, Easter, Valentine's) and when they suit Home.
//!
//! Marked from TMDB keywords and genres (title words only as a fallback for titles with no
//! keywords stored). In season they get a small boost; out of season they leave the billboard,
//! Top picks and the other recommendation rows on Home, and no longer pull more of the same up
//! as "because you watched". Search, the libraries, My List and Continue watching are untouched.
//!
//! Everything here is pure: today's date is passed in.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};

/// Seasons, as bits of `Item::seasons`.
pub const CHRISTMAS: u8 = 1;
pub const HALLOWEEN: u8 = 2;
pub const EASTER: u8 = 4;
pub const VALENTINES: u8 = 8;
const ALL: [u8; 4] = [CHRISTMAS, HALLOWEEN, EASTER, VALENTINES];

/// How much a title in season is lifted in the ranking.
pub const BOOST: f32 = 0.6;

/// Which seasons a title belongs to, from its TMDB keywords and genres. `title` is looked at
/// only when the title has no keywords stored at all (not yet enriched): a labelled fallback.
pub fn seasons_of(keywords: &[String], genres: &[String], title: &str) -> u8 {
    let mut bits = 0;
    let mark = |w: &str, bits: &mut u8| {
        let w = w.to_lowercase();
        if w.contains("christmas") || w.contains("xmas") || w == "holiday" || w == "santa claus" {
            *bits |= CHRISTMAS;
        }
        if w.contains("halloween") {
            *bits |= HALLOWEEN;
        }
        if w == "easter" || w == "easter bunny" || w == "easter egg hunt" {
            *bits |= EASTER;
        }
        if w.starts_with("valentine") {
            *bits |= VALENTINES;
        }
    };
    for k in keywords.iter().chain(genres) {
        mark(k, &mut bits);
    }
    if keywords.is_empty() {
        let t = title.to_lowercase();
        if t.contains("christmas") || t.contains("xmas") {
            bits |= CHRISTMAS;
        }
        if t.contains("halloween") {
            bits |= HALLOWEEN;
        }
        if t.contains("valentine") {
            bits |= VALENTINES;
        }
    }
    bits
}

/// Easter Sunday (Gregorian), by the anonymous algorithm.
pub fn easter_sunday(year: i32) -> NaiveDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    NaiveDate::from_ymd_opt(year, month as u32, day as u32).expect("a real date")
}

/// Is `season` (one bit) on at `today`? Christmas: 1 Nov to 25 Dec. Halloween: October.
/// Easter: the three weeks up to Easter Sunday (gone from Easter Monday). Valentine's: 1 to
/// 14 February. Outside its window a season is out until the next one.
pub fn in_season(season: u8, today: NaiveDate) -> bool {
    let (m, d) = (today.month(), today.day());
    match season {
        CHRISTMAS => m == 11 || (m == 12 && d <= 25),
        HALLOWEEN => m == 10,
        EASTER => {
            let e = easter_sunday(today.year());
            today <= e && today >= e - Duration::days(21)
        }
        VALENTINES => m == 2 && d <= 14,
        _ => false,
    }
}

/// A title is in season when any of its seasons is on; a title with none is never seasonal.
pub fn on_now(seasons: u8, today: NaiveDate) -> bool {
    seasons != 0 && ALL.iter().any(|&s| seasons & s != 0 && in_season(s, today))
}

/// Seasonal, and none of its seasons is on: it leaves Home's recommendations.
pub fn out_of_season(seasons: u8, today: NaiveDate) -> bool {
    seasons != 0 && !on_now(seasons, today)
}

/// The date where the server's people are: Australia/Sydney (UTC+10, +11 in daylight saving,
/// the first Sunday of October to the first Sunday of April). One place to swap for a time
/// zone setting.
pub fn season_today(now: DateTime<Utc>) -> NaiveDate {
    let first_sunday = |y: i32, m: u32| {
        let d = NaiveDate::from_ymd_opt(y, m, 1).unwrap();
        d + Duration::days((7 - d.weekday().num_days_from_sunday() as i64) % 7)
    };
    // daylight saving changes at 2am (3am) local standard time: 16:00 UTC the day before
    let y = now.year();
    let starts = first_sunday(y, 10).and_hms_opt(0, 0, 0).unwrap() - Duration::hours(8);
    let ends = first_sunday(y, 4).and_hms_opt(0, 0, 0).unwrap() - Duration::hours(8);
    let n = now.naive_utc();
    let hours = if n >= starts || n < ends { 11 } else { 10 };
    (n + Duration::hours(hours)).date()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn christmas_runs_1_nov_to_25_dec() {
        assert!(in_season(CHRISTMAS, d(2026, 12, 25)));
        assert!(!in_season(CHRISTMAS, d(2026, 12, 26)));
        assert!(!in_season(CHRISTMAS, d(2026, 12, 27)));
        assert!(!in_season(CHRISTMAS, d(2026, 10, 31)));
        assert!(in_season(CHRISTMAS, d(2026, 11, 1)));
        assert!(!in_season(CHRISTMAS, d(2027, 1, 3)));
    }

    #[test]
    fn halloween_is_october_and_hands_over_on_1_nov() {
        assert!(in_season(HALLOWEEN, d(2026, 10, 1)));
        assert!(in_season(HALLOWEEN, d(2026, 10, 31)));
        assert!(!in_season(HALLOWEEN, d(2026, 11, 1)));
        assert!(!in_season(HALLOWEEN, d(2026, 9, 30)));
        assert!(on_now(CHRISTMAS, d(2026, 11, 1)));
    }

    #[test]
    fn valentines_is_1_to_14_feb() {
        assert!(in_season(VALENTINES, d(2027, 2, 1)));
        assert!(in_season(VALENTINES, d(2027, 2, 14)));
        assert!(!in_season(VALENTINES, d(2027, 2, 15)));
        assert!(!in_season(VALENTINES, d(2027, 1, 31)));
    }

    #[test]
    fn easter_is_computed_each_year() {
        assert_eq!(easter_sunday(2027), d(2027, 3, 28));
        assert_eq!(easter_sunday(2026), d(2026, 4, 5));
        assert_eq!(easter_sunday(2025), d(2025, 4, 20));
        assert_eq!(easter_sunday(2024), d(2024, 3, 31));
        assert!(!in_season(EASTER, d(2027, 3, 6)));
        assert!(in_season(EASTER, d(2027, 3, 7)));
        assert!(in_season(EASTER, d(2027, 3, 28)));
        assert!(
            !in_season(EASTER, d(2027, 3, 29)),
            "gone from Easter Monday"
        );
    }

    #[test]
    fn two_seasons_count_in_either() {
        let both = CHRISTMAS | HALLOWEEN;
        assert!(on_now(both, d(2026, 10, 15)));
        assert!(on_now(both, d(2026, 12, 1)));
        assert!(out_of_season(both, d(2026, 12, 27)));
        assert!(!out_of_season(0, d(2026, 12, 27)), "not seasonal at all");
    }

    #[test]
    fn marked_from_keywords_and_genres() {
        assert_eq!(
            seasons_of(&s(&["holiday", "dr. seuss"]), &s(&["Comedy"]), "The Grinch"),
            CHRISTMAS
        );
        assert_eq!(seasons_of(&s(&["christmas eve"]), &[], "x"), CHRISTMAS);
        assert_eq!(seasons_of(&[], &s(&["Holiday"]), "x"), CHRISTMAS);
        assert_eq!(seasons_of(&s(&["halloween"]), &[], "x"), HALLOWEEN);
        assert_eq!(seasons_of(&s(&["Valentine's Day"]), &[], "x"), VALENTINES);
        assert_eq!(seasons_of(&s(&["easter"]), &[], "x"), EASTER);
        assert_eq!(
            seasons_of(&s(&["heist"]), &s(&["Thriller"]), "Easter Parade"),
            0
        );
        // no keywords stored: the title's words are the fallback
        assert_eq!(seasons_of(&[], &[], "A Christmas Carol"), CHRISTMAS);
        assert_eq!(seasons_of(&[], &[], "Halloween"), HALLOWEEN);
        assert_eq!(seasons_of(&[], &[], "Heat"), 0);
    }

    #[test]
    fn sydney_date_follows_daylight_saving() {
        let at = |y, m, day, h| {
            NaiveDate::from_ymd_opt(y, m, day)
                .unwrap()
                .and_hms_opt(h, 0, 0)
                .unwrap()
                .and_utc()
        };
        // summer: UTC+11, so 14:00 UTC on 25 Dec is already 26 Dec
        assert_eq!(season_today(at(2026, 12, 25, 13)), d(2026, 12, 26));
        assert_eq!(season_today(at(2026, 12, 25, 12)), d(2026, 12, 25));
        // winter: UTC+10
        assert_eq!(season_today(at(2026, 7, 1, 13)), d(2026, 7, 1));
        assert_eq!(season_today(at(2026, 7, 1, 14)), d(2026, 7, 2));
        // 31 Oct 2026 evening in Sydney is 1 Nov in UTC+11 (daylight saving began 4 Oct)
        assert_eq!(season_today(at(2026, 10, 31, 13)), d(2026, 11, 1));
    }
}
