//! The toolbar uses a common 24-unit drawing grid at every display scale.
use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, epaint::CubicBezierShape, vec2};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Icon {
    Cat,
    Gpu,
    Settings,
    Appearance,
    Activity,
    Back,
    NewJob,
    Plus,
    Minus,
    Search,
    Filter,
    View,
    Server,
    Down,
    Up,
    Close,
    Refresh,
    Keyboard,
    Spacious,
    Standard,
    Compact,
    Inspect,
    Clone,
    Rerun,
    Stop,
    Check,
    More,
    SortUp,
    SortDown,
    Undo,
}

type Point = (f32, f32);

impl Icon {
    pub(crate) fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let scale = rect.width().min(rect.height()) / 24.;
        let origin = rect.center() - vec2(12., 12.) * scale;
        let point = |(x, y): Point| origin + vec2(x, y) * scale;
        let stroke = Stroke::new((1.9 * scale).max(1.), color);
        let bounds = |a, b| Rect::from_min_max(point(a), point(b));
        let line = |a, b| {
            painter.line_segment([point(a), point(b)], stroke);
        };
        let path = |points: &[Point]| {
            painter.line(points.iter().copied().map(point).collect(), stroke);
        };
        let curve = |points: [Point; 4]| {
            bezier(painter, points.map(point), stroke);
        };
        let dot = |at, radius: f32| {
            painter.circle_filled(point(at), radius * scale, color);
        };
        let ring = |at, radius: f32| {
            painter.circle_stroke(point(at), radius * scale, stroke);
        };
        let outline = |a, b, radius: f32| {
            painter.rect_stroke(bounds(a, b), radius * scale, stroke, StrokeKind::Middle);
        };
        match self {
            Self::Cat => sleeping_cat(painter, point, scale, color),
            Self::Gpu => {
                outline((5., 5.), (19., 19.), 2.5);
                outline((9., 9.), (15., 15.), 1.);
                for i in [8., 12., 16.] {
                    line((i, 2.), (i, 5.));
                    line((i, 19.), (i, 22.));
                    line((2., i), (5., i));
                    line((19., i), (22., i));
                }
            }
            Self::Settings => {
                // The tooth shoulders form a single closed outline even at 1×.
                let mut edge = Vec::with_capacity(48);
                for i in 0..8 {
                    for (angle, radius) in [
                        (-0.39, 7.95),
                        (-0.23, 7.95),
                        (-0.14, 10.1),
                        (0.14, 10.1),
                        (0.23, 7.95),
                        (0.39, 7.95),
                    ] {
                        let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4 + angle).sin_cos();
                        edge.push(point((12. + cos * radius, 12. + sin * radius)));
                    }
                }
                painter.add(egui::Shape::closed_line(
                    edge,
                    Stroke::new(scale * 1.65, color),
                ));
                ring((12., 12.), 3.35);
            }
            Self::Appearance => {
                ring((12., 12.), 9.);
                let pts = (0..=20)
                    .map(|i| {
                        let a = std::f32::consts::PI * (0.5 + i as f32 / 20.);
                        point((12. + 8.8 * a.cos(), 12. + 8.8 * a.sin()))
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            }
            Self::Back => {
                path(&[(10., 5.), (3., 12.), (10., 19.)]);
                line((3., 12.), (21., 12.));
            }
            Self::Activity => path(&[
                (2., 12.),
                (6., 12.),
                (9., 4.),
                (14., 20.),
                (17., 12.),
                (22., 12.),
            ]),
            Self::NewJob => {
                outline((3., 3.), (21., 21.), 4.);
                line((8., 12.), (16., 12.));
                line((12., 8.), (12., 16.));
            }
            Self::Minus => line((4., 12.), (20., 12.)),
            Self::Plus => {
                line((4., 12.), (20., 12.));
                line((12., 4.), (12., 20.));
            }
            Self::Search => {
                ring((10.5, 10.5), 7.);
                line((15.5, 15.5), (21., 21.));
            }
            Self::Filter => {
                for (x, y) in [(2., 5.5), (5., 12.), (8.5, 18.5)] {
                    line((x, y), (24. - x, y));
                }
            }
            Self::View => {
                for (x, y) in [(8., 7.), (16., 17.)] {
                    line((2., y), (x - 2.5, y));
                    ring((x, y), 2.5);
                    line((x + 2.5, y), (22., y));
                }
            }
            Self::Server => {
                for y in [3., 14.] {
                    outline((2.5, y), (21.5, y + 7.), 2.);
                    dot((6.5, y + 3.5), 1.1);
                }
            }
            Self::Down => path(&[(5.5, 9.), (12., 15.5), (18.5, 9.)]),
            Self::Up => path(&[(5.5, 15.), (12., 8.5), (18.5, 15.)]),
            Self::Close => {
                line((5., 5.), (19., 19.));
                line((5., 19.), (19., 5.));
            }
            Self::Refresh => {
                curve([(3., 10.), (5., 2.), (15., 0.), (21., 9.)]);
                path(&[(21., 3.), (21., 9.), (15., 9.)]);
                curve([(21., 14.), (19., 22.), (9., 24.), (3., 15.)]);
                path(&[(3., 21.), (3., 15.), (9., 15.)]);
            }
            Self::Keyboard => {
                outline((1.5, 5.), (22.5, 19.), 2.5);
                for x in [5.5, 9.8, 14.2, 18.5] {
                    dot((x, 9.), 1.);
                    dot((x, 12.5), 1.);
                }
                line((8., 16.), (16., 16.));
            }
            Self::Spacious => rows(painter, bounds, scale, color, 2, 5.),
            Self::Standard => rows(painter, bounds, scale, color, 3, 3.5),
            Self::Compact => rows(painter, bounds, scale, color, 4, 2.5),
            Self::Inspect => {
                outline((2.5, 4.), (21.5, 20.), 2.5);
                line((14.5, 4.), (14.5, 20.));
            }
            Self::Clone => {
                outline((8., 8.), (21., 21.), 2.5);
                path(&[(5., 16.), (3., 16.), (3., 3.), (16., 3.), (16., 5.)]);
            }
            Self::Rerun => {
                curve([(21., 9.), (17., 0.), (4., 2.), (3., 11.)]);
                curve([(3., 11.), (2., 22.), (17., 25.), (21., 14.)]);
                path(&[(21., 3.), (21., 9.), (15., 9.)]);
            }
            Self::Stop => {
                ring((12., 12.), 9.5);
                painter.rect_filled(bounds((8.5, 8.5), (15.5, 15.5)), scale, color);
            }
            Self::Check => path(&[(4., 12.), (9.5, 17.5), (20.5, 6.5)]),
            Self::More => {
                for x in [5., 12., 19.] {
                    dot((x, 12.), 1.7);
                }
            }
            Self::SortUp | Self::SortDown => {
                let (tip, arm) = if matches!(self, Self::SortUp) {
                    (4., 10.)
                } else {
                    (20., 14.)
                };
                line((12., 4.), (12., 20.));
                path(&[(6., arm), (12., tip), (18., arm)]);
            }
            Self::Undo => {
                path(&[(9., 3.5), (3., 9.5), (9., 15.5)]);
                line((3., 9.5), (15., 9.5));
                curve([(15., 9.5), (23., 9.5), (23., 20.), (15., 20.)]);
                line((15., 20.), (10., 20.));
            }
        }
    }
}

