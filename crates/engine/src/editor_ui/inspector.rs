//! The inspector: the fields of the selected object, or else the light and the car data.

use std::ops::RangeInclusive;

use egui::{Align, DragValue, Layout, Sense, Slider, TextStyle, Ui, vec2};
use glam::Vec3;

use super::Actions;
use super::icons::{self, Icon};
use super::theme::{self, ROW_HEIGHT};
use super::widgets::{IconButton, Tag, field, number_style, section, segmented, single, triple};
use crate::car::launch::{Direction, MAX_SPEED_KMH, MAX_SPIN_DPS};
use crate::car::{CarId, CarSim};
use crate::car_params::CarFiles;
use crate::car_type::CarType;
use crate::editor::{Editor, Object};
use crate::placement;
use crate::sun::{self, Sun};

/// Everything below the panel's title.
pub(super) fn show(
    ui: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    car_data: &CarFiles,
    actions: &mut Actions,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let selected = editor.highlight().and_then(|o| o.pose(sim).map(|_| o));
    let Some(object) = selected else {
        title(ui, Icon::Sun, "Sun", |_| {});
        spaced(ui, "Light", |ui| sun_controls(ui, sun));
        spaced(ui, "Car data", |ui| car_data_lines(ui, car_data));
        return;
    };
    // Widget identities depend on the object, so that text typed for one object is never
    // applied to another.
    ui.push_id(object, |ui| {
        if !header(ui, editor, sim, object, actions) {
            return;
        }
        spaced(ui, "Transform", |ui| transform(ui, editor, sim, object));
        if let Object::Car(id) = object {
            spaced(ui, "Vehicle", |ui| vehicle(ui, editor, sim, id));
            spaced(ui, "Launch", |ui| launch(ui, editor, sim));
        }
    });
}

/// A section whose rows keep the usual spacing.
fn spaced(ui: &mut Ui, name: &'static str, add: impl FnOnce(&mut Ui)) {
    let spacing = ui.ctx().global_style().spacing.item_spacing;
    section(ui, name, |ui| {
        ui.spacing_mut().item_spacing = spacing;
        add(ui);
    });
    ui.add_space(1.0);
}

/// The icon and name of what is shown, and `buttons` at the right.
fn title(ui: &mut Ui, icon: Icon, name: &str, buttons: impl FnOnce(&mut Ui)) {
    let theme = theme::of(ui.ctx());
    ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT + 12.0);
        ui.add_space(10.0);
        let (rect, _) = ui.allocate_exact_size(vec2(icons::SIZE, icons::SIZE), Sense::hover());
        icons::paint(ui.painter(), rect, icon, theme.text);
        ui.add_space(6.0);
        ui.label(egui::RichText::new(name).text_style(TextStyle::Heading));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(8.0);
            buttons(ui);
        });
    });
}

/// The title of an object with Focus and Delete. Returns `false` if it was deleted.
fn header(
    ui: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    object: Object,
    actions: &mut Actions,
) -> bool {
    let icon = match object {
        Object::Car(_) => Icon::Car,
        Object::Obstacle(_) => Icon::Cube,
    };
    let deletable = editor.can_delete(sim);
    let mut delete = false;
    title(ui, icon, &object.name(sim), |ui| {
        let button = ui.add_enabled(deletable, IconButton::new(Icon::Trash, ""));
        delete = button
            .on_hover_text("Delete (Del)")
            .on_disabled_hover_text("The last car cannot be deleted.")
            .clicked();
        let button = ui.add(IconButton::new(Icon::Focus, ""));
        actions.focus |= button.on_hover_text("Focus (C)").clicked();
    });
    if delete {
        editor.delete(sim);
    }
    !delete
}

/// A number field. Returns the new value only when the user changed it.
fn number(
    ui: &mut Ui,
    size: egui::Vec2,
    value: f32,
    range: RangeInclusive<f64>,
    speed: f64,
) -> Option<f32> {
    // The widget gets the value as it is displayed, so that entering and leaving the field
    // does not count as an edit. A value outside the range is shown as it is.
    // Adding zero turns -0.0 into 0.0, which is shown without a sign.
    let mut shown = (f64::from(value) * 100.0).round() / 100.0 + 0.0;
    let response = ui.add_sized(
        size,
        DragValue::new(&mut shown)
            .range(range)
            .clamp_existing_to_range(false)
            .speed(speed)
            .fixed_decimals(2)
            .update_while_editing(false),
    );
    response.changed().then_some(shown as f32)
}

