//! The inspector: the fields of the selected object, as its kind describes them, or else the
//! light and what became of the data files.

use std::ops::RangeInclusive;

use egui::{Align, ComboBox, DragValue, Layout, Sense, Slider, TextEdit, TextStyle, Ui, vec2};
use glam::Vec3;

use super::icons::{self, Icon};
use super::theme::{self, ROW_HEIGHT};
use super::widgets::{IconButton, Tag, field, number_style, section, segmented, single, triple};
use super::{Actions, DataReport};
use crate::base::Pose;
use crate::editor::{self, EditScene, Editor, ObjectView};
use crate::environment::{self, Colour, FOG_END, FOG_MIN_DEPTH, FOG_START, STRENGTH};
use crate::model_object;
use crate::object::{Property, PropertyKind, Turns, Value};
use crate::placement;
use crate::sun::{self, Sun};
use crate::world::ObjectId;
use crate::zone::{HALF_EXTENTS, MAX_NAME_CHARS};

/// Everything below the panel's title.
pub(super) fn show<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    sun: &mut Sun,
    data: DataReport<'_>,
    actions: &mut Actions,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let selected = editor.selected();
    // A name typed for a zone that the fields no longer show is given to it all the same.
    let alone = selected.filter(|_| editor.selection().len() == 1);
    if let Some((id, name)) = pending_name(ui).filter(|&(id, _)| Some(id) != alone) {
        ui.data_mut(|data| data.remove::<Typed>(typed_id()));
        editor.rename_zone(scene, id, name.trim());
    }
    let Some(id) = selected.filter(|&id| editor::view(scene, id).is_some()) else {
        title(ui, Icon::Sun, "Environment", |_| {});
        let mut new = *sun;
        environment_sections(ui, &mut new);
        editor.set_sun(scene, sun, new);
        if !data.lines.is_empty() {
            spaced(ui, data.title, |ui| data_lines(ui, data));
        }
        return;
    };
    let several = editor.selection().len();
    if several > 1 {
        ui.push_id(("set", id, several), |ui| {
            selection(ui, editor, scene, actions);
        });
        return;
    }
    // Widget identities depend on the object, so that text typed for one object is never
    // applied to another.
    ui.push_id(id, |ui| {
        let Some(object) = editor::view(scene, id) else {
            return;
        };
        let (pose, turns, sections) = (object.pose, object.turns, object.sections);
        if header(ui, editor, scene, &object, actions) {
            editor.delete(scene);
            return;
        }
        if let Some(path) = scene.model_path(id) {
            spaced(ui, "File", |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.add(egui::Label::new(path).truncate());
                });
            });
        }
        if scene.world().passive.zones.get(id).is_some() {
            spaced(ui, "Zone", |ui| zone_fields(ui, editor, scene, id));
        }
        spaced(ui, "Transform", |ui| {
            transform(ui, editor, scene, pose, turns);
        });
        for section in sections {
            spaced(ui, section.title, |ui| {
                for property in section.properties {
                    property_field(ui, editor, scene, id, property);
                }
                if section.title == model_object::TITLE {
                    animation_field(ui, editor, scene, id);
                }
            });
        }
    });
}

/// The clip that the level loops on a model, chosen from those of its file; nothing for a
/// model without any.
fn animation_field<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, scene: &mut S, id: ObjectId) {
    let Some(clips) = scene.clips(id) else {
        return;
    };
    let current = clips.current.as_deref();
    let shown = match current {
        None => "None".to_string(),
        Some(clip) if clips.names.iter().any(|name| name == clip) => clip.to_string(),
        Some(clip) => format!("{clip} (not in the file)"),
    };
    let mut chosen: Option<Option<&str>> = None;
    let hint = "The clip it loops from the start of the level";
    field(ui, "Animation", hint, |ui| {
        ComboBox::from_id_salt("editor animation")
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), "None").clicked() {
                    chosen = Some(None);
                }
                for name in &clips.names {
                    let is_current = current == Some(name);
                    if ui.selectable_label(is_current, name).clicked() {
                        chosen = Some(Some(name));
                    }
                }
            });
    });
    if let Some(clip) = chosen.filter(|&clip| clip != current) {
        editor.choose_animation(scene, id, clip);
    }
}

