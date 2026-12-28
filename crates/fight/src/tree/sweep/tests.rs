use super::{Band, Picks, Sweep, arcs, boundary, close, same_ranges};
use crate::Range;

/// Bands of `key`, counting the samples folded into each.
fn bands(sweep: &Sweep, key: impl Fn(f32) -> u32) -> Vec<Band<u32, u32>> {
    sweep.bands(|d| (key(d), 1), |a, b| a == b, |count, n| *count += n)
}

fn band(from: f32, to: Option<f32>, key: u32, value: u32) -> Band<u32, u32> {
    Band {
        from,
        to,
        key,
        value,
    }
}

#[test]
fn equal_samples_merge_and_the_last_band_is_open() {
    let sweep = Sweep {
        end: 4.0,
        step: 1.0,
        exact: false,
    };
    assert_eq!(bands(&sweep, |_| 7), [band(0.0, None, 7, 5)]);
    // Without `exact` a band starts at the first sample that differs.
    assert_eq!(
        bands(&sweep, |d| u32::from(d > 1.4)),
        [band(0.0, Some(2.0), 0, 2), band(2.0, None, 1, 3)]
    );
    // An answer that comes back is a band of its own.
    assert_eq!(bands(&sweep, |d| u32::from(d == 2.0)).len(), 3);
}

#[test]
fn exact_bands_meet_where_the_answer_changes() {
    let sweep = Sweep {
        end: 3.0,
        step: 0.5,
        exact: true,
    };
    let found = bands(&sweep, |d| u32::from(d >= 1.3));
    assert_eq!(found, [band(0.0, Some(1.3), 0, 3), band(1.3, None, 1, 4)]);
}

#[test]
fn boundaries_next_to_a_whole_number_round_to_it() {
    assert_eq!(boundary(9.5, 10.5, |d| d <= 10.0), 10.0);
    assert_eq!(boundary(9.5, 10.5, |d| d < 10.0), 10.0);
    assert_eq!(boundary(2.0, 2.5, |d| d < 2.25), 2.25);
}

#[test]
fn close_ignores_rounding_but_not_a_new_act() {
    let a: Picks = vec![(1, 60), (2, 40)];
    assert!(close(&a, &vec![(2, 45), (1, 55)]));
    assert!(!close(&a, &vec![(1, 50), (2, 50)]));
    assert!(close(&a, &vec![(1, 56), (2, 40), (3, 4)]));
    assert!(!close(&a, &vec![(1, 60)]));
    assert!(!close(&Vec::new(), &a));
}

fn spans(samples: [u8; 12]) -> Vec<(f32, f32, f32)> {
    arcs(&samples, |a, b| a == b)
        .iter()
        .map(|arc| (arc.from, arc.to, arc.direction()))
        .collect()
}

#[test]
fn one_answer_all_around_is_a_full_circle() {
    assert_eq!(spans([1; 12]), [(0.0, 360.0, 0.0)]);
}

#[test]
fn arcs_wrap_past_the_front_and_come_front_first() {
    // Front (330, 0, 30), then the right, then everything behind and left.
    let samples = [1, 1, 2, 2, 3, 3, 3, 3, 3, 3, 3, 1];
    assert_eq!(
        spans(samples),
        [
            (315.0, 405.0, 0.0),
            (45.0, 105.0, 90.0),
            (105.0, 315.0, 210.0)
        ]
    );
}

#[test]
fn every_direction_can_be_its_own_arc() {
    let samples = [1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2];
    let found = spans(samples);
    assert_eq!(found.len(), 12);
    assert!(found.iter().all(|(from, to, _)| to - from == 30.0));
}

#[test]
fn answers_that_drift_around_the_circle_still_cover_it() {
    // The last arc starts close to the first direction and drifts away.
    let samples = [0, 0, 0, 5, 5, 5, 9, 9, 9, 2, 3, 4];
    let mut found: Vec<_> = arcs(&samples, |a: &i32, b| a.abs_diff(*b) <= 2)
        .iter()
        .map(|arc| (arc.from, arc.to))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let covered: f32 = found.iter().map(|(from, to)| to - from).sum();
    assert_eq!(covered, 360.0, "{found:?}");
}

#[test]
fn ranges_read_the_same_when_only_the_odds_wiggle() {
    let range = |to, chance| Range {
        from: 0.0,
        to,
        acts: vec![(1, chance), (2, 1.0 - chance)],
        none: 0.0,
        idle: None,
    };
    assert!(same_ranges(&[range(None, 0.5)], &[range(None, 0.53)]));
    assert!(!same_ranges(&[range(None, 0.5)], &[range(None, 0.7)]));
    assert!(!same_ranges(&[range(Some(3.0), 0.5)], &[range(None, 0.5)]));
    assert!(!same_ranges(&[range(None, 0.5)], &[]));
}