/// Position, and for a car the rotation.
fn transform(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, object: Object) {
    let theme = theme::of(ui.ctx());
    let Some(pose) = object.pose(sim) else {
        return;
    };
    let position = pose.position;
    field(ui, "Position", "Position, m", |ui| {
        let area = f64::from(placement::AREA);
        let height = 0.0..=f64::from(placement::MAX_HEIGHT);
        let ranges = [(-area..=area, 0.05), (height, 0.02), (-area..=area, 0.05)];
        let tags = [
            Tag {
                letter: "X",
                color: theme.axis_x,
                hint: "X, m",
            },
            Tag {
                letter: "Y",
                color: theme.axis_y,
                hint: "Y, m (height)",
            },
            Tag {
                letter: "Z",
                color: theme.axis_z,
                hint: "Z, m",
            },
        ];
        let mut new = [None; 3];
        triple(ui, tags, |ui, i, size| {
            let (range, speed) = ranges[i].clone();
            new[i] = number(ui, size, position[i], range, speed);
        });
        if new.iter().any(Option::is_some) {
            let edited = Vec3::from_array(std::array::from_fn(|i| new[i].unwrap_or(position[i])));
            editor.set_position(sim, edited);
        }
    });
    if matches!(object, Object::Car(_)) {
        rotation(ui, editor, sim, object);
    } else {
        obstacle_yaw(ui, editor, sim, object);
    }
}

/// An obstacle turns about the vertical only.
fn obstacle_yaw(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, object: Object) {
    let theme = theme::of(ui.ctx());
    let Some(pose) = object.pose(sim) else {
        return;
    };
    let [yaw, ..] = placement::euler_degrees(pose.rotation);
    field(ui, "Yaw", "Yaw, degrees", |ui| {
        let tag = Tag {
            letter: "Y",
            color: theme.axis_y,
            hint: "Yaw, deg",
        };
        let mut new = None;
        single(ui, tag, |ui, size| {
            new = number(ui, size, yaw, -360.0..=360.0, 0.5);
        });
        if let Some(new) = new {
            editor.set_yaw(sim, new);
        }
    });
}

fn rotation(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, object: Object) {
    let theme = theme::of(ui.ctx());
    let Some(pose) = object.pose(sim) else {
        return;
    };
    let angles = placement::euler_degrees(pose.rotation);
    field(ui, "Rotation", "Rotation, degrees", |ui| {
        let ranges = [-360.0..=360.0, -90.0..=90.0, -360.0..=360.0];
        let tags = [
            Tag {
                letter: "Y",
                color: theme.axis_y,
                hint: "Yaw, deg",
            },
            Tag {
                letter: "P",
                color: theme.axis_z,
                hint: "Pitch, deg",
            },
            Tag {
                letter: "R",
                color: theme.axis_x,
                hint: "Roll, deg",
            },
        ];
        let mut new = [None; 3];
        triple(ui, tags, |ui, i, size| {
            new[i] = number(ui, size, angles[i], ranges[i].clone(), 0.5);
        });
        if new.iter().any(Option::is_some) {
            let edited = std::array::from_fn(|i| new[i].unwrap_or(angles[i]));
            editor.set_car_angles(sim, edited);
        }
    });
}

/// The type of the car, and whether it is the driven one.
fn vehicle(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, id: CarId) {
    // A change only asks for the type; the window rebuilds the car for it.
    let Some(mut car_type) = sim.layout().car(id).map(|c| c.car_type) else {
        return;
    };
    field(ui, "Type", "Car type", |ui| {
        segmented(
            ui,
            &mut car_type,
            &CarType::ALL,
            CarType::label,
            CarType::label,
        );
    });
    editor.set_car_type(sim, car_type);
    let other = sim.layout().driven != id;
    let label = if other {
        "Drive this car"
    } else {
        "This is the driven car"
    };
    let drive = IconButton::new(Icon::Car, label)
        .boxed()
        .min_width(ui.available_width());
    if ui.add_enabled(other, drive).clicked() {
        editor.drive(sim);
    }
}

