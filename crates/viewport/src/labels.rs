//! Distance and angle labels on the ground.
use super::raster::text_columns;
use super::{Overlay, player_position, shade};
use glam::Vec3;

pub(super) struct Label {
    pub at: Vec3,
    pub text: String,
    pub rgb: [u8; 3],
}

const TEXT: [u8; 3] = [228, 230, 236];

/// The labels `overlay` asks for, most important first: zones (the act's
/// ranges), rings, angles.
///
/// Rings are labeled on the side facing the camera (`toward`, degrees) a
/// little to one side, so the enemy doesn't cover them; whole-circle zones as
/// far to the other side.
pub(super) fn guide_labels(overlay: &Overlay, toward: f32) -> Vec<Label> {
    let mut labels = Vec::new();
    let mut add = |at, text, rgb| labels.push(Label { at, text, rgb });
    // Touching the enemy is no ring that can be seen.
    let zones = overlay.zones.iter().filter(|zone| zone.to >= 0.1);
    for zone in zones {
        let span = zone.span();
        let outer = zone.to.max(zone.from + 0.1);
        let rgb = shade(overlay.accent, 1.35);
        if overlay.distance_labels {
            let mid = zone.start + span / 2.0;
            let angle = if span < 360.0 { mid } else { toward - 30.0 };
            add(
                player_position(outer - 0.45, angle),
                format!("{}–{} m", meters(zone.from.max(0.0)), meters(zone.to)),
                rgb,
            );
        }
        if overlay.angle_guides && span < 360.0 {
            for a in [zone.start, zone.end] {
                add(
                    player_position(outer + 0.45, a),
                    format!("{}°", a.round().rem_euclid(360.0) as u32),
                    rgb,
                );
            }
        }
    }
    if overlay.distance_labels {
        for r in &overlay.rings {
            add(
                player_position(r + 0.25, toward + 30.0),
                format!("{} m", meters(*r)),
                TEXT,
            );
        }
    }
    if overlay.angle_guides {
        let reach = overlay.guide_reach();
        for i in 0..8 {
            let a = i as f32 * 45.0;
            add(
                player_position(reach + 0.9, a),
                format!("{}°", a as u32),
                TEXT,
            );
        }
    }
    labels
}

/// Screen space taken by the labels drawn so far.
#[derive(Default)]
pub(super) struct Occupied(Vec<[f32; 4]>);

impl Occupied {
    /// Takes the space of `text` centered on (x, y) and some around it, unless
    /// some is taken.
    pub fn claim(&mut self, x: f32, y: f32, text: &str, scale: usize) -> bool {
        let w = (text_columns(text) * scale) as f32 / 2.0 + 2.0;
        let h = (7 * scale) as f32 / 2.0 + 2.0;
        let (w, h) = (w + (4 * scale) as f32, h + (2 * scale) as f32);
        let rect = [x - w, y - h, x + w, y + h];
        let overlaps =
            |r: &[f32; 4]| rect[0] < r[2] && r[0] < rect[2] && rect[1] < r[3] && r[1] < rect[3];
        if self.0.iter().any(overlaps) {
            return false;
        }
        self.0.push(rect);
        true
    }
}

/// "4", "3.5": meters for guide labels.
fn meters(m: f32) -> String {
    let tenths = (m * 10.0).round() / 10.0;
    if tenths.fract() == 0.0 {
        format!("{}", tenths as i64)
    } else {
        format!("{tenths:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::{Occupied, guide_labels, meters};
    use crate::{GroundZone, Overlay};

    fn texts(overlay: &Overlay) -> Vec<String> {
        guide_labels(overlay, 0.0)
            .into_iter()
            .map(|l| l.text)
            .collect()
    }

    fn zone(from: f32, to: f32, start: f32, end: f32) -> GroundZone {
        GroundZone {
            from,
            to,
            start,
            end,
            strength: 1.0,
        }
    }

    #[test]
    fn zones_are_labeled_before_rings_and_angles() {
        let mut overlay = Overlay {
            rings: vec![2.0, 3.5],
            zones: vec![zone(0.0, 4.0, 330.0, 30.0), zone(4.0, 8.5, 0.0, 360.0)],
            ..Overlay::default()
        };
        assert!(texts(&overlay).is_empty());
        overlay.distance_labels = true;
        assert_eq!(texts(&overlay), ["0–4 m", "4–8.5 m", "2 m", "3.5 m"]);
        overlay.distance_labels = false;
        overlay.angle_guides = true;
        // A whole circle has no edges to label.
        let mut expected = vec!["330°", "30°"];
        expected.extend(["0°", "45°", "90°", "135°", "180°", "225°", "270°", "315°"]);
        assert_eq!(texts(&overlay), expected);
    }

    #[test]
    fn a_sector_is_labeled_in_its_middle_even_across_the_front() {
        let overlay = Overlay {
            rings: Vec::new(),
            zones: vec![zone(0.0, 4.45, 300.0, 60.0)],
            distance_labels: true,
            ..Overlay::default()
        };
        // Straight ahead of the enemy, which faces -Z.
        let at = guide_labels(&overlay, 180.0)[0].at;
        assert!(at.x.abs() < 1e-4 && (at.z + 4.0).abs() < 1e-4, "{at}");
    }

    #[test]
    fn overlapping_labels_are_refused_and_take_no_space() {
        let mut occupied = Occupied::default();
        assert!(occupied.claim(100.0, 50.0, "8 m", 1));
        assert!(!occupied.claim(110.0, 52.0, "8 m", 1));
        // Clear of the first label; the refused one doesn't block it.
        assert!(occupied.claim(135.0, 52.0, "8 m", 1));
        assert!(occupied.claim(100.0, 66.0, "8 m", 1));
    }

    #[test]
    fn meters_drop_a_trailing_zero() {
        assert_eq!(
            [4.0, 3.5, 3.96, 0.04].map(meters),
            ["4", "3.5", "4", "0"].map(String::from)
        );
    }
}
