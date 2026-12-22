//! Line icons drawn with the painter, on a 24 x 24 grid with y downwards.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

/// Side of an icon on screen, in points.
pub(super) const SIZE: f32 = 16.0;

/// Stroke width at `SIZE`.
const STROKE: f32 = 1.3;

#[derive(Clone, Copy, Debug)]
pub(super) enum Icon {
    Car,
    Cube,
    Sun,
    Trash,
    Focus,
    Reset,
    ChevronDown,
    ChevronRight,
    Plus,
    Save,
    Open,
    Undo,
    Redo,
    Play,
    More,
    Check,
}

enum Part {
    Line(&'static [[f32; 2]]),
    Closed(&'static [[f32; 2]]),
    Circle([f32; 2], f32),
}

use Part::{Circle, Closed, Line};

impl Icon {
    fn parts(self) -> &'static [Part] {
        match self {
            Self::Car => &[
                Closed(&[
                    [4.0, 16.0],
                    [4.0, 12.0],
                    [6.0, 7.0],
                    [18.0, 7.0],
                    [20.0, 12.0],
                    [20.0, 16.0],
                ]),
                Line(&[[4.0, 12.0], [20.0, 12.0]]),
                Line(&[[7.0, 16.0], [7.0, 18.0]]),
                Line(&[[17.0, 16.0], [17.0, 18.0]]),
            ],
            Self::Cube => &[
                Closed(&[
                    [12.0, 3.0],
                    [20.0, 7.5],
                    [20.0, 16.5],
                    [12.0, 21.0],
                    [4.0, 16.5],
                    [4.0, 7.5],
                ]),
                Line(&[[4.0, 7.5], [12.0, 12.0], [20.0, 7.5]]),
                Line(&[[12.0, 12.0], [12.0, 21.0]]),
            ],
            Self::Sun => &[
                Circle([12.0, 12.0], 4.0),
                Line(&[[12.0, 2.0], [12.0, 5.0]]),
                Line(&[[12.0, 19.0], [12.0, 22.0]]),
                Line(&[[2.0, 12.0], [5.0, 12.0]]),
                Line(&[[19.0, 12.0], [22.0, 12.0]]),
                Line(&[[5.0, 5.0], [7.0, 7.0]]),
                Line(&[[17.0, 17.0], [19.0, 19.0]]),
                Line(&[[19.0, 5.0], [17.0, 7.0]]),
                Line(&[[7.0, 17.0], [5.0, 19.0]]),
            ],
            Self::Trash => &[
                Line(&[[4.0, 7.0], [20.0, 7.0]]),
                Line(&[[9.0, 7.0], [9.0, 4.0], [15.0, 4.0], [15.0, 7.0]]),
                Line(&[[6.0, 7.0], [7.0, 20.0], [17.0, 20.0], [18.0, 7.0]]),
            ],
            Self::Focus => &[
                Line(&[[4.0, 9.0], [4.0, 4.0], [9.0, 4.0]]),
                Line(&[[15.0, 4.0], [20.0, 4.0], [20.0, 9.0]]),
                Line(&[[20.0, 15.0], [20.0, 20.0], [15.0, 20.0]]),
                Line(&[[9.0, 20.0], [4.0, 20.0], [4.0, 15.0]]),
                Circle([12.0, 12.0], 2.0),
            ],
            // Three quarters of a circle of radius 8, with an arrow head.
            Self::Reset => &[
                Line(&[
                    [4.0, 12.0],
                    [5.1, 16.0],
                    [8.0, 18.9],
                    [12.0, 20.0],
                    [16.0, 18.9],
                    [18.9, 16.0],
                    [20.0, 12.0],
                    [18.9, 8.0],
                    [16.0, 5.1],
                    [12.0, 4.0],
                    [8.0, 5.1],
                    [7.0, 6.0],
                ]),
                Line(&[[7.0, 2.0], [7.0, 6.0], [11.0, 6.0]]),
            ],
            Self::ChevronDown => &[Line(&[[7.0, 10.0], [12.0, 15.0], [17.0, 10.0]])],
            Self::ChevronRight => &[Line(&[[10.0, 7.0], [15.0, 12.0], [10.0, 17.0]])],
            Self::Plus => &[
                Line(&[[12.0, 5.0], [12.0, 19.0]]),
                Line(&[[5.0, 12.0], [19.0, 12.0]]),
            ],
            Self::Save => &[
                Closed(&[
                    [5.0, 4.0],
                    [16.0, 4.0],
                    [19.0, 7.0],
                    [19.0, 20.0],
                    [5.0, 20.0],
                ]),
                Line(&[[8.0, 4.0], [8.0, 9.0], [15.0, 9.0], [15.0, 4.0]]),
                Line(&[[8.0, 20.0], [8.0, 14.0], [16.0, 14.0], [16.0, 20.0]]),
            ],
            // A folder.
            Self::Open => &[Closed(&[
                [3.0, 6.0],
                [9.0, 6.0],
                [11.0, 8.0],
                [21.0, 8.0],
                [21.0, 19.0],
                [3.0, 19.0],
            ])],
            Self::Undo => &[
                Line(&[[9.0, 7.0], [4.0, 12.0], [9.0, 17.0]]),
                Line(&[
                    [4.0, 12.0],
                    [14.0, 12.0],
                    [17.0, 13.0],
                    [19.0, 15.0],
                    [20.0, 18.0],
                ]),
            ],
            Self::Redo => &[
                Line(&[[15.0, 7.0], [20.0, 12.0], [15.0, 17.0]]),
                Line(&[
                    [20.0, 12.0],
                    [10.0, 12.0],
                    [7.0, 13.0],
                    [5.0, 15.0],
                    [4.0, 18.0],
                ]),
            ],
            Self::Play => &[Closed(&[[7.0, 4.0], [20.0, 12.0], [7.0, 20.0]])],
            Self::More => &[
                Circle([5.0, 12.0], 1.0),
                Circle([12.0, 12.0], 1.0),
                Circle([19.0, 12.0], 1.0),
            ],
            Self::Check => &[Line(&[[4.0, 12.0], [9.0, 17.0], [20.0, 6.0]])],
        }
    }
}

/// Draws `icon` into the square `rect`.
pub(super) fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let scale = rect.width() / 24.0;
    let at = |[x, y]: [f32; 2]| -> Pos2 { rect.min + scale * pos2(x, y).to_vec2() };
    let stroke = Stroke::new(STROKE * rect.width() / SIZE, color);
    for part in icon.parts() {
        match part {
            Line(points) => {
                let points = points.iter().map(|&p| at(p)).collect();
                painter.add(Shape::line(points, stroke));
            }
            Closed(points) => {
                let points = points.iter().map(|&p| at(p)).collect();
                painter.add(Shape::closed_line(points, stroke));
            }
            Circle(centre, radius) => {
                painter.circle_stroke(at(*centre), radius * scale, stroke);
            }
        }
    }
}
