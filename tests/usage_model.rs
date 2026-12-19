use noquota::{Percent, Provider, Usage, Window, WindowKind};
use std::str::FromStr;
use time::Duration;
use time::OffsetDateTime;

fn window(kind: WindowKind, label: &str, remaining: Option<u8>) -> Window {
    Window {
        kind,
        label: label.to_string(),
        remaining: remaining.map(|value| Percent::clamped(i64::from(value))),
        resets_at: None,
    }
}

fn usage(windows: Vec<Window>) -> Usage {
    Usage {
        provider: Provider::Codex,
        account: None,
        plan: None,
        windows,
        note: None,
        fetched_at: OffsetDateTime::UNIX_EPOCH,
    }
}

#[test]
fn agy_alias_parses_to_antigravity() {
    let parsed = Provider::from_str("agy");

    assert_eq!(
        parsed,
        Ok(Provider::Antigravity),
        "`agy` should be accepted as an alias"
    );
}

#[test]
fn unknown_provider_name_is_rejected() {
    let parsed = Provider::from_str("gpt");

    assert!(parsed.is_err(), "`gpt` is not a provider, got {parsed:?}");
}

#[test]
fn tightest_picks_the_window_with_the_least_remaining() {
    let model = usage(vec![
        window(WindowKind::Session, "5h", Some(80)),
        window(WindowKind::Weekly, "Wk", Some(12)),
    ]);

    let tightest = model.tightest().expect("two windows exist");

    assert_eq!(
        tightest.label, "Wk",
        "the weekly window at 12% is the tightest"
    );
}

#[test]
fn exhausted_when_any_window_is_at_zero() {
    let model = usage(vec![
        window(WindowKind::Session, "5h", Some(40)),
        window(WindowKind::Weekly, "Wk", Some(0)),
    ]);

    assert!(
        model.is_exhausted(),
        "a window at 0% should mark the usage exhausted"
    );
}

#[test]
fn not_exhausted_when_no_window_reports_a_number() {
    let model = usage(vec![window(WindowKind::Session, "5h", None)]);

    assert!(
        !model.is_exhausted(),
        "an unknown window should not count as exhausted"
    );
}

#[test]
fn model_window_kind_has_no_nominal_length() {
    let kind = WindowKind::Model {
        name: "opus".to_string(),
    };

    assert_eq!(
        kind.nominal_length(),
        None,
        "model windows have no fixed length"
    );
}

#[test]
fn session_window_nominal_length_is_five_hours() {
    let length = WindowKind::Session.nominal_length();

    assert_eq!(
        length,
        Some(Duration::hours(5)),
        "the session window spans five hours"
    );
}

#[test]
fn percent_clamps_out_of_range_values() {
    let high = Percent::clamped(150);
    let low = Percent::clamped(-4);

    assert_eq!(high.get(), 100, "values above 100 should clamp to 100");
    assert_eq!(low.get(), 0, "values below 0 should clamp to 0");
}
