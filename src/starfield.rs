use iced::{
    Color, Point, Rectangle, Renderer, Size, Theme, mouse,
    widget::canvas::{Cache, Frame, Geometry, Path, Program},
};

#[derive(Default)]
pub struct Starfield {
    cache: Cache,
}

impl Starfield {
    pub fn clear(&self) {
        self.cache.clear();
    }
}

impl<Message> Program<Message> for Starfield {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            let width = bounds.width;
            let accent = theme.palette().primary;
            let tint = |strength: f32| {
                Color::from_rgb(
                    accent.r * strength,
                    accent.g * strength,
                    accent.b * strength,
                )
            };
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::from_rgb8(17, 17, 21));

            glow(
                frame,
                Point::new(width * 0.13, 12.0),
                176.0,
                tint(0.48),
                0.65,
            );
            glow(
                frame,
                Point::new(width * 0.88, 29.0),
                155.0,
                tint(0.68),
                0.70,
            );
            glow(
                frame,
                Point::new(width * 0.63, 31.0),
                55.0,
                tint(0.92),
                0.28,
            );
            glow(
                frame,
                Point::new(width * 0.23, 80.0),
                36.0,
                tint(0.72),
                0.28,
            );

            for index in 0..39 {
                let x = (index * 73 % 101) as f32 / 101.0 * (width - 14.0) + 7.0;
                let y = 9.0 + (index * 37 % 107) as f32;
                let alpha = (0.24 + (index * 19 % 25) as f32 / 100.0) * (1.0 - y / 166.0);
                let radius = if index % 13 == 0 { 1.05 } else { 0.67 };
                let color = Color::from_rgba(
                    0.8 + accent.r * 0.2,
                    0.8 + accent.g * 0.2,
                    0.8 + accent.b * 0.2,
                    alpha,
                );
                frame.fill(&Path::circle(Point::new(x, y), radius), color);
                if index % 13 == 0 {
                    frame.fill_rectangle(Point::new(x - 2.0, y - 0.35), Size::new(4.0, 0.7), color);
                    frame.fill_rectangle(Point::new(x - 0.35, y - 2.0), Size::new(0.7, 4.0), color);
                }
            }
        });
        vec![geometry]
    }
}

fn glow(frame: &mut Frame, center: Point, radius: f32, color: Color, strength: f32) {
    const STEPS: u32 = 48;
    let mut previous = 0.0;
    for step in (1..=STEPS).rev() {
        let distance = step as f32 / STEPS as f32;
        let coverage = strength * (1.0 - distance * distance).powi(3);
        let opacity = (coverage - previous) / (1.0 - previous);
        frame.fill(
            &Path::circle(center, radius * distance),
            Color {
                a: opacity,
                ..color
            },
        );
        previous = coverage;
    }
}
