//! The `"environment"` section of a level file: the light and sky around the sun
//! (`crate::environment`). Each value is read on its own: a wrong one is a console warning
//! and has its default, and the level still loads.

use serde::Serialize;
use serde_json::Value as Json;

use super::quoted;
use crate::environment::{Colour, Environment, FOG_END, FOG_MIN_DEPTH, FOG_START, Fog, STRENGTH};
use crate::log;

/// The section as written. Only what differs from the default is in it.
#[derive(Serialize)]
pub(super) struct EnvironmentOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    sun_colour: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sun_strength: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    zenith_colour: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    horizon_colour: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ambient_colour: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ambient_strength: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fog: Option<FogOut>,
}

#[derive(Serialize)]
struct FogOut {
    on: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    colour: Option<Colour>,
    start: f32,
    end: f32,
}

/// What a file has of `environment`; `None` if nothing differs from the default.
pub(super) fn written(environment: &Environment) -> Option<EnvironmentOut> {
    let default = Environment::default();
    if *environment == default {
        return None;
    }
    let fog = environment.fog;
    Some(EnvironmentOut {
        sun_colour: environment.sun_colour,
        sun_strength: (environment.sun_strength != default.sun_strength)
            .then_some(environment.sun_strength),
        zenith_colour: environment.zenith,
        horizon_colour: environment.horizon,
        ambient_colour: (environment.ambient_colour != default.ambient_colour)
            .then_some(environment.ambient_colour),
        ambient_strength: (environment.ambient_strength != default.ambient_strength)
            .then_some(environment.ambient_strength),
        fog: (fog != default.fog).then_some(FogOut {
            on: fog.on,
            colour: fog.colour,
            start: fog.start,
            end: fog.end,
        }),
    })
}

fn warn(what: &str, wanted: &str, json: &Json) {
    log::warning(
        "level",
        format_args!(
            "environment: {what} {} is not {wanted}; the default is used",
            quoted(&json.to_string())
        ),
    );
}

/// The `f32` that the number says, if it lies in `range`.
fn number(json: &Json, range: &std::ops::RangeInclusive<f32>) -> Option<f32> {
    // Through the text, as `Exact`: rounding the `f64` could miss the nearest `f32`.
    let value: f32 = json.as_f64()?.to_string().parse().ok()?;
    range.contains(&value).then_some(value)
}

/// Sets `to` from `json`, or warns.
fn set_number(to: &mut f32, what: &str, json: &Json, range: &std::ops::RangeInclusive<f32>) {
    match number(json, range) {
        Some(value) => *to = value,
        None => {
            let wanted = format!("a number from {} to {}", range.start(), range.end());
            warn(what, &wanted, json);
        }
    }
}

fn colour(what: &str, json: &Json) -> Option<Colour> {
    let parts = match json.as_array().map(Vec::as_slice) {
        Some([r, g, b]) => [r, g, b].map(|part| number(part, &(0.0..=1.0))),
        _ => [None; 3],
    };
    match parts {
        [Some(r), Some(g), Some(b)] => Some([r, g, b]),
        _ => {
            warn(what, "three numbers from 0 to 1", json);
            None
        }
    }
}

fn unknown(what: &str) {
    log::warning(
        "level",
        format_args!(
            "environment: there is no value \"{}\"; it is left out",
            quoted(what)
        ),
    );
}

fn read_fog(json: &Json) -> Fog {
    let mut fog = Fog::default();
    let Some(values) = json.as_object() else {
        warn("fog", "an object", json);
        return fog;
    };
    for (name, json) in values {
        match name.as_str() {
            "on" => match json.as_bool() {
                Some(on) => fog.on = on,
                None => warn("fog on", "true or false", json),
            },
            "colour" => fog.colour = colour("fog colour", json),
            "start" => set_number(&mut fog.start, "fog start", json, &FOG_START),
            "end" => set_number(&mut fog.end, "fog end", json, &FOG_END),
            other => unknown(&format!("fog {other}")),
        }
    }
    if fog.end < fog.start + FOG_MIN_DEPTH {
        log::warning(
            "level",
            format_args!(
                "environment: fog must end at least {FOG_MIN_DEPTH} m behind its start; the \
                 default distances are used"
            ),
        );
        let default = Fog::default();
        (fog.start, fog.end) = (default.start, default.end);
    }
    fog
}

