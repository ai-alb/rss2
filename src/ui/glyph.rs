//! The line icons of the html version, drawn from their 24 x 24 coordinates.

use eframe::egui::{pos2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy)]
pub enum Glyph {
    Layers,
    Target,
    Download,
    Upload,
    Undo,
    Outline,
    Fit,
}

/// Draws `glyph` filling `rect` (square), with the html's stroke width of 2 units in 24.
pub fn draw(painter: &Painter, rect: Rect, glyph: Glyph, color: Color32) {
    let unit = rect.width() / 24.0;
    let stroke = Stroke::new(2.0 * unit, color);
    let at = |(x, y): (f32, f32)| -> Pos2 { pos2(rect.left() + x * unit, rect.top() + y * unit) };
    let lines: &[&[(f32, f32)]] = match glyph {
        Glyph::Layers => &[
            &[(12.0, 2.0), (2.0, 7.0), (12.0, 12.0), (22.0, 7.0), (12.0, 2.0)],
            &[(2.0, 17.0), (12.0, 22.0), (22.0, 17.0)],
            &[(2.0, 12.0), (12.0, 17.0), (22.0, 12.0)],
        ],
        Glyph::Target => &[
            &[(22.0, 12.0), (18.0, 12.0)],
            &[(6.0, 12.0), (2.0, 12.0)],
            &[(12.0, 6.0), (12.0, 2.0)],
            &[(12.0, 22.0), (12.0, 18.0)],
        ],
        Glyph::Download => &[
            &[(21.0, 15.0), (21.0, 19.0), (19.0, 21.0), (5.0, 21.0), (3.0, 19.0), (3.0, 15.0)],
            &[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)],
            &[(12.0, 15.0), (12.0, 3.0)],
        ],
        Glyph::Upload => &[
            &[(21.0, 15.0), (21.0, 19.0), (19.0, 21.0), (5.0, 21.0), (3.0, 19.0), (3.0, 15.0)],
            &[(17.0, 8.0), (12.0, 3.0), (7.0, 8.0)],
            &[(12.0, 3.0), (12.0, 15.0)],
        ],
        Glyph::Outline => &[&[
            (5.0, 3.0),
            (19.0, 3.0),
            (20.41, 3.59),
            (21.0, 5.0),
            (21.0, 19.0),
            (20.41, 20.41),
            (19.0, 21.0),
            (5.0, 21.0),
            (3.59, 20.41),
            (3.0, 19.0),
            (3.0, 5.0),
            (3.59, 3.59),
            (5.0, 3.0),
        ]],
        Glyph::Fit => &[
            &[(8.0, 3.0), (5.0, 3.0), (3.59, 3.59), (3.0, 5.0), (3.0, 8.0)],
            &[(16.0, 3.0), (19.0, 3.0), (20.41, 3.59), (21.0, 5.0), (21.0, 8.0)],
            &[(16.0, 21.0), (19.0, 21.0), (20.41, 20.41), (21.0, 19.0), (21.0, 16.0)],
            &[(3.0, 16.0), (3.0, 19.0), (3.59, 20.41), (5.0, 21.0), (8.0, 21.0)],
        ],
        Glyph::Undo => &[
            &[(9.0, 14.0), (4.0, 9.0), (9.0, 4.0)],
            &[
                (4.0, 9.0),
                (14.5, 9.0),
                (17.25, 9.74),
                (19.26, 11.75),
                (20.0, 14.5),
                (19.26, 17.25),
                (17.25, 19.26),
                (14.5, 20.0),
                (11.0, 20.0),
            ],
        ],
    };
    for line in lines {
        painter.add(Shape::line(line.iter().map(|&p| at(p)).collect(), stroke));
    }
    if matches!(glyph, Glyph::Target) {
        painter.circle_stroke(rect.center(), 10.0 * unit, stroke);
    }
}