fn rows(
    painter: &Painter,
    bounds: impl Fn(Point, Point) -> Rect,
    scale: f32,
    color: Color32,
    count: u8,
    height: f32,
) {
    let pitch = (17. - height) / f32::from(count - 1);
    for i in 0..count {
        let y = 3.5 + f32::from(i) * pitch;
        painter.rect_filled(bounds((3., y), (21., y + height)), 1.3 * scale, color);
    }
}

fn bezier(painter: &Painter, points: [Pos2; 4], stroke: Stroke) {
    painter.add(CubicBezierShape::from_points_stroke(
        points,
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
}

fn sleeping_cat(
    painter: &Painter,
    point: impl Fn(Point) -> Pos2 + Copy,
    scale: f32,
    color: Color32,
) {
    let stroke = Stroke::new(1.65 * scale, color);
    let curve = |ps: [Point; 4]| bezier(painter, ps.map(point), stroke);
    let ears = [
        (2.3, 11.2),
        (2.3, 5.8),
        (5.3, 8.0),
        (9.0, 8.0),
        (12.0, 5.8),
        (12.0, 11.2),
    ];
    painter.line(ears.map(point).to_vec(), stroke);
    curve([(2.3, 11.2), (1.2, 17.8), (13.1, 17.8), (12., 11.2)]);
    // The back and the returned tip of the tail share one baseline.
    curve([(12., 8.3), (17.0, 4.6), (21.7, 8.0), (21.7, 13.2)]);
    curve([(21.7, 13.2), (21.7, 17.8), (18., 19.0), (14.8, 19.0)]);
    painter.line_segment([point((14.8, 19.)), point((5.3, 19.))], stroke);
    curve([(16., 12.5), (17.6, 12.1), (18.4, 15.9), (14.9, 15.9)]);
    let eye = Stroke::new(1.2 * scale, color);
    for x in [4.5, 8.2] {
        bezier(
            painter,
            [
                (x, 11.8),
                (x + 0.5, 12.5),
                (x + 1.15, 12.5),
                (x + 1.7, 11.8),
            ]
            .map(point),
            eye,
        );
    }
}
