//! Jellyfin writes `DateTime` values as ISO 8601 UTC with seven fractional digits
//! when the millisecond part is zero (`2024-05-01T12:00:00.0000000Z`) and with
//! whatever .NET's round-trip format gives otherwise. Clients accept any valid
//! ISO 8601, so we always emit seven digits.

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Unix seconds plus nanoseconds to `YYYY-MM-DDTHH:MM:SS.fffffffZ`.
pub fn format_datetime_utc(unix_secs: i64, nanos: u32) -> String {
    let days = unix_secs.div_euclid(86_400);
    let rem = unix_secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:07}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60,
        nanos / 100
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_datetime_utc(0, 0), "1970-01-01T00:00:00.0000000Z");
        assert_eq!(
            format_datetime_utc(1_714_564_800, 0),
            "2024-05-01T12:00:00.0000000Z"
        );
        assert_eq!(
            format_datetime_utc(1_709_164_799, 123_456_700),
            "2024-02-28T23:59:59.1234567Z"
        );
        assert_eq!(
            format_datetime_utc(1_709_164_800, 0),
            "2024-02-29T00:00:00.0000000Z"
        );
        assert_eq!(format_datetime_utc(-1, 0), "1969-12-31T23:59:59.0000000Z");
    }
}
