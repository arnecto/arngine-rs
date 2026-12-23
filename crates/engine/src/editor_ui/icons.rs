//! Line icons drawn with the painter, on a 24 x 24 grid with y downwards.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

use crate::object::Mark::{self, Circle, Closed, Line};

/// Side of an icon on screen, in points.
pub(super) const SIZE: f32 = 16.0;

/// Stroke width at `SIZE`.
const STROKE: f32 = 1.3;

#[derive(Clone, Copy, Debug)]
pub(super) enum Icon {
    /// Of a group of objects (`object::Group::icon`).
    Marks(&'static [Mark]),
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
    Stop,
    Check,
    Gear,
    Hide,
    /// Nothing, to align a menu entry with those that have a mark.
    Blank,
    Select,
    Move,
    Rotate,
    Magnet,
    /// Of the files in the asset browser: a model, a picture, a scene and any other.
    Cube,
    Picture,
    Flag,
    File,
}

/// The outline of the gear.
const GEAR: [[f32; 2]; 32] = [
    [18.7, 10.1],
    [21.7, 10.5],
    [21.7, 13.5],
    [18.7, 13.9],
    [18.1, 15.4],
    [19.9, 17.8],
    [17.8, 19.9],
    [15.4, 18.1],
    [13.9, 18.7],
    [13.5, 21.7],
    [10.5, 21.7],
    [10.1, 18.7],
    [8.6, 18.1],
    [6.2, 19.9],
    [4.1, 17.8],
    [5.9, 15.4],
    [5.3, 13.9],
    [2.3, 13.5],
    [2.3, 10.5],
    [5.3, 10.1],
    [5.9, 8.6],
    [4.1, 6.2],
    [6.2, 4.1],
    [8.6, 5.9],
    [10.1, 5.3],
    [10.5, 2.3],
    [13.5, 2.3],
    [13.9, 5.3],
    [15.4, 5.9],
    [17.8, 4.1],
    [19.9, 6.2],
    [18.1, 8.6],
];

impl Icon {
    fn marks(self) -> &'static [Mark] {
        match self {
            Self::Marks(marks) => marks,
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
            Self::Stop => &[Closed(&[
                [6.0, 6.0],
                [18.0, 6.0],
                [18.0, 18.0],
                [6.0, 18.0],
            ])],
            Self::Play => &[Closed(&[[7.0, 4.0], [20.0, 12.0], [7.0, 20.0]])],
            Self::Check => &[Line(&[[4.0, 12.0], [9.0, 17.0], [20.0, 6.0]])],
            // Eight teeth round a hub.
            Self::Gear => &[Closed(&GEAR), Circle([12.0, 12.0], 3.0)],
            // A crossed out eye.
            Self::Hide => &[
                Closed(&[
                    [2.0, 12.0],
                    [6.0, 7.0],
                    [12.0, 5.0],
                    [18.0, 7.0],
                    [22.0, 12.0],
                    [18.0, 17.0],
                    [12.0, 19.0],
                    [6.0, 17.0],
                ]),
                Circle([12.0, 12.0], 3.0),
                Line(&[[4.0, 20.0], [20.0, 4.0]]),
            ],
            Self::Blank => &[],
            // An arrow pointer.
            Self::Select => &[Closed(&[
                [5.0, 3.0],
                [19.0, 11.0],
                [13.0, 13.0],
                [10.0, 19.0],
            ])],
            Self::Move => &[
                Line(&[[12.0, 2.0], [12.0, 22.0]]),
                Line(&[[2.0, 12.0], [22.0, 12.0]]),
                Line(&[[9.0, 5.0], [12.0, 2.0], [15.0, 5.0]]),
                Line(&[[9.0, 19.0], [12.0, 22.0], [15.0, 19.0]]),
                Line(&[[5.0, 9.0], [2.0, 12.0], [5.0, 15.0]]),
                Line(&[[19.0, 9.0], [22.0, 12.0], [19.0, 15.0]]),
            ],
            // Two arrows round a circle.
            Self::Rotate => &[
                Line(&[
                    [4.0, 10.0],
                    [6.0, 6.0],
                    [12.0, 4.0],
                    [18.0, 6.0],
                    [20.0, 10.0],
                ]),
                Line(&[[20.0, 5.0], [20.0, 10.0], [15.0, 10.0]]),
                Line(&[
                    [20.0, 14.0],
                    [18.0, 18.0],
                    [12.0, 20.0],
                    [6.0, 18.0],
                    [4.0, 14.0],
                ]),
                Line(&[[4.0, 19.0], [4.0, 14.0], [9.0, 14.0]]),
            ],
            Self::Cube => &[
                Closed(&[
                    [12.0, 3.0],
                    [20.0, 7.0],
                    [20.0, 17.0],
                    [12.0, 21.0],
                    [4.0, 17.0],
                    [4.0, 7.0],
                ]),
                Line(&[[4.0, 7.0], [12.0, 11.0], [20.0, 7.0]]),
                Line(&[[12.0, 11.0], [12.0, 21.0]]),
            ],
            Self::Picture => &[
                Closed(&[[3.0, 5.0], [21.0, 5.0], [21.0, 19.0], [3.0, 19.0]]),
                Line(&[
                    [3.0, 17.0],
                    [9.0, 11.0],
                    [14.0, 16.0],
                    [17.0, 13.0],
                    [21.0, 17.0],
                ]),
                Circle([16.0, 9.0], 1.5),
            ],
            Self::Flag => &[
                Line(&[[6.0, 21.0], [6.0, 4.0]]),
                Line(&[
                    [6.0, 5.0],
                    [19.0, 5.0],
                    [15.0, 9.0],
                    [19.0, 13.0],
                    [6.0, 13.0],
                ]),
            ],
            Self::File => &[
                Closed(&[
                    [6.0, 3.0],
                    [14.0, 3.0],
                    [18.0, 7.0],
                    [18.0, 21.0],
                    [6.0, 21.0],
                ]),
                Line(&[[14.0, 3.0], [14.0, 7.0], [18.0, 7.0]]),
            ],
            // A horseshoe magnet.
            Self::Magnet => &[
                Closed(&[
                    [5.0, 4.0],
                    [9.0, 4.0],
                    [9.0, 13.0],
                    [10.0, 15.0],
                    [12.0, 16.0],
                    [14.0, 15.0],
                    [15.0, 13.0],
                    [15.0, 4.0],
                    [19.0, 4.0],
                    [19.0, 13.0],
                    [17.0, 18.0],
                    [12.0, 20.0],
                    [7.0, 18.0],
                    [5.0, 13.0],
                ]),
                Line(&[[5.0, 8.0], [9.0, 8.0]]),
                Line(&[[15.0, 8.0], [19.0, 8.0]]),
            ],
        }
    }
}

/// Draws `icon` into the square `rect`.
pub(super) fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let scale = rect.width() / 24.0;
    let at = |[x, y]: [f32; 2]| -> Pos2 { rect.min + scale * pos2(x, y).to_vec2() };
    let stroke = Stroke::new(STROKE * rect.width() / SIZE, color);
    for mark in icon.marks() {
        match mark {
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