/// A zone's name as it is typed, before it is given.
type Typed = (ObjectId, String);

fn typed_id() -> egui::Id {
    egui::Id::unique("editor zone name")
}

fn pending_name(ui: &Ui) -> Option<Typed> {
    ui.data(|data| data.get_temp(typed_id()))
}

/// The name and size of a zone. The name is given on Enter or on leaving the field, Esc
/// drops it; one that is no name, or is taken, leaves the old one.
fn zone_fields<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, scene: &mut S, id: ObjectId) {
    let Some(zone) = scene.world().passive.zones.get(id) else {
        return;
    };
    let [_, half] = zone.bounds();
    let pending = pending_name(ui).filter(|&(of, _)| of == id);
    let mut name = pending.map_or_else(|| zone.name.clone(), |(_, name)| name);
    let mut left = false;
    let mut changed = false;
    field(ui, "Name", "What a game finds the zone by", |ui| {
        let text = TextEdit::singleline(&mut name)
            .char_limit(MAX_NAME_CHARS)
            .desired_width(f32::INFINITY);
        let response = ui.add(text);
        changed = response.changed();
        left = response.lost_focus();
    });
    if left {
        ui.data_mut(|data| data.remove::<Typed>(typed_id()));
        if !ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            editor.rename_zone(scene, id, name.trim());
        }
    } else if changed {
        ui.data_mut(|data| data.insert_temp(typed_id(), (id, name)));
    }
    let theme = theme::of(ui.ctx());
    field(ui, "Size", "Size along its own axes, m", |ui| {
        let tags = [
            ("X", theme.axis_x),
            ("Y", theme.axis_y),
            ("Z", theme.axis_z),
        ];
        let tags = tags.map(|(letter, color)| Tag {
            letter,
            color,
            hint: "Size, m",
        });
        let size = half * 2.0;
        let range = f64::from(*HALF_EXTENTS.start()) * 2.0..=f64::from(*HALF_EXTENTS.end()) * 2.0;
        let mut new = [None; 3];
        triple(ui, tags, |ui, i, room| {
            new[i] = number(ui, room, size[i], range.clone(), 0.05);
        });
        if new.iter().any(Option::is_some) {
            let typed = Vec3::from_array(std::array::from_fn(|i| new[i].unwrap_or(size[i])));
            editor.set_zone_size(scene, id, typed);
        }
    });
}

/// What several selected objects share: their common centre, and the properties that all
/// of them have, shown as "mixed" where they differ. Editing one changes all.
fn selection<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    actions: &mut Actions,
) {
    let Some(last) = editor.selected().and_then(|id| editor::view(scene, id)) else {
        return;
    };
    let (sections, icon) = (last.sections, last.group.icon);
    let name = format!("{} objects", editor.selection().len());
    let deletable = editor.can_delete(scene);
    let why = editor.delete_refusal(scene).unwrap_or_default();
    let mut delete = false;
    title(ui, Icon::Marks(icon), &name, |ui| {
        let button = ui.add_enabled(deletable, IconButton::new(Icon::Trash, ""));
        delete = button
            .on_hover_text("Delete (Del)")
            .on_disabled_hover_text(why)
            .clicked();
        let button = ui.add(IconButton::new(Icon::Focus, ""));
        actions.focus |= button.on_hover_text("Focus (C)").clicked();
    });
    if delete {
        editor.delete(scene);
        return;
    }
    let Some(centre) = editor.selection_centre(scene) else {
        return;
    };
    spaced(ui, "Transform", |ui| {
        position(ui, editor, scene, centre, "Centre");
        ui.label("Turn them with the rotate tool (3) or the arrow keys.");
    });
    for section in sections {
        let mut properties = section.properties.iter();
        if !properties.any(|property| is_shared(editor, scene, property)) {
            continue;
        }
        spaced(ui, section.title, |ui| {
            for property in section.properties {
                if is_shared(editor, scene, property) {
                    shared_field(ui, editor, scene, property);
                }
            }
        });
    }
}

