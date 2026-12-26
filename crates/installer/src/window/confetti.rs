//! Confetti in the colors of the app icon: a few pieces drift behind the
//! mascot, and a burst flies when the installation is done.
use super::mascot::Mood;
use super::{ACCENT, SIZE};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::f32::consts::TAU;

/// Besides the accent color.
const COLORS: [u32; 4] = [0x62d5dc, 0xd35bd0, 0xf4e27a, 0xf27a4d];
const DRIFTING: u32 = 16;
const BURST: u32 = 110;
/// Seconds until the last piece of a burst is gone.
const BURST_TIME: f32 = 3.2;

/// One piece at one moment.
#[derive(Clone, Copy, Debug)]
struct Piece {
    x: f32,
    y: f32,
    /// Half its width and height.
    size: (f32, f32),
    angle: f32,
    color: u32,
    opacity: f32,
}

/// A number from 0 to 1 that is always the same for `piece` and `trait_`.
fn random(piece: u32, trait_: u32) -> f32 {
    let mut bits = (piece * 8 + trait_).wrapping_mul(0x9e37_79b9);
    bits = (bits ^ (bits >> 15)).wrapping_mul(0x85eb_ca6b);
    bits ^= bits >> 13;
    (bits % 10_000) as f32 / 10_000.
}

fn color(piece: u32) -> u32 {
    let place = piece as usize % (COLORS.len() + 1);
    COLORS.get(place).copied().unwrap_or(ACCENT.get())
}

/// Sinks slowly and comes back at the top.
fn drifting(piece: u32, clock: f32) -> Piece {
    let height = super::mascot::STAGE_HEIGHT;
    let speed = 9. + 14. * random(piece, 0);
    let way = (random(piece, 1) + clock * speed / height) % 1.;
    let sway = 12. * (clock * 0.7 + TAU * random(piece, 2)).sin();
    Piece {
        x: SIZE.0 * random(piece, 3) + sway,
        y: height * way,
        size: (3. + 2. * random(piece, 4), 2. + random(piece, 5)),
        angle: clock * (0.4 + random(piece, 6)) + TAU * random(piece, 7),
        color: color(piece),
        // Fades in at the top and out at the ground.
        opacity: 0.5 * (way * 5.).min(1.) * ((1. - way) * 4.).min(1.),
    }
}

/// Thrown up from the mascot, slowed by the air and pulled down.
fn thrown(piece: u32, since: f32) -> Option<Piece> {
    const DRAG: f32 = 2.2;
    const GRAVITY: f32 = 260.;
    let time = since - 0.24 - 0.16 * random(piece, 0);
    if !(0. ..BURST_TIME).contains(&time) {
        return None;
    }
    let direction = -TAU / 4. + (random(piece, 1) - 0.5) * 2.6;
    let speed = 420. + 620. * random(piece, 2);
    let slowed = (1. - (-DRAG * time).exp()) / DRAG;
    // It flutters: seen from the side it is thin.
    let flutter = (time * (7. + 6. * random(piece, 3))).cos().abs();
    Some(Piece {
        x: SIZE.0 / 2. + direction.cos() * speed * slowed,
        y: 170. + direction.sin() * speed * slowed + GRAVITY * (time - slowed) / DRAG * 1.4,
        size: (
            4. + 3. * random(piece, 4),
            (2.5 + 2. * random(piece, 5)) * flutter.max(0.15),
        ),
        angle: time * (random(piece, 6) - 0.5) * 11.,
        color: color(piece),
        opacity: ((BURST_TIME - time) / 0.9).min(1.),
    })
}

/// `drift` is how visible the drifting pieces are, from 0 to 1, and the size of
/// the mascot's stage, which they stay on.
fn pieces(mood: Mood, (drift, stage): (f32, f32), since: f32, clock: f32) -> Vec<Piece> {
    let mut pieces = Vec::new();
    if drift > 0. {
        pieces.extend((0..DRIFTING).map(|piece| {
            let piece = drifting(piece, clock);
            Piece {
                y: piece.y * stage,
                opacity: piece.opacity * drift.min(1.),
                ..piece
            }
        }));
    }
    if mood == Mood::Cheering {
        pieces.extend((0..BURST).filter_map(|piece| thrown(piece, since)));
    }
    pieces
}

pub fn layer(mood: Mood, drift: (f32, f32), since: f32, clock: f32) -> impl IntoElement {
    canvas(
        move |_, _, _| pieces(mood, drift, since, clock),
        |bounds, pieces, window, _| {
            for piece in pieces {
                paint(piece, bounds.origin, window);
            }
        },
    )
    .absolute()
    .inset_0()
}

fn paint(piece: Piece, origin: Point<Pixels>, window: &mut Window) {
    let (sin, cos) = piece.angle.sin_cos();
    let (width, height) = piece.size;
    let mut path = PathBuilder::fill();
    for (index, (x, y)) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
        .into_iter()
        .enumerate()
    {
        let (x, y) = (x * width, y * height);
        let corner = point(
            px(piece.x + x * cos - y * sin),
            px(piece.y + x * sin + y * cos),
        );
        if index == 0 {
            path.move_to(origin + corner);
        } else {
            path.line_to(origin + corner);
        }
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(piece.color).opacity(piece.opacity));
    }
}

#[cfg(test)]
mod tests {
    use super::{BURST_TIME, Mood, pieces};

    #[test]
    fn a_burst_rises_falls_and_ends() {
        let burst = |since| {
            let all = pieces(Mood::Cheering, (1., 1.), since, 1.);
            all[super::DRIFTING as usize..].to_vec()
        };
        assert!(burst(0.).is_empty());
        let height = |since| {
            let pieces = burst(since);
            pieces.iter().map(|piece| piece.y).sum::<f32>() / pieces.len() as f32
        };
        assert!(height(0.7) < height(0.42));
        assert!(height(3.) > height(1.));
        assert!(burst(BURST_TIME + 0.5).is_empty());
    }

    #[test]
    fn pieces_are_never_brighter_than_paint() {
        for frame in 0..400 {
            let time = frame as f32 / 60.;
            for piece in pieces(Mood::Cheering, (1., 1.), time, time) {
                assert!((0. ..=1.).contains(&piece.opacity), "{piece:?}");
            }
        }
    }
}
