//! The handlers of a script, as plain data: the game calls them and `docs/SCRIPT_API.md`
//! tells of them.

use engine::Event;
use engine::calls::{CallValue, Kind, Sort};

/// A function that a script can have in the table that its file returns.
pub(crate) struct Handler {
    pub name: &'static str,
    pub takes: &'static [(&'static str, Kind)],
    pub help: &'static str,
}

const OBJECT: Kind = Kind::Id(Sort::Object);
const OTHER: Kind = Kind::Maybe(&OBJECT);

/// All, in the order in which a step calls them.
pub(crate) const HANDLERS: &[Handler] = &[
    Handler {
        name: "start",
        takes: &[],
        help: "The level stands at its beginning, also after a restart or a change of level. \
               Each time the script is new: its variables and `self.state` are as in the file.",
    },
    Handler {
        name: "module_event",
        takes: &[
            ("name", Kind::Text),
            ("object", OBJECT),
            ("other", OTHER),
            ("part", Kind::Text),
            ("position", Kind::Vector),
            ("amount", Kind::Number),
        ],
        help: "Something that a module of the engine reports.",
    },
    Handler {
        name: "impact",
        takes: &[
            ("object", OBJECT),
            ("other", OTHER),
            ("position", Kind::Vector),
            ("speed", Kind::Number),
        ],
        help: "A model hit something, or was hit, at 2 m/s or more. `other` is the second \
               object if that is a model too.",
    },
    Handler {
        name: "contact_ended",
        takes: &[("object", OBJECT), ("other", OTHER)],
        help: "They no longer touch, or one of the two is gone.",
    },
    Handler {
        name: "contact_began",
        takes: &[("object", OBJECT), ("other", OTHER)],
        help: "Two things began to touch; the first can be moved. The ground does not count.",
    },
    Handler {
        name: "zone_entered",
        takes: &[("zone", OBJECT), ("object", OBJECT)],
        help: "The middle of an object that moves came into a zone.",
    },
    Handler {
        name: "zone_left",
        takes: &[("zone", OBJECT), ("object", OBJECT)],
        help: "It left the zone, or one of the two is gone.",
    },
    Handler {
        name: "timer",
        takes: &[
            ("name", Kind::Maybe(&Kind::Text)),
            ("timer", Kind::Id(Sort::Timer)),
        ],
        help: "The time of a timer is over. `name` is what `game.start_timer` was given.",
    },
    Handler {
        name: "animation_done",
        takes: &[("object", OBJECT), ("layer", Kind::Text)],
        help: "A clip that plays once came to its end (`game.play_animation`, \
               `game.add_animation`). `layer` is `lower`, where the character stays in the last \
               pose, `upper` or `added`. A clip that another one replaced or that was stopped \
               tells nothing.",
    },
    Handler {
        name: "tick",
        takes: &[],
        help: "Once in every step, 60 times a second, after the events.",
    },
    Handler {
        name: "paused_tick",
        takes: &[],
        help: "Instead of all of the above in every step while the game is paused.",
    },
    Handler {
        name: "ui",
        takes: &[],
        help: "Once in every step, after `tick` or `paused_tick`, and after `start`: what the \
               game shows, with the calls of `ui`. It can ask but not command.",
    },
];

fn id(object: engine::ObjectId) -> CallValue {
    CallValue::Id(Sort::Object, object.raw())
}

fn maybe(object: Option<engine::ObjectId>) -> CallValue {
    object.map_or(CallValue::Nothing, id)
}

/// The handler of an event and its arguments; `None` for one that scripts do not know yet.
/// That of a timer gets its name from whoever keeps the names.
pub(crate) fn told(event: &Event) -> Option<(&'static str, Vec<CallValue>)> {
    Some(match *event {
        Event::ZoneEntered { zone, object } => ("zone_entered", vec![id(zone), id(object)]),
        Event::ZoneLeft { zone, object } => ("zone_left", vec![id(zone), id(object)]),
        Event::TimerDone(timer) => {
            let timer = CallValue::Id(Sort::Timer, timer.raw());
            ("timer", vec![CallValue::Nothing, timer])
        }
        Event::Impact {
            object,
            other,
            position,
            speed,
        } => {
            let (position, speed) = (CallValue::Vector(position), CallValue::Number(speed.into()));
            ("impact", vec![id(object), maybe(other), position, speed])
        }
        Event::ContactBegan { object, other } => ("contact_began", vec![id(object), maybe(other)]),
        Event::ContactEnded { object, other } => ("contact_ended", vec![id(object), maybe(other)]),
        Event::AnimationDone { object, layer } => (
            "animation_done",
            vec![id(object), CallValue::Text(layer.name().into())],
        ),
        Event::Module(event) => (
            "module_event",
            vec![
                CallValue::Text(event.name.into()),
                id(event.object),
                maybe(event.other),
                CallValue::Text(event.part.into()),
                CallValue::Vector(event.position),
                CallValue::Number(event.amount.into()),
            ],
        ),
        _ => return None,
    })
}

/// The handler that `name` was probably meant to be, if it is none: `on_tik` for `tick`. A
/// script may have functions of its own in its table, so it has to be very close.
pub(crate) fn meant(name: &str) -> Option<&'static str> {
    if HANDLERS.iter().any(|handler| handler.name == name) {
        return None;
    }
    let plain = |name: &str| {
        let letters = name.chars().filter(|c| *c != '_');
        letters.flat_map(char::to_lowercase).collect::<Vec<char>>()
    };
    let given = plain(name);
    let without_on = given.strip_prefix(&['o', 'n']);
    let close = |wanted: &[char]| {
        let near = |given: &[char]| {
            given == wanted || (wanted.len() > 2 && one_letter_apart(given, wanted))
        };
        near(&given) || without_on.is_some_and(near)
    };
    let found = HANDLERS.iter().find(|handler| close(&plain(handler.name)));
    found.map(|handler| handler.name)
}

/// Whether a letter is missing, is too much, or two neighbours are swapped. Another letter
/// does not count: `kick` is a good name for a function.
fn one_letter_apart(a: &[char], b: &[char]) -> bool {
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    let same = short.iter().zip(long).take_while(|(a, b)| a == b).count();
    match long.len() - short.len() {
        0 => {
            same + 1 < long.len()
                && short[same] == long[same + 1]
                && short[same + 1] == long[same]
                && short[same + 2..] == long[same + 2..]
        }
        1 => short[same..] == long[same + 1..],
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_a_slip_is_known_and_a_good_one_left_alone() {
        for (given, wanted) in [
            ("tik", "tick"),
            ("on_tik", "tick"),
            ("on_tick", "tick"),
            ("Tick", "tick"),
            ("tcik", "tick"),
            ("onZoneEntered", "zone_entered"),
            ("zone_enterd", "zone_entered"),
            ("UI", "ui"),
            ("on_ui", "ui"),
            ("timers", "timer"),
        ] {
            assert_eq!(meant(given), Some(wanted), "{given}");
        }
        for good in [
            "tick", "ui", "start", "kick", "pick", "restart", "u", "i", "on", "", "drive", "win",
            "stop",
        ] {
            assert_eq!(meant(good), None, "{good}");
        }
    }
}