/// Whether every selected object has a property like this one. What only one object can
/// have is not shared.
fn is_shared<S: EditScene>(editor: &Editor<S>, scene: &S, property: &Property) -> bool {
    if matches!(property.kind, PropertyKind::OnlyOne { .. }) {
        return false;
    }
    let mut selected = editor.selection().iter();
    selected.all(|&id| {
        let sections = editor::view(scene, id).map_or(&[][..], |object| object.sections);
        let mut all = sections.iter().flat_map(|section| section.properties);
        all.any(|other| {
            other.name == property.name
                && std::mem::discriminant(&other.kind) == std::mem::discriminant(&property.kind)
        })
    })
}

/// The control of one property of several objects.
fn shared_field<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    property: &'static Property,
) {
    let Property {
        name, label, hint, ..
    } = *property;
    let Some(value) = editor.selected().and_then(|id| scene.value(id, name)) else {
        return;
    };
    let same = |part: &dyn Fn(Value) -> bool| {
        let mut selected = editor.selection().iter();
        selected.all(|&id| scene.value(id, name).is_some_and(part))
    };
    match (&property.kind, value) {
        (PropertyKind::Choice(options), Value::Choice(chosen)) => {
            // No option is marked where they differ.
            let chosen = if same(&|other| other == value) {
                chosen
            } else {
                usize::MAX
            };
            let mut new = chosen;
            field(ui, label, hint, |ui| segmented(ui, &mut new, options));
            if new != chosen {
                editor.choose_selected(scene, name, Value::Choice(new));
            }
        }
        (PropertyKind::Integer { least, most, drag }, Value::Integer(mut number)) => {
            let mixed = !same(&|other| other == value);
            field(ui, label, hint, |ui| {
                number_style(ui);
                let size = vec2(ui.available_width(), ROW_HEIGHT);
                let widget = DragValue::new(&mut number)
                    .range(*least..=*most)
                    .speed(*drag);
                if ui.add_sized(size, shown_as_mixed(widget, mixed)).changed() {
                    editor.set_value_selected(scene, name, Value::Integer(number));
                }
            });
        }
        (
            PropertyKind::Integers {
                least,
                most,
                drag,
                parts,
            },
            Value::Integers(mut numbers),
        ) => {
            let mixed: [bool; 3] = std::array::from_fn(|i| {
                !same(&|other| matches!(other, Value::Integers(n) if n[i] == numbers[i]))
            });
            let color = theme::of(ui.ctx()).dim;
            field(ui, label, hint, |ui| {
                let tags = parts.each_ref().map(|part| Tag {
                    letter: part.letter,
                    color,
                    hint: part.hint,
                });
                let mut changed = None;
                triple(ui, tags, |ui, i, size| {
                    let widget = DragValue::new(&mut numbers[i])
                        .range(*least..=*most)
                        .speed(*drag);
                    let response = ui.add_sized(size, shown_as_mixed(widget, mixed[i]));
                    if response.on_hover_text(parts[i].hint).changed() {
                        changed = Some(i);
                    }
                });
                if let Some(i) = changed {
                    editor.set_part_selected(scene, name, i, numbers[i]);
                }
            });
        }
        _ => {}
    }
}

fn shown_as_mixed(widget: DragValue<'_>, mixed: bool) -> DragValue<'_> {
    if mixed {
        widget.custom_formatter(|_, _| "mixed".to_owned())
    } else {
        widget
    }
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

/// The title of an object with Focus and Delete. Returns whether it is to be deleted.
fn header<S: EditScene>(
    ui: &mut Ui,
    editor: &Editor<S>,
    scene: &S,
    object: &ObjectView,
    actions: &mut Actions,
) -> bool {
    let deletable = editor.can_delete(scene);
    let mut delete = false;
    let icon = Icon::Marks(object.group.icon);
    title(ui, icon, &object.name.to_string(), |ui| {
        let button = ui.add_enabled(deletable, IconButton::new(Icon::Trash, ""));
        delete = button
            .on_hover_text("Delete (Del)")
            .on_disabled_hover_text(object.group.needed)
            .clicked();
        let button = ui.add(IconButton::new(Icon::Focus, ""));
        actions.focus |= button.on_hover_text("Focus (C)").clicked();
    });
    delete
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

/// Position, and the rotation or the yaw alone.
fn transform<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    pose: Pose,
    turns: Turns,
) {
    position(ui, editor, scene, pose.position, "Position");
    // As it is now: a new position does not turn it.
    let angles = placement::euler_degrees(pose.rotation);
    match turns {
        Turns::Free => rotation(ui, editor, scene, angles),
        Turns::Yaw => yaw(ui, editor, scene, angles),
    }
}

/// The three fields of a position: of an object, or the centre of several.
fn position<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    position: Vec3,
    label: &'static str,
) {
    let theme = theme::of(ui.ctx());
    field(ui, label, "Position, m", |ui| {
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
            editor.set_position(scene, edited);
        }
    });
}