/// The short names of the launch directions, which fit a narrow panel.
fn short_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Forward => "Fwd",
        Direction::Right => "Right",
        Direction::Back => "Back",
        Direction::Left => "Left",
    }
}

/// Speed, direction and spin the car is thrown with.
fn launch(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim) {
    let theme = theme::of(ui.ctx());
    field(ui, "Speed, km/h", "Launch speed", |ui| {
        let mut speed = editor.launch(sim).speed_kmh;
        let range = 0..=MAX_SPEED_KMH;
        number_style(ui);
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        let widget = DragValue::new(&mut speed).range(range).speed(1.0);
        if ui.add_sized(size, widget).changed() {
            editor.set_speed_kmh(sim, speed);
        }
    });
    field(ui, "Direction", "Launch direction", |ui| {
        let mut direction = editor.launch(sim).direction;
        segmented(
            ui,
            &mut direction,
            &Direction::ALL,
            short_name,
            Direction::name,
        );
        editor.set_direction(sim, direction);
    });
    field(ui, "Spin, °/s", "Launch spin, degrees per second", |ui| {
        // Pitch, roll and yaw, as in `launch::Spin`.
        let mut spin = editor.launch(sim).spin_dps;
        let hints = [
            "Spin pitch, °/s: launch spin about the car's side axis; + raises the nose",
            "Spin roll, °/s: launch spin about the car's length; + rolls to the right",
            "Spin yaw, °/s: launch spin about the car's vertical; + turns to the left",
        ];
        let tags = [("P", hints[0]), ("R", hints[1]), ("Y", hints[2])].map(|(letter, hint)| Tag {
            letter,
            color: theme.dim,
            hint,
        });
        let mut changed = false;
        triple(ui, tags, |ui, i, size| {
            let range = -MAX_SPIN_DPS..=MAX_SPIN_DPS;
            let widget = DragValue::new(&mut spin[i]).range(range).speed(5.0);
            changed |= ui.add_sized(size, widget).on_hover_text(hints[i]).changed();
        });
        if changed {
            editor.set_spin_dps(sim, spin);
        }
    });
}

/// Azimuth and elevation of the sun.
fn sun_controls(ui: &mut Ui, sun: &mut Sun) {
    let (azimuth, elevation) = sun.angles();
    // As in `number`: rounded first, applied only when changed.
    let round = |angle: f32| (f64::from(angle) * 10.0).round() / 10.0;
    let (mut new_azimuth, mut new_elevation) = (round(azimuth), round(elevation));
    let mut turned = false;
    field(ui, "Azimuth", "Azimuth, degrees", |ui| {
        turned = slider(ui, &mut new_azimuth, 0.0..=360.0);
    });
    let mut raised = false;
    field(ui, "Elevation", "Elevation, degrees", |ui| {
        let limits = f64::from(sun::MIN_ELEVATION)..=f64::from(sun::MAX_ELEVATION);
        raised = slider(ui, &mut new_elevation, limits);
    });
    if turned || raised {
        sun.set_angles(
            if turned { new_azimuth as f32 } else { azimuth },
            if raised {
                new_elevation as f32
            } else {
                elevation
            },
        );
    }
    let reset = IconButton::new(Icon::Reset, "Reset sun")
        .boxed()
        .min_width(ui.available_width());
    if ui.add(reset).clicked() {
        sun.reset();
    }
}

/// A slider with its value, filling the width. Returns whether the user changed it.
fn slider(ui: &mut Ui, value: &mut f64, range: RangeInclusive<f64>) -> bool {
    // Room for the number beside the rail.
    ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(40.0);
    ui.add(Slider::new(value, range).fixed_decimals(1))
        .changed()
}

/// What the last reading of each car type's data file gave.
fn car_data_lines(ui: &mut Ui, files: &CarFiles) {
    let theme = theme::of(ui.ctx());
    for car_type in CarType::ALL {
        let status = files.status(car_type);
        let color = if status.error { theme.error } else { theme.dim };
        ui.colored_label(color, status.text.as_str());
    }
}
