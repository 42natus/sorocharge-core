//! Small RFC 3339 helpers used by MPP challenge timestamps.

use jiff::Timestamp;
use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the current wall-clock time as whole Unix seconds.
///
/// MPP public APIs use Unix seconds so callers do not need a date-time crate,
/// and ledger/payment safety is represented by an integer rather than a floating
/// point timestamp.
pub(crate) fn now_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Formats a Unix timestamp as an RFC 3339 UTC timestamp.
pub(crate) fn format_rfc3339(timestamp: u64) -> String {
    i64::try_from(timestamp)
        .ok()
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
        .map(|timestamp| timestamp.to_string().replace("+00:00", "Z"))
        .unwrap_or_default()
}

/// Parses an RFC 3339 timestamp into Unix seconds.
///
/// This intentionally implements the timestamp subset MPP needs: Gregorian
/// calendar dates, optional fractional seconds, and numeric UTC offsets. It
/// rejects leap seconds and timestamps before the Unix epoch.
pub(crate) fn parse_rfc3339(value: &str) -> Option<u64> {
    let timestamp = value.parse::<Timestamp>().ok()?;
    u64::try_from(timestamp.as_second()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_round_trip() {
        for timestamp in [0_u64, 1, 1_735_689_600, 2_000_000_000, 4_102_444_800] {
            let text = format_rfc3339(timestamp);
            assert_eq!(
                parse_rfc3339(&text),
                Some(timestamp),
                "timestamp {timestamp}: {text}"
            );
        }
    }

    #[test]
    fn rfc3339_accepts_offsets_and_fractional_seconds() {
        assert_eq!(parse_rfc3339("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00.999Z"), Some(0));
    }

    #[test]
    fn rfc3339_rejects_invalid_dates() {
        assert_eq!(parse_rfc3339("2023-02-29T00:00:00Z"), None);
        assert_eq!(parse_rfc3339("2024-13-01T00:00:00Z"), None);
        assert_eq!(parse_rfc3339("2024-01-01T24:00:00Z"), None);
        assert_eq!(parse_rfc3339("2024-01-01"), None);
    }
}
