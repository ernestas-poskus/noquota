//! Time helpers shared by the readers. Providers report times as epoch
//! seconds, epoch milliseconds, or RFC 3339 strings, so each shape has a parser.

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// Current time as milliseconds since the epoch.
pub(crate) fn now_ms() -> i64 {
    (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

/// Parse an RFC 3339 timestamp into whole seconds since the epoch.
#[cfg_attr(not(feature = "antigravity"), allow(dead_code))]
pub(crate) fn rfc3339_secs(value: &str) -> Option<i64> {
    OffsetDateTime::parse(value.trim(), &Rfc3339)
        .ok()
        .map(|parsed| parsed.unix_timestamp())
}

/// Parse an RFC 3339 timestamp into milliseconds since the epoch.
#[cfg_attr(not(feature = "antigravity"), allow(dead_code))]
pub(crate) fn rfc3339_ms(value: &str) -> Option<i64> {
    OffsetDateTime::parse(value.trim(), &Rfc3339)
        .ok()
        .map(|parsed| (parsed.unix_timestamp_nanos() / 1_000_000) as i64)
}

/// Convert epoch seconds into a time value, if representable.
#[cfg_attr(not(any(feature = "antigravity", feature = "codex")), allow(dead_code))]
pub(crate) fn from_secs(secs: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(secs).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_timestamp_parses_to_epoch_seconds() {
        let secs = rfc3339_secs("2027-01-01T00:00:00Z");

        assert_eq!(
            secs,
            Some(1_798_761_600),
            "2027-01-01T00:00:00Z is 1798761600"
        );
    }
}
