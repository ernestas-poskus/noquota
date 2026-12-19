use noquota::{Pace, Percent, Window, WindowKind};
use time::{Duration, OffsetDateTime};

fn window_resetting_at(resets_at: OffsetDateTime, remaining: u8) -> Window {
    Window {
        kind: WindowKind::Session,
        label: "5h".to_string(),
        remaining: Some(Percent::clamped(i64::from(remaining))),
        resets_at: Some(resets_at),
    }
}

fn t0() -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH + Duration::hours(10)
}

#[test]
fn burn_rate_is_the_drop_in_remaining_per_hour() {
    let start = window_resetting_at(t0() + Duration::hours(5), 80);
    let later = window_resetting_at(t0() + Duration::hours(5), 60);

    let pace = Pace::between((&start, t0()), (&later, t0() + Duration::hours(1))).expect("pace");

    assert!(
        (pace.burn_per_hour() - 20.0).abs() < 1e-9,
        "80% to 60% in one hour is 20 points per hour"
    );
}

#[test]
fn projection_runs_out_after_remaining_divided_by_burn() {
    let start = window_resetting_at(t0() + Duration::hours(5), 80);
    let later = window_resetting_at(t0() + Duration::hours(5), 60);
    let now = t0() + Duration::hours(1);
    let pace = Pace::between((&start, t0()), (&later, now)).expect("pace");

    let exhausted = pace.projected_exhaustion(now).expect("burn is positive");

    assert_eq!(
        exhausted,
        now + Duration::hours(3),
        "60% at 20 points per hour runs out in 3 hours"
    );
}

#[test]
fn no_projection_when_usage_is_not_falling() {
    let start = window_resetting_at(t0() + Duration::hours(5), 60);
    let later = window_resetting_at(t0() + Duration::hours(5), 60);
    let now = t0() + Duration::hours(1);
    let pace = Pace::between((&start, t0()), (&later, now)).expect("pace");

    let exhausted = pace.projected_exhaustion(now);

    assert_eq!(
        exhausted, None,
        "a flat window never runs out, so there is no projection"
    );
}

#[test]
fn no_pace_without_positive_elapsed_time() {
    let start = window_resetting_at(t0() + Duration::hours(5), 80);
    let later = window_resetting_at(t0() + Duration::hours(5), 60);

    let pace = Pace::between((&start, t0()), (&later, t0()));

    assert_eq!(
        pace, None,
        "two readings at the same instant give no burn rate"
    );
}

#[test]
fn expected_remaining_follows_the_elapsed_share_of_the_window() {
    let reset = t0() + Duration::hours(5) / 2;
    let window = window_resetting_at(reset, 50);
    let now = t0();

    let expected = window
        .expected_remaining_at(now)
        .expect("window has a length and reset");

    assert_eq!(
        expected.get(),
        50,
        "halfway through a 5h window, the even-spend expectation is 50%"
    );
}

#[test]
fn will_last_until_reset_is_true_when_projection_is_after_reset() {
    let reset = t0() + Duration::hours(1);
    let start = window_resetting_at(reset, 80);
    let later = window_resetting_at(reset, 79);
    let now = t0() + Duration::minutes(6);
    let pace = Pace::between((&start, t0()), (&later, now)).expect("pace");

    let lasts = pace.will_last_until_reset(&later, now);

    assert_eq!(
        lasts,
        Some(true),
        "a slow burn that lasts past the reset should be reported as lasting"
    );
}
