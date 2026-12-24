//! Health as a share of the most a character can have.

/// The health that is `percent` of `max`.
pub fn from_percent(percent: f32, max: i32) -> anyhow::Result<i32> {
    anyhow::ensure!(max > 0, "This character has no health");
    anyhow::ensure!((0.0..=100.0).contains(&percent), "Use 0 to 100 percent");
    Ok((percent * max as f32 / 100.0) as i32)
}

#[cfg(test)]
mod tests {
    use super::from_percent;

    #[test]
    fn only_a_real_share_is_taken() {
        assert_eq!(from_percent(50., 300).unwrap(), 150);
        assert_eq!(from_percent(100., 300).unwrap(), 300);
        assert_eq!(from_percent(0., 300).unwrap(), 0);
        for bad in [-1., 100.5, f32::NAN, f32::INFINITY] {
            assert!(from_percent(bad, 300).is_err(), "{bad}");
        }
        assert!(from_percent(50., 0).is_err());
    }
}