/// The field of an object that turns about the vertical only.
fn yaw<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, scene: &mut S, angles: [f32; 3]) {
    let theme = theme::of(ui.ctx());
    let [yaw, pitch, roll] = angles;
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
            editor.set_angles(scene, [new, pitch, roll]);
        }
    });
}

fn rotation<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, scene: &mut S, angles: [f32; 3]) {
    let theme = theme::of(ui.ctx());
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
            editor.set_angles(scene, edited);
        }
    });
}

/// The control of one property, by its description. A choice is an undo step of its own; a
/// number that is dragged or typed ends its step as the other fields do.
fn property_field<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    id: ObjectId,
    property: &'static Property,
) {
    let Some(value) = scene.value(id, property.name) else {
        return;
    };
    let Property {
        name, label, hint, ..
    } = *property;
    match (&property.kind, value) {
        (PropertyKind::Choice(options), Value::Choice(chosen)) => {
            let mut new = chosen;
            field(ui, label, hint, |ui| segmented(ui, &mut new, options));
            if new != chosen {
                editor.choose(scene, id, name, Value::Choice(new));
            }
        }
        (PropertyKind::Integer { least, most, drag }, Value::Integer(mut number)) => {
            field(ui, label, hint, |ui| {
                number_style(ui);
                let size = vec2(ui.available_width(), ROW_HEIGHT);
                let widget = DragValue::new(&mut number)
                    .range(*least..=*most)
                    .speed(*drag);
                if ui.add_sized(size, widget).changed() {
                    editor.set_value(scene, id, name, Value::Integer(number));
                }
            });
        }
        (
            PropertyKind::Integers {
                least,
                most,
                drag,
                parts,
            },
            Value::Integers(mut numbers),
        ) => {
            let color = theme::of(ui.ctx()).dim;
            field(ui, label, hint, |ui| {
                let tags = parts.each_ref().map(|part| Tag {
                    letter: part.letter,
                    color,
                    hint: part.hint,
                });
                let mut changed = false;
                triple(ui, tags, |ui, i, size| {
                    let widget = DragValue::new(&mut numbers[i])
                        .range(*least..=*most)
                        .speed(*drag);
                    let response = ui.add_sized(size, widget);
                    changed |= response.on_hover_text(parts[i].hint).changed();
                });
                if changed {
                    editor.set_value(scene, id, name, Value::Integers(numbers));
                }
            });
        }
        (PropertyKind::OnlyOne { take, taken, .. }, Value::Flag(has)) => {
            let Some(icon) = scene.object(id).map(|object| object.group.icon) else {
                return;
            };
            let button = IconButton::new(Icon::Marks(icon), if has { taken } else { take })
                .boxed()
                .min_width(ui.available_width());
            if ui.add_enabled(!has, button).clicked() {
                editor.choose(scene, id, name, Value::Flag(true));
            }
        }
        // A scene that gives a value of another type: there is nothing sensible to show.
        _ => {}
    }
}