/// The environment that the section `json` says; `None` is a file without one.
pub(super) fn read(json: Option<&Json>) -> Environment {
    let mut environment = Environment::default();
    let Some(json) = json else {
        return environment;
    };
    let Some(values) = json.as_object() else {
        if !json.is_null() {
            warn("the section", "an object", json);
        }
        return environment;
    };
    for (name, json) in values {
        match name.as_str() {
            "sun_colour" => environment.sun_colour = colour(name, json),
            "sun_strength" => {
                set_number(&mut environment.sun_strength, name, json, &STRENGTH);
            }
            "zenith_colour" => environment.zenith = colour(name, json),
            "horizon_colour" => environment.horizon = colour(name, json),
            "ambient_colour" => {
                if let Some(colour) = colour(name, json) {
                    environment.ambient_colour = colour;
                }
            }
            "ambient_strength" => {
                set_number(&mut environment.ambient_strength, name, json, &STRENGTH);
            }
            "fog" => environment.fog = read_fog(json),
            other => unknown(other),
        }
    }
    environment
}

#[cfg(test)]
mod tests {
    use super::super::Level;
    use crate::environment::{Environment, Fog};
    use crate::obstacle;

    fn level(section: &str) -> String {
        format!(r#"{{ "version": 3, "objects": [], "environment": {section} }}"#)
    }

    fn read_back(text: &str) -> Level {
        Level::from_json(text, &obstacle::CATALOG).expect("loads")
    }

    #[test]
    fn a_level_without_a_changed_environment_has_no_section() {
        let text = read_back(r#"{ "version": 3, "objects": [] }"#)
            .to_json()
            .expect("writes");
        assert!(!text.contains("environment"), "{text}");
        let level = read_back(&text);
        assert_eq!(level.sun.environment, Environment::default());
    }

    #[test]
    fn every_value_is_written_and_read_back() {
        let mut level = Level::default();
        level.sun.set_angles(250.0, 12.0);
        level.sun.environment = Environment {
            sun_colour: Some([1.0, 0.6, 0.3]),
            sun_strength: 1.3,
            zenith: Some([0.1, 0.1, 0.25]),
            horizon: Some([0.8, 0.35, 0.2]),
            ambient_colour: [0.9, 0.8, 1.0],
            ambient_strength: 0.7,
            fog: Fog {
                on: true,
                colour: Some([0.5, 0.4, 0.4]),
                start: 8.5,
                end: 90.0,
            },
        };
        let text = level.to_json().expect("writes");
        assert!(text.contains("\"sun_colour\": [1.0, 0.6, 0.3]"), "{text}");
        assert_eq!(read_back(&text).sun, level.sun);
        // Off, but with settings of its own.
        level.sun.environment.fog.on = false;
        level.sun.environment.fog.colour = None;
        let text = level.to_json().expect("writes");
        assert_eq!(read_back(&text).sun, level.sun);
    }

    #[test]
    fn a_wrong_value_has_its_default_and_the_others_stay() {
        let text = level(
            r#"{ "sun_colour": [1.0, 2.0, 0.0], "sun_strength": 9, "ambient_strength": 0.5,
                 "zenith_colour": "blue", "clouds": 3,
                 "fog": { "on": 1, "start": 50.0, "end": 20.0, "colour": [0.0, 0.5] } }"#,
        );
        let environment = read_back(&text).sun.environment;
        let expected = Environment {
            ambient_strength: 0.5,
            ..Environment::default()
        };
        assert_eq!(environment, expected);
        for section in ["null", "3", "[]", r#"{ "fog": true }"#] {
            let environment = read_back(&level(section)).sun.environment;
            assert_eq!(environment, Environment::default(), "{section}");
        }
    }
}