/// The sun, the sky, the light from all around and fog of the level.
fn environment_sections(ui: &mut Ui, sun: &mut Sun) {
    let colours = environment::default_colours(sun.direction());
    spaced(ui, "Light", |ui| {
        sun_controls(ui, sun);
        let env = &mut sun.environment;
        optional_colour(
            ui,
            "Colour",
            "Colour of the sunlight",
            &mut env.sun_colour,
            colours.sun,
        );
        strength(ui, "Strength of the sunlight", &mut env.sun_strength);
    });
    spaced(ui, "Sky", |ui| {
        let env = &mut sun.environment;
        optional_colour(
            ui,
            "Zenith",
            "The sky straight up",
            &mut env.zenith,
            colours.zenith,
        );
        optional_colour(
            ui,
            "Horizon",
            "The sky at the horizon, into which the far ground fades",
            &mut env.horizon,
            colours.horizon,
        );
    });
    spaced(ui, "Ambient", |ui| {
        let env = &mut sun.environment;
        colour(
            ui,
            "Colour",
            "Tint of the light from all around",
            &mut env.ambient_colour,
        );
        strength(
            ui,
            "Strength of the light from all around",
            &mut env.ambient_strength,
        );
    });
    spaced(ui, "Fog", |ui| fog_controls(ui, sun, colours.horizon));
    let reset = IconButton::new(Icon::Reset, "Reset to defaults")
        .boxed()
        .min_width(ui.available_width());
    if ui.add(reset).clicked() {
        sun.reset();
    }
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
}

/// A colour with a picker.
fn colour(ui: &mut Ui, label: &str, hint: &str, value: &mut Colour) {
    field(ui, label, hint, |ui| {
        let mut picked = *value;
        if ui.color_edit_button_rgb(&mut picked).changed() {
            *value = picked.map(|part| part.clamp(0.0, 1.0));
        }
    });
}

/// A colour that is `default` until one is picked.
fn optional_colour(
    ui: &mut Ui,
    label: &str,
    hint: &str,
    value: &mut Option<Colour>,
    default: Colour,
) {
    let mut shown = value.unwrap_or(default);
    let before = shown;
    colour(ui, label, hint, &mut shown);
    if shown != before {
        *value = Some(shown);
    }
}

/// A factor of the default strength.
fn strength(ui: &mut Ui, hint: &str, value: &mut f32) {
    field(ui, "Strength", hint, |ui| {
        let mut new = f64::from(*value);
        let limits = f64::from(*STRENGTH.start())..=f64::from(*STRENGTH.end());
        if slider(ui, &mut new, limits) {
            *value = new as f32;
        }
    });
}

fn fog_controls(ui: &mut Ui, sun: &mut Sun, horizon: Colour) {
    let fog = &mut sun.environment.fog;
    ui.checkbox(&mut fog.on, "Fog on");
    // Without a colour of its own it has that of the horizon.
    let horizon = sun.environment.horizon.unwrap_or(horizon);
    let fog = &mut sun.environment.fog;
    ui.add_enabled_ui(fog.on, |ui| {
        optional_colour(ui, "Colour", "Colour of the fog", &mut fog.colour, horizon);
        if distance(
            ui,
            "Start",
            "Where the fog begins, m",
            &mut fog.start,
            FOG_START,
        ) {
            fog.end = fog.end.max(fog.start + FOG_MIN_DEPTH);
        }
        if distance(
            ui,
            "End",
            "Where the fog hides everything, m",
            &mut fog.end,
            FOG_END,
        ) {
            fog.start = fog.start.min(fog.end - FOG_MIN_DEPTH);
        }
    });
}

/// A distance in metres. Returns whether the user changed it.
fn distance(
    ui: &mut Ui,
    label: &str,
    hint: &str,
    value: &mut f32,
    limits: RangeInclusive<f32>,
) -> bool {
    let mut changed = false;
    field(ui, label, hint, |ui| {
        number_style(ui);
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        let widget = DragValue::new(value).range(limits).speed(1.0);
        changed = ui.add_sized(size, widget).changed();
    });
    changed
}

/// A slider with its value, filling the width. Returns whether the user changed it.
fn slider(ui: &mut Ui, value: &mut f64, range: RangeInclusive<f64>) -> bool {
    // Room for the number beside the rail.
    ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(40.0);
    ui.add(Slider::new(value, range).fixed_decimals(1))
        .changed()
}

/// What the last reading of each data file gave.
fn data_lines(ui: &mut Ui, data: DataReport<'_>) {
    let theme = theme::of(ui.ctx());
    for line in data.lines {
        let color = if line.error { theme.error } else { theme.dim };
        ui.colored_label(color, line.text.as_str());
    }
}
