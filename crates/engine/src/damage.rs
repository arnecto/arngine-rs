//! Zone-based permanent deformation (spec section 3.12, step 3): how stiff each zone is,
//! and how a dent moves points. Pure geometry and numbers; `car` feeds it with contact
//! impulses. The tunable damage values are data (`car_params`); the shape of the folds is
//! here. Car frame: +x forward, +y up, +z right.

use glam::{Mat3, Quat, Vec3};

use crate::car::CAR_REST_HEIGHT;
use crate::car_body::Section;
use crate::car_params::{DriveDamageParams, ZoneParams, ZoneSet};
use crate::lattice::{Lattice, WheelBend};
use crate::vehicle::WheelDamage;
use crate::vehicle::{FRONT_AXLE_X, REAR_AXLE_X, WHEEL_RADIUS, WHEEL_WIDTH, WHEEL_Z};

/// The box that never deforms, as minimum and maximum corner.
pub const CORE_MIN: Vec3 = Vec3::new(-0.9, -0.2, -0.55);
pub const CORE_MAX: Vec3 = Vec3::new(0.9, 0.25, 0.55);

/// Sideways crumpling of a dented point, relative to how far it was pushed in: regular
/// folds across the impact direction and a smaller irregular part. Both are slight; the
/// visible folds are the crease lines of `crease`.
const FOLD: f32 = 0.015;
const FOLD_LENGTH: f32 = 0.55;
const WRINKLE: f32 = 0.005;
/// Size of the irregularities (m). The wrinkles vary smoothly in between, so that points a
/// few millimetres apart do not cross each other on a finely divided body.
const WRINKLE_CELL: f32 = 0.15;

/// How far beside an obstacle the metal is still drawn along with it (m), and the share of
/// the dent that is left farther out: what is beside a pillar is bent less than what is in
/// front of it, so the body wraps round the obstacle.
const WRAP_RADIUS: f32 = 0.28;
const WRAP_REST: f32 = 0.2;
/// Where the obstacle's face recedes from the foremost place of the contact (the flanks of
/// an edge), the push is weaker in proportion, down to `WRAP_REST` at this recess (m).
const WRAP_RECESS: f32 = 0.6;
/// Room left between the body and the obstacle it is pushed out of (m).
const IMPRINT_MARGIN: f32 = 0.005;

/// The buckling of a hood shortened from the front: it rises into a tent with a crease
/// across it. The share of the height that would keep its length, the most it rises (m),
/// and the shortening below which it stays flat (m).
const BUCKLE_SHARE: f32 = 0.65;
const BUCKLE_MAX: f32 = 0.3;
const BUCKLE_SLACK: f32 = 0.03;
/// Where the crease lies along the sedan (m): a shallow V, at these places on the centre
/// line and `CREASE_HALF_WIDTH` beside it. The body is cut there (`crease`), so that the
/// crease is a clean edge.
pub const CREASE_MIDDLE_X: f32 = 1.5;
pub const CREASE_SIDE_X: f32 = 1.4;
pub const CREASE_HALF_WIDTH: f32 = 0.75;
/// Width of the strips across the hood in which its front and rear edge are looked for (m).
const EDGE_STRIP: f32 = 0.04;

/// The hood of one car as a sheet that buckles. It keeps the undamaged outline; the
/// height follows from how far the dents have brought its front edge towards its rear
/// edge, so it does not depend on the order of the hits and the rear edge never lifts.
pub struct HoodFold {
    /// Each point of the hood, its place from the rear edge (0) to the front edge (1) and
    /// the share of the crease's height it rises by.
    points: Vec<(usize, f32, f32)>,
    /// Mean length from the rear edge to the front edge.
    length: f32,
}

impl HoodFold {
    /// `members` are the points of the hood alone, `rest` the undamaged positions.
    pub fn new(members: &[usize], rest: &[Vec3]) -> Self {
        let mut length = 0.0;
        let points = members
            .iter()
            .map(|&i| {
                let (rear, front) = members
                    .iter()
                    .map(|&j| rest[j])
                    .filter(|p| (p.z - rest[i].z).abs() < EDGE_STRIP)
                    .fold((f32::MAX, f32::MIN), |(low, high), p| {
                        (low.min(p.x), high.max(p.x))
                    });
                length += front - rear;
                let along = (rest[i].x - rear) / (front - rear).max(EDGE_STRIP);
                let aside = (rest[i].z.abs() / CREASE_HALF_WIDTH).min(1.0);
                let crease = CREASE_MIDDLE_X + (CREASE_SIDE_X - CREASE_MIDDLE_X) * aside;
                let tent = if rest[i].x < crease {
                    (rest[i].x - rear) / (crease - rear).max(EDGE_STRIP)
                } else {
                    (front - rest[i].x) / (front - crease).max(EDGE_STRIP)
                };
                (i, along.clamp(0.0, 1.0), tent.clamp(0.0, 1.0))
            })
            .collect();
        Self {
            points,
            length: length / members.len().max(1) as f32,
        }
    }

    /// How high the crease stands for the hood dented into `dented`.
    pub fn height(&self, dented: &[Vec3], rest: &[Vec3]) -> f32 {
        // Mean movement towards the rear of the points near one edge.
        let moved = |wanted: fn(f32) -> bool| {
            let (sum, count) = self
                .points
                .iter()
                .filter(|&&(_, along, _)| wanted(along))
                .fold((0.0, 0_u32), |(sum, count), &(i, ..)| {
                    (sum + rest[i].x - dented[i].x, count + 1)
                });
            sum / count.max(1) as f32
        };
        let shortening = moved(|a| a > 0.9) - moved(|a| a < 0.1) - BUCKLE_SLACK;
        let shortening = shortening.clamp(0.0, self.length);
        // Two straight halves of the old length over the shortened one.
        let half = 0.5 * self.length;
        let short = 0.5 * (self.length - shortening);
        let rise = (half * half - short * short).max(0.0).sqrt();
        (BUCKLE_SHARE * rise).min(BUCKLE_MAX)
    }

    /// Raises the hood in `points` (a copy of the dented body) to a crease of `height`.
    pub fn raise(&self, height: f32, points: &mut [Vec3]) {
        if height <= 0.0 {
            return;
        }
        for &(i, _, tent) in &self.points {
            points[i].y += height * tent;
        }
    }
}

/// The name and values of the zone that takes a hit on a part of `section` pushing along `direction` (car frame,
/// from the car into the obstacle), and the depth it can still give. `used` is the depth
/// the part has already given in that direction.
pub fn zone_for(
    zones: &ZoneSet,
    section: Section,
    direction: Vec3,
    used: f32,
) -> (&'static str, ZoneParams, f32) {
    let along_car = direction.x.abs() >= direction.y.abs().max(direction.z.abs());
    let end = matches!(
        (section, direction.x > 0.0),
        (Section::Front, true) | (Section::Rear, false)
    );
    let ZoneSet {
        crumple,
        panel,
        core,
        ..
    } = *zones;
    if !along_car {
        ("panel", panel, (panel.max_depth_m - used).max(0.0))
    } else if end && used < crumple.max_depth_m {
        ("crumple", crumple, crumple.max_depth_m - used)
    } else {
        let limit = if end { crumple.max_depth_m } else { 0.0 } + core.max_depth_m;
        ("core", core, (limit - used).max(0.0))
    }
}

/// How far the core box reaches along `direction`.
fn core_support(direction: Vec3) -> f32 {
    (direction * CORE_MIN)
        .max(direction * CORE_MAX)
        .element_sum()
}

/// The box of an obstacle as it stands against the car, in the car frame.
#[derive(Clone, Copy, Debug)]
pub struct ObstacleShape {
    centre: Vec3,
    /// From the car frame to the box's own.
    into_box: Mat3,
    half: Vec3,
    /// Set by `aim`, to save work per point: the push direction in the box's frame, one
    /// over its components (0 where the direction runs along that side of the box) and
    /// the position of the box's centre along it.
    along: Vec3,
    per_along: Vec3,
    centre_along: f32,
}

impl ObstacleShape {
    /// A box with its centre and rotation given in the car frame.
    pub fn new(centre: Vec3, rotation: Quat, half_extents: Vec3) -> Self {
        Self {
            centre,
            into_box: Mat3::from_quat(rotation).transpose(),
            half: half_extents,
            along: Vec3::ZERO,
            per_along: Vec3::ZERO,
            centre_along: 0.0,
        }
    }

    /// The stretch of the car frame's unit vector `axis` that the box covers.
    pub(crate) fn span(&self, axis: Vec3) -> (f32, f32) {
        let middle = self.centre.dot(axis);
        let reach = (self.into_box * axis).abs().dot(self.half);
        (middle - reach, middle + reach)
    }

    /// Prepares `facing` for pushes along the unit vector `direction`.
    fn aim(&mut self, direction: Vec3) {
        self.along = self.into_box * direction;
        self.per_along = Vec3::from_array(
            self.along
                .to_array()
                .map(|v| if v.abs() > 1e-6 { v.recip() } else { 0.0 }),
        );
        self.centre_along = self.centre.dot(direction);
    }

    /// How far `p` lies outside the box (0 inside it).
    pub(crate) fn distance(&self, p: Vec3) -> f32 {
        let local = self.into_box * (p - self.centre);
        (local.abs() - self.half).max(Vec3::ZERO).length()
    }

    /// How far the line through `p` along the aimed direction passes beside the box (0 if
    /// it goes through it), and the unit vector across that direction from the line
    /// towards the box (zero if it goes through it). Car frame.
    fn toward(&self, p: Vec3) -> (f32, Vec3) {
        let along = self.along;
        let offset = self.into_box * (p - self.centre);
        let local = offset - along * offset.dot(along);
        let apart = local.clamp(-self.half, self.half) - local;
        let across = apart - along * apart.dot(along);
        let beside = across.length();
        if beside <= 0.0 {
            return (0.0, Vec3::ZERO);
        }
        (beside, self.into_box.transpose() * (across / beside))
    }

    fn contains(&self, p: Vec3) -> bool {
        let local = self.into_box * (p - self.centre);
        local.abs().cmplt(self.half).all()
    }

    /// How the box lies to the line through `p` along the aimed direction: the distance of
    /// the line beside the box (0 if it goes through it), and the position along the
    /// direction of the side of the box facing against it, on that line or, beside the box,
    /// next to it.
    fn facing(&self, p: Vec3) -> (f32, f32) {
        self.facing_with(p, false)
    }

    /// `facing`, where `drawn` leaves out of the search for the side facing against the
    /// direction the sides that the line passes beside: for a line beside the box and a
    /// direction tilted a little towards it, the plain search finds that the line enters
    /// the box through its side, level with its middle, and so puts the surface beside the
    /// box deeper than in front of it, by a jump at the outline.
    fn facing_with(&self, p: Vec3, drawn: bool) -> (f32, f32) {
        let along = self.along;
        // The point of the line level with the box's centre, where the box is widest.
        let offset = self.into_box * (p - self.centre);
        let local = offset - along * offset.dot(along);
        let nearest = local.clamp(-self.half, self.half);
        let apart = nearest - local;
        let beside = (apart - along * apart.dot(along)).length();
        // From that point back against the direction to where the box ends.
        let mut back = f32::MAX;
        for axis in 0..3 {
            let per = self.per_along[axis];
            if per != 0.0 && !(drawn && local[axis].abs() > self.half[axis]) {
                let side = -self.half[axis].copysign(per);
                back = back.min((nearest[axis] - side) * per);
            }
        }
        (
            beside,
            self.centre_along + nearest.dot(along) - back.max(0.0),
        )
    }
}

/// 1 up to the obstacle's outline, falling smoothly to 0 `WRAP_RADIUS` beside it.
fn wrap_weight(beside: f32) -> f32 {
    let t = (1.0 - beside / WRAP_RADIUS).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One step's worth of crushing by one obstacle.
#[derive(Clone, Copy, Debug)]
pub struct Dent {
    /// Unit vector from the car into the obstacle; points are pushed against it.
    direction: Vec3,
    tangents: [Vec3; 2],
    /// Bounds of the contact area along the tangents.
    low: [f32; 2],
    high: [f32; 2],
    /// Position of the contact along `direction`.
    face: f32,
    depth: f32,
    radius: f32,
    /// The obstacle whose shape the visible body takes; the ground gives none.
    obstacle: Option<ObstacleShape>,
    /// Position of the obstacle's face along `direction` at the middle of the contacts.
    obstacle_face: f32,
}

impl Dent {
    /// `contacts` are the contact points on the car, in its frame; `direction` is a unit
    /// vector.
    pub fn new(direction: Vec3, contacts: &[Vec3], depth: f32, radius: f32) -> Self {
        let (first, second) = direction.any_orthonormal_pair();
        // Prefer tangents along the car's axes, so the contact area is a tight box.
        let tangents = if direction.x.abs() > 0.7 {
            let z = direction.cross(Vec3::Y).normalize_or(second);
            [z.cross(direction), z]
        } else {
            let x = (Vec3::X - direction * direction.x).normalize_or(first);
            [x, direction.cross(x)]
        };
        let mut dent = Self {
            direction,
            tangents,
            low: [f32::MAX; 2],
            high: [f32::MIN; 2],
            face: f32::MIN,
            depth,
            radius,
            obstacle: None,
            obstacle_face: 0.0,
        };
        for &point in contacts {
            for (axis, tangent) in tangents.iter().enumerate() {
                let value = point.dot(*tangent);
                dent.low[axis] = dent.low[axis].min(value);
                dent.high[axis] = dent.high[axis].max(value);
            }
            dent.face = dent.face.max(point.dot(direction));
        }
        dent
    }

    /// The same dent for the visible body shaped by the obstacle that made it. The
    /// collision hulls and the wheel mountings do not take the shape.
    pub fn against(mut self, mut obstacle: ObstacleShape) -> Self {
        obstacle.aim(self.direction);
        let [a, b] = self.tangents;
        let middle = a * (0.5 * (self.low[0] + self.high[0]))
            + b * (0.5 * (self.low[1] + self.high[1]))
            + self.direction * self.face;
        self.obstacle_face = obstacle.facing(middle).1;
        self.obstacle = Some(obstacle);
        self
    }

    /// How far a point at `p` is pushed in. The material between the core and the contact
    /// is compressed evenly, so points keep their order and never turn inside out; the
    /// core does not move.
    fn amount(&self, p: Vec3) -> f32 {
        let core = core_support(self.direction);
        let behind = p.dot(self.direction) - core;
        if behind <= 0.0 {
            return 0.0;
        }
        let length = (self.face - core).max(self.depth / 0.9);
        let along = (behind / length).min(1.0);
        let mut outside = 0.0;
        for (axis, tangent) in self.tangents.iter().enumerate() {
            let value = p.dot(*tangent);
            let gap = (self.low[axis] - value)
                .max(value - self.high[axis])
                .max(0.0);
            outside += gap * gap;
        }
        let t = (1.0 - outside.sqrt() / self.radius).clamp(0.0, 1.0);
        let falloff = t * t * (3.0 - 2.0 * t);
        (self.depth * along * falloff).min(behind * 0.95)
    }

    /// New position of a collision hull point.
    pub fn push(&self, p: Vec3) -> Vec3 {
        p - self.direction * self.amount(p)
    }

    /// New position of a visible point: pushed in and crumpled a little. `rest` (the
    /// undamaged position) selects the wrinkle, so it is the same every time. Beside the
    /// obstacle, and where its face recedes, the push is weaker.
    pub fn crumple(&self, p: Vec3, rest: Vec3) -> Vec3 {
        self.crumple_with(p, rest, false)
    }

    /// `crumple` for points that only the drawing uses: without the jump at the outline
    /// (see `ObstacleShape::facing_with`) and without the weaker push where the obstacle's
    /// face recedes.
    pub fn crumple_drawn(&self, p: Vec3, rest: Vec3) -> Vec3 {
        self.crumple_with(p, rest, true)
    }

    fn crumple_with(&self, p: Vec3, rest: Vec3, drawn: bool) -> Vec3 {
        let amount = self.crumple_amount(p, drawn);
        if amount == 0.0 {
            return p;
        }
        p - self.direction * amount + self.wrinkle(rest) * amount
    }

    /// `crumple` of a body point at `plain` and `crumple_drawn` of the same point in the
    /// drawing's copy at `drawn`, which share their wrinkle.
    pub fn crumple_both(&self, plain: Vec3, drawn: Vec3, rest: Vec3) -> (Vec3, Vec3) {
        let (a, b) = (
            self.crumple_amount(plain, false),
            self.crumple_amount(drawn, true),
        );
        if a == 0.0 && b == 0.0 {
            return (plain, drawn);
        }
        let wrinkle = self.wrinkle(rest);
        let crumpled = |p: Vec3, amount: f32| {
            if amount == 0.0 {
                p
            } else {
                p - self.direction * amount + wrinkle * amount
            }
        };
        (crumpled(plain, a), crumpled(drawn, b))
    }

    /// How far `crumple` pushes a point at `p` in (`drawn`: for the drawing's copy).
    fn crumple_amount(&self, p: Vec3, drawn: bool) -> f32 {
        let mut amount = self.amount(p);
        if amount == 0.0 {
            return 0.0;
        }
        if let Some(obstacle) = &self.obstacle {
            let (beside, surface) = obstacle.facing_with(p, drawn);
            let recess = (surface - self.obstacle_face).max(0.0);
            // The drawing leaves the weaker push where the face recedes out: next to the
            // outline of a box it made a ridge that no draw-in can lay flat.
            let near = if drawn {
                1.0
            } else {
                (1.0 - recess / WRAP_RECESS).max(0.0)
            };
            amount *= WRAP_REST + (1.0 - WRAP_REST) * wrap_weight(beside) * near;
        }
        amount
    }

    /// The sideways crumpling per metre of push of the point undamaged at `rest`.
    fn wrinkle(&self, rest: Vec3) -> Vec3 {
        let [a, b] = self.tangents;
        let phase =
            rest.dot(self.direction) * (std::f32::consts::TAU / FOLD_LENGTH) + rest.dot(b) * 3.0;
        // A triangle wave rather than a sine, whose last bits depend on the maths library.
        let turns = phase / std::f32::consts::TAU;
        let fold = 4.0 * (turns - turns.floor() - 0.5).abs() - 1.0;
        a * (smooth_noise(rest, 17.3) * WRINKLE + fold * FOLD)
            + b * (smooth_noise(rest, 41.9) * WRINKLE)
    }

    /// Pushes the visible points that are inside the obstacle back to its surface, after
    /// all of them have been crumpled. The material between the core and the foremost such
    /// point is compressed evenly, as in a dent, so nothing collapses onto the surface or
    /// changes its order; beside the obstacle this fades out.
    pub fn imprint(&self, points: &mut [Vec3]) {
        self.imprint_with(points, false);
    }

    /// `imprint` for points that only the drawing uses (see `ObstacleShape::facing_with`).
    pub fn imprint_drawn(&self, points: &mut [Vec3]) {
        self.imprint_with(points, true);
    }

    fn imprint_with(&self, points: &mut [Vec3], drawn: bool) {
        let Some(obstacle) = &self.obstacle else {
            return;
        };
        let direction = self.direction;
        let core = core_support(direction);
        let mut front = f32::MIN;
        for &p in points.iter() {
            let height = p.dot(direction);
            if height > core && height > front && obstacle.contains(p) {
                front = height;
            }
        }
        if front == f32::MIN {
            return;
        }
        for p in points {
            let behind = p.dot(direction) - core;
            if behind <= 0.0 {
                continue;
            }
            let (beside, surface) = obstacle.facing_with(*p, drawn);
            let weight = wrap_weight(beside);
            if weight == 0.0 {
                continue;
            }
            // No deeper in one step than the dent itself.
            let over = (front - surface + IMPRINT_MARGIN).clamp(0.0, self.depth) * weight;
            let share = (behind / (front - core)).min(1.0);
            *p -= direction * (over * share).min(behind * 0.95);
        }
    }
}

impl Dent {
    /// How the visible sheet is drawn in from beside the obstacle towards it, as sheet
    /// metal does when it is pressed round something: the material keeps its length along
    /// the dent's profile instead of being stretched over it. `drawn` are the points as
    /// dented for the drawing (`crumple_drawn`, `imprint_drawn`), `rest` the undamaged
    /// ones; `offsets` keep, per point, the move that the drawing adds to `drawn`. The
    /// collision hulls and the parts' strain read the plain dent and never see this.
    ///
    /// The push across the direction is taken as `centre * W(b)`, where `b` is the
    /// distance beside the obstacle's outline, `centre` the deepest push of a point on the
    /// outline and `W` the shape of the dent's falloff (`DrawIn::shape`). The sheet from
    /// the outline to `DRAW_IN_ANCHOR` beside it keeps its place at both ends and is spread
    /// evenly over the length of that profile: a point that was `b0` beside the outline
    /// undamaged goes to the place `b` whose arc length from the outline is `b0` times the
    /// arc length to the anchor over the anchor's distance. It moves across by `b0 - b`
    /// (towards the obstacle, never past its outline, or away from it) and is pushed in by
    /// `centre * (W(b) - W(b0))` more. What lies beyond the anchor, the front corners and
    /// the wheel arches among it, does not move. Points behind the core keep their place,
    /// and those between it and the front take the share of the depth they lie at, as in
    /// a dent. A point within the anchor takes the move of the latest dent; one beyond it
    /// keeps what an earlier obstacle gave it. Deterministic, without allocation: one pass
    /// for the depth at the outline, a small table on the stack, one pass over the points.
    pub fn draw_in(&self, drawn: &[Vec3], rest: &[Vec3], offsets: &mut [Vec3]) {
        let Some(obstacle) = &self.obstacle else {
            return;
        };
        let direction = self.direction;
        let core = core_support(direction);
        let mut centre = 0.0_f32;
        let mut front = core;
        for (p, r) in drawn.iter().zip(rest) {
            front = front.max(r.dot(direction));
            let push = (*r - *p).dot(direction);
            if push > centre && obstacle.toward(*p).0 < DRAW_IN_OUTLINE {
                centre = push;
            }
        }
        let length = front - core;
        if centre <= 0.0 || length <= 0.0 {
            return;
        }
        let table = DrawIn::new(centre, self.radius);
        for ((p, r), offset) in drawn.iter().zip(rest).zip(offsets) {
            let share = (r.dot(direction) - core) / length;
            if share <= 0.0 {
                continue;
            }
            let (from, towards) = obstacle.toward(*r);
            if from <= 0.0 || from >= DRAW_IN_ANCHOR {
                continue;
            }
            let (across, rise) = table.movement(from, share.min(1.0));
            // Never past the outline (the point is where its undamaged place was across
            // the direction, but for its wrinkles).
            let across = across.min(from);
            let wanted = towards * across - direction * (centre * share.min(1.0) * rise);
            *offset = wanted * clear_of_front_wheels(*p, wanted);
        }
    }
}

/// Room kept between the drawn-in sheet and a front wheel (m), beyond its radius and
/// half its width.
const WHEEL_CLEARANCE: f32 = 0.05;

/// The share of the move `by` that a point at `p` can make before it enters the space of a
/// front wheel: a cylinder round the axle, `WHEEL_CLEARANCE` larger than the wheel, at its
/// place at rest. 1 if the whole move stays clear or `p` is in that space already (the
/// dent put it there, not the draw-in).
fn clear_of_front_wheels(p: Vec3, by: Vec3) -> f32 {
    let radius = WHEEL_RADIUS + WHEEL_CLEARANCE;
    let half = 0.5 * WHEEL_WIDTH + WHEEL_CLEARANCE;
    // Most moves are nowhere near a wheel along the car.
    if (p.x - FRONT_AXLE_X).abs() >= radius + by.x.abs() {
        return 1.0;
    }
    let mut share = 1.0_f32;
    for side in [-1.0, 1.0] {
        let centre = Vec3::new(FRONT_AXLE_X, WHEEL_RADIUS - CAR_REST_HEIGHT, side * WHEEL_Z);
        // The move's box misses the wheel's.
        let size = Vec3::new(radius, radius, half);
        let (low, high) = (p.min(p + by), p.max(p + by));
        if (low - (centre + size)).max_element() > 0.0
            || ((centre - size) - high).max_element() > 0.0
        {
            continue;
        }
        let q = p - centre;
        // Where the move is within the wheel's round (seen along its axle) ...
        let a = by.x * by.x + by.y * by.y;
        let b = q.x * by.x + q.y * by.y;
        let c = q.x * q.x + q.y * q.y - radius * radius;
        let (round_in, round_out) = if a <= 1e-12 {
            if c >= 0.0 {
                continue;
            }
            (f32::MIN, f32::MAX)
        } else {
            let gap = b * b - a * c;
            if gap <= 0.0 {
                continue;
            }
            let root = gap.sqrt();
            ((-b - root) / a, (-b + root) / a)
        };
        // ... and within its width.
        let (wide_in, wide_out) = if by.z.abs() <= 1e-9 {
            if q.z.abs() >= half {
                continue;
            }
            (f32::MIN, f32::MAX)
        } else {
            let (t0, t1) = ((-half - q.z) / by.z, (half - q.z) / by.z);
            (t0.min(t1), t0.max(t1))
        };
        let (enter, leave) = (round_in.max(wide_in), round_out.min(wide_out));
        // Inside already (`enter <= 0 < leave`), or not within reach of this move.
        if enter < leave && enter > 0.0 && enter < share {
            share = enter;
        }
    }
    share
}

/// How far beside the obstacle's outline the drawn sheet is drawn in (m): beyond it the
/// sheet keeps its place, so that the front corners and the wheel arches stay where the
/// dent put them (drawn in all the way, the corners came in by up to 25 cm and over the
/// front wheels; see `docs/JOURNAL.md`, 2026-12-21).
const DRAW_IN_ANCHOR: f32 = 0.75;

/// Points this close beside the outline (m) count as on it when the depth of the dent at
/// the outline is looked for.
const DRAW_IN_OUTLINE: f32 = 0.02;
/// Steps of the draw-in table across the falloff, and its rows for the share of the depth.
const DRAW_IN_STEPS: usize = 32;
const DRAW_IN_ROWS: usize = 9;
/// Sub-steps of the arc length per table step (midpoint rule).
const DRAW_IN_SUBSTEPS: usize = 4;

/// The draw-in of one dent as tables: the profile of the dent across its direction, and
/// for a few depths the move of points up to `DRAW_IN_ANCHOR` beside the outline.
struct DrawIn {
    /// Steps of `profile` (m).
    step: f32,
    /// `profile[i]` is `DrawIn::shape` at `i * step` beside the outline.
    profile: [f32; DRAW_IN_STEPS + 1],
    /// `moves[row][g]`, for a dent of depth `centre * row / (DRAW_IN_ROWS - 1)` and a
    /// point `g * DRAW_IN_ANCHOR / DRAW_IN_STEPS` beside the outline undamaged: how far it
    /// moves across towards the obstacle, and how much the profile rises from its old
    /// place to its new one.
    moves: [[(f32, f32); DRAW_IN_STEPS + 1]; DRAW_IN_ROWS],
}

impl DrawIn {
    /// The tables for a dent `centre` deep on the outline, of `radius` (`Dent::radius`).
    fn new(centre: f32, radius: f32) -> Self {
        let reach = radius.max(WRAP_RADIUS);
        let step = reach / DRAW_IN_STEPS as f32;
        let sub = step / DRAW_IN_SUBSTEPS as f32;
        let mut profile = [0.0; DRAW_IN_STEPS + 1];
        for (i, value) in profile.iter_mut().enumerate() {
            *value = Self::shape(i as f32 * step, radius);
        }
        let mut table = Self {
            step,
            profile,
            moves: [[(0.0, 0.0); DRAW_IN_STEPS + 1]; DRAW_IN_ROWS],
        };
        let mut arc = [0.0; DRAW_IN_STEPS + 1];
        for row in 0..DRAW_IN_ROWS {
            let depth = centre * row as f32 / (DRAW_IN_ROWS - 1) as f32;
            for i in 0..DRAW_IN_STEPS {
                let mut length = 0.0;
                for k in 0..DRAW_IN_SUBSTEPS {
                    let t = i as f32 * step + (k as f32 + 0.5) * sub;
                    let slope = depth * Self::slope(t, radius);
                    length += sub * (1.0 + slope * slope).sqrt();
                }
                arc[i + 1] = arc[i] + length;
            }
            // The arc length to the anchor, past the profile on flat sheet.
            let to_anchor = if DRAW_IN_ANCHOR >= reach {
                arc[DRAW_IN_STEPS] + (DRAW_IN_ANCHOR - reach)
            } else {
                let at = DRAW_IN_ANCHOR / step;
                let i = (at as usize).min(DRAW_IN_STEPS - 1);
                arc[i] + (arc[i + 1] - arc[i]) * (at - i as f32)
            };
            let stretch = to_anchor / DRAW_IN_ANCHOR;
            // Both the wanted arc lengths and the table rise, so one walk finds them all.
            let mut i = 0;
            for g in 0..=DRAW_IN_STEPS {
                let from = g as f32 * DRAW_IN_ANCHOR / DRAW_IN_STEPS as f32;
                let wanted = from * stretch;
                let place = if wanted >= arc[DRAW_IN_STEPS] {
                    reach + (wanted - arc[DRAW_IN_STEPS])
                } else {
                    while i + 1 < DRAW_IN_STEPS && arc[i + 1] <= wanted {
                        i += 1;
                    }
                    let span = (arc[i + 1] - arc[i]).max(1e-9);
                    (i as f32 + (wanted - arc[i]) / span) * step
                };
                let rise = table.profile_at(place) - table.profile_at(from);
                table.moves[row][g] = (from - place, rise);
            }
        }
        table
    }

    /// The share of the dent's depth at `beside` the outline: the falloff beside the
    /// contact area (`Dent::amount`) times the wrap beside the obstacle (`Dent::crumple`).
    fn shape(beside: f32, radius: f32) -> f32 {
        let (contact, _) = smooth_fall(beside, radius);
        let (wrap, _) = smooth_fall(beside, WRAP_RADIUS);
        contact * (WRAP_REST + (1.0 - WRAP_REST) * wrap)
    }

    /// The slope of `shape` at `beside`.
    fn slope(beside: f32, radius: f32) -> f32 {
        let (contact, contact_slope) = smooth_fall(beside, radius);
        let (wrap, wrap_slope) = smooth_fall(beside, WRAP_RADIUS);
        contact_slope * (WRAP_REST + (1.0 - WRAP_REST) * wrap)
            + contact * (1.0 - WRAP_REST) * wrap_slope
    }

    /// The profile at `beside` the outline, from its table.
    fn profile_at(&self, beside: f32) -> f32 {
        let at = beside.max(0.0) / self.step;
        if at >= DRAW_IN_STEPS as f32 {
            return 0.0;
        }
        let i = at as usize;
        self.profile[i] + (self.profile[i + 1] - self.profile[i]) * (at - i as f32)
    }

    /// The move across and the rise of the profile for a point `from` beside the outline
    /// undamaged (below `DRAW_IN_ANCHOR`), at `share` of the depth on the outline.
    fn movement(&self, from: f32, share: f32) -> (f32, f32) {
        let at = share.clamp(0.0, 1.0) * (DRAW_IN_ROWS - 1) as f32;
        let row = (at as usize).min(DRAW_IN_ROWS - 2);
        let t = at - row as f32;
        let along = (from / DRAW_IN_ANCHOR * DRAW_IN_STEPS as f32).clamp(0.0, DRAW_IN_STEPS as f32);
        let g = (along as usize).min(DRAW_IN_STEPS - 1);
        let u = along - g as f32;
        let mix = |row: usize| {
            let (a0, r0) = self.moves[row][g];
            let (a1, r1) = self.moves[row][g + 1];
            (a0 + (a1 - a0) * u, r0 + (r1 - r0) * u)
        };
        let (a0, r0) = mix(row);
        let (a1, r1) = mix(row + 1);
        (a0 + (a1 - a0) * t, r0 + (r1 - r0) * t)
    }
}

/// `smoothstep` falling from 1 at 0 to 0 at `reach`, and its slope.
fn smooth_fall(x: f32, reach: f32) -> (f32, f32) {
    let u = 1.0 - x / reach;
    if u <= 0.0 {
        (0.0, 0.0)
    } else if u >= 1.0 {
        (1.0, 0.0)
    } else {
        (u * u * (3.0 - 2.0 * u), -6.0 * u * (1.0 - u) / reach)
    }
}

/// How far from the centre line a mounting is measured: a little outside the wheel's middle.
const MOUNT_Z: f32 = 0.8;
/// Where crash damage to each wheel's mounting is measured, in the car frame, in the wheel
/// order of `vehicle` (front left, front right, rear left, rear right).
const WHEEL_MOUNTS: [Vec3; 4] = [
    Vec3::new(FRONT_AXLE_X, -0.25, -MOUNT_Z),
    Vec3::new(FRONT_AXLE_X, -0.25, MOUNT_Z),
    Vec3::new(REAR_AXLE_X, -0.25, -MOUNT_Z),
    Vec3::new(REAR_AXLE_X, -0.25, MOUNT_Z),
];
/// `value` less `dead` towards 0; 0 within it.
fn past(value: f32, dead: f32) -> f32 {
    value - value.clamp(-dead, dead)
}

/// The crash damage that affects driving.
#[derive(Clone, Debug)]
pub struct DriveDamage {
    /// The wheel mountings, moved by the dents.
    mounts: [Vec3; 4],
    /// Share of the engine force that is left.
    pub power: f32,
    /// What the bent frame does to each wheel. It follows from the lattice alone, so it
    /// is not part of `state`.
    frame: [WheelBend; 4],
}

impl Default for DriveDamage {
    fn default() -> Self {
        Self {
            mounts: WHEEL_MOUNTS,
            power: 1.0,
            frame: [WheelBend::default(); 4],
        }
    }
}

impl DriveDamage {
    /// Moves the wheel mountings with a dent.
    pub fn hit(&mut self, dent: &Dent) {
        for mount in &mut self.mounts {
            *mount = dent.push(*mount);
        }
    }

    /// Lowers the engine power for a front end pushed in by `depth` metres.
    pub fn front_crushed(&mut self, depth: f32, params: &DriveDamageParams) {
        let (start, full) = (params.engine_damage_start_m, params.engine_damage_full_m);
        let damage = ((depth - start) / (full - start)).clamp(0.0, 1.0);
        self.power = self
            .power
            .min(1.0 - (1.0 - params.lowest_engine_power) * damage);
    }

    /// How far each wheel is bent, from 0 to 1.
    fn bend(&self, params: &DriveDamageParams) -> [f32; 4] {
        let (start, full) = (params.wheel_bend_start_m, params.wheel_bend_full_m);
        std::array::from_fn(|i| {
            let moved = self.mounts[i].distance(WHEEL_MOUNTS[i]);
            ((moved - start) / (full - start)).clamp(0.0, 1.0)
        })
    }

    /// Takes over how the bent frame moves and turns the wheels.
    pub fn frame_bent(&mut self, lattice: &Lattice) {
        self.frame = WHEEL_MOUNTS.map(|at| lattice.wheel_bend(at));
    }

    /// The frame's turn at wheel `i` that counts: beyond the dead angle and limited.
    fn frame_yaw(&self, i: usize, params: &DriveDamageParams) -> f32 {
        let most = params.max_frame_angle_rad;
        past(self.frame[i].yaw, params.frame_bend_start_rad).clamp(-most, most)
    }

    /// How misaligned the frame leaves wheel `i`, from 0 to 1.
    fn misalignment(&self, i: usize, params: &DriveDamageParams) -> f32 {
        let full = params.frame_bend_full_rad - params.frame_bend_start_rad;
        (self.frame_yaw(i, params).abs() / full).min(1.0)
    }

    /// Share of the drive force that reaches the road: what the engine has left, less
    /// what misaligned wheels lose.
    pub fn drive_share(&self, params: &DriveDamageParams) -> f32 {
        let misaligned: f32 = (0..4).map(|i| self.misalignment(i, params)).sum();
        self.power * (1.0 - params.frame_drive_loss * (misaligned / 4.0))
    }

    /// What the damage does to each wheel.
    ///
    /// A wheel whose mounting a dent has moved steers so that the car pulls towards the
    /// damaged side (a rear wheel the opposite way for that) and leans with its top
    /// inwards. The bent frame moves the mounting and turns and leans the wheel with it;
    /// much less than that turn steers (growing with its square), or the car could not be
    /// held.
    pub fn wheels(&self, params: &DriveDamageParams) -> [WheelDamage; 4] {
        let bend = self.bend(params);
        std::array::from_fn(|i| {
            let left = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
            let front = if i < 2 { 1.0 } else { -1.0 };
            let dented = if bend[i] > 0.0 {
                left * front * params.max_toe_rad * bend[i]
            } else {
                0.0
            };
            let frame = &self.frame[i];
            let yaw = self.frame_yaw(i, params);
            let most = params.max_frame_toe_rad;
            let steered = (params.frame_toe_per_rad * yaw * yaw.abs()).clamp(-most, most);
            // Both causes together bend a wheel no further than either may alone.
            let limit = params.max_toe_rad.max(most);
            let toe = (dented + steered).clamp(-limit, limit);
            let most = params.max_frame_angle_rad;
            let lean = params.frame_camber_radpm * frame.shift.z + frame.roll;
            WheelDamage {
                toe,
                shown_toe: dented + yaw - toe,
                camber: left * params.max_camber_rad * bend[i] + lean.clamp(-most, most),
                shift: frame.shift,
                scrub: params.frame_scrub_impulse_ns_per_step * self.misalignment(i, params),
            }
        })
    }

    /// The values that describe this damage, for the hash.
    pub fn state(&self) -> impl Iterator<Item = f32> + '_ {
        self.mounts
            .iter()
            .flat_map(|m| m.to_array())
            .chain([self.power])
    }
}

/// `noise` at the corners of a lattice of `WRINKLE_CELL`, interpolated between them.
fn smooth_noise(p: Vec3, seed: f32) -> f32 {
    let scaled = p / WRINKLE_CELL;
    let base = scaled.floor();
    let t = scaled - base;
    let mut sum = 0.0;
    for corner in 0..8_u8 {
        let offset = Vec3::new(
            f32::from(corner & 1),
            f32::from((corner >> 1) & 1),
            f32::from(corner >> 2),
        );
        // Also turns a negative zero into a positive one, which hashes differently.
        let weight = Vec3::ONE - t + offset * (2.0 * t - Vec3::ONE);
        sum += noise(base + offset, seed) * weight.x * weight.y * weight.z;
    }
    sum
}

/// A repeatable value in -1..1 for a position, made with integer arithmetic only.
fn noise(p: Vec3, seed: f32) -> f32 {
    let mut hash = seed.to_bits();
    for value in p.to_array() {
        hash = (hash ^ value.to_bits()).wrapping_mul(0x9E37_79B1);
        hash ^= hash >> 15;
    }
    (hash >> 16) as f32 / 32_767.5 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_params::CarParams;

    fn front_dent(depth: f32) -> Dent {
        let contacts = [Vec3::new(2.25, -0.3, -0.8), Vec3::new(2.25, 0.0, 0.8)];
        let radius = CarParams::default().damage_zones.crumple.radius_m;
        Dent::new(Vec3::X, &contacts, depth, radius)
    }

    #[test]
    fn the_face_moves_by_the_depth_and_the_core_stays() {
        let dent = front_dent(0.5);
        let face = Vec3::new(2.25, -0.1, 0.0);
        assert!((dent.push(face).x - 1.75).abs() < 1e-5);
        for p in [Vec3::new(0.9, 0.0, 0.0), Vec3::new(0.0, 0.5, 0.9)] {
            assert_eq!(dent.push(p), p);
            assert_eq!(dent.crumple(p, p), p);
        }
    }

    #[test]
    fn points_keep_their_order_even_when_dented_repeatedly() {
        let mut xs: Vec<f32> = (0..=20).map(|i| 0.9 + 1.35 * i as f32 / 20.0).collect();
        for _ in 0..30 {
            let dent = front_dent(0.4);
            for x in &mut xs {
                *x = dent.push(Vec3::new(*x, 0.0, 0.0)).x;
            }
            assert!(xs.windows(2).all(|pair| pair[1] >= pair[0]), "{xs:?}");
            assert!(xs.iter().all(|&x| x >= 0.9 - 1e-6), "{xs:?}");
        }
    }

    #[test]
    fn the_dent_fades_out_beside_the_contact() {
        let contacts = [Vec3::new(2.25, 0.0, -0.1), Vec3::new(2.25, 0.0, 0.1)];
        let dent = Dent::new(Vec3::X, &contacts, 0.3, 0.4);
        let at = |z: f32| 2.25 - dent.push(Vec3::new(2.25, 0.0, z)).x;
        assert!((at(0.0) - 0.3).abs() < 1e-5);
        assert!(at(0.3) > 0.05 && at(0.3) < 0.25);
        assert_eq!(at(0.6), 0.0);
    }

    /// A square pillar in front of the car, its near face at `x`, turned by `yaw`.
    fn pillar(x: f32, yaw: f32) -> ObstacleShape {
        let half = Vec3::new(0.4, 2.0, 0.4);
        let turn = Quat::from_rotation_y(yaw);
        // The distance from the centre to the foremost corner or face.
        let reach = half.x * (yaw.cos().abs() + yaw.sin().abs());
        ObstacleShape::new(Vec3::new(x + reach, 0.0, 0.0), turn, half)
    }

    /// Points of a nose: rows across the car and along it, from the core to the front.
    fn nose() -> Vec<Vec3> {
        let mut points = Vec::new();
        for k in -8..=8 {
            for i in 0..=30 {
                let x = 0.6 + 1.65 * i as f32 / 30.0;
                points.push(Vec3::new(x, -0.1, 0.1 * k as f32));
            }
        }
        points
    }

    fn pressed(dent: &Dent) -> Vec<Vec3> {
        let mut points: Vec<Vec3> = nose().iter().map(|&p| dent.crumple(p, p)).collect();
        dent.imprint(&mut points);
        points
    }

    #[test]
    fn the_body_takes_the_shape_of_a_pillar() {
        let contacts = [Vec3::new(2.25, -0.1, -0.2), Vec3::new(2.25, -0.1, 0.2)];
        let radius = CarParams::default().damage_zones.crumple.radius_m;
        for yaw in [0.0, 0.3, std::f32::consts::FRAC_PI_4] {
            // The pillar stands a little deeper than the dent reaches.
            let block = pillar(1.75, yaw);
            let dent = Dent::new(Vec3::X, &contacts, 0.45, radius).against(block);
            let points = pressed(&dent);
            for (&p, &from) in points.iter().zip(&nose()) {
                assert!(!block.contains(p), "yaw {yaw}: {p} from {from}");
                if from.x <= CORE_MAX.x {
                    assert_eq!(p, from, "the core moved");
                }
                assert!(p.x <= from.x + 1e-6);
            }
            // Along each row the points keep their order.
            for row in points.chunks(31) {
                assert!(row.windows(2).all(|pair| pair[1].x >= pair[0].x - 1e-5));
            }
        }
    }

    #[test]
    fn the_wrap_fades_evenly_beside_the_obstacle() {
        let contacts = [Vec3::new(2.25, -0.1, -0.8), Vec3::new(2.25, -0.1, 0.8)];
        let block = pillar(1.75, 0.0);
        let dent = Dent::new(Vec3::X, &contacts, 0.45, 0.45).against(block);
        let points = pressed(&dent);
        // How far the front point of each row from the middle to one side was pushed in.
        let front: Vec<f32> = points
            .chunks(31)
            .skip(8)
            .map(|row| 2.25 - row[30].x)
            .collect();
        assert!(
            front.windows(2).all(|pair| pair[1] <= pair[0] + 1e-4),
            "{front:?}"
        );
        assert!(front[0] > 0.45 && front[4] > 0.45, "{front:?}");
        // Beside the pillar the nose stays well ahead of its face.
        assert!(front[8] < 0.15 && front[8] > 0.0, "{front:?}");
    }

    #[test]
    fn an_edge_leaves_a_pointed_dent() {
        let contacts = [Vec3::new(2.25, -0.1, -0.2), Vec3::new(2.25, -0.1, 0.2)];
        let block = pillar(1.75, std::f32::consts::FRAC_PI_4);
        let dent = Dent::new(Vec3::X, &contacts, 0.45, 0.45).against(block);
        let points = pressed(&dent);
        let front: Vec<f32> = points
            .chunks(31)
            .skip(8)
            .map(|row| 2.25 - row[30].x)
            .collect();
        assert!(
            front[0] > front[2] + 0.1 && front[2] > front[4] + 0.1,
            "{front:?}"
        );
    }

    #[test]
    fn a_dent_that_stops_short_of_the_obstacle_is_not_imprinted() {
        let contacts = [Vec3::new(2.25, -0.1, 0.0)];
        let dent = Dent::new(Vec3::X, &contacts, 0.1, 0.45).against(pillar(3.0, 0.0));
        let mut points = nose();
        dent.imprint(&mut points);
        assert_eq!(points, nose());
    }

    /// A front face across the car at x = 2.25 (rows across at a few heights) and rows
    /// along the car behind it, pressed into a pillar in steps.
    fn pressed_into_pillar(steps: usize) -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec3>, Dent) {
        let mut rest = Vec::new();
        for k in -40..=40 {
            let z = 0.02 * k as f32;
            for y in [-0.2, -0.1, 0.0] {
                rest.push(Vec3::new(2.25, y, z));
            }
            for i in 0..10 {
                rest.push(Vec3::new(0.6 + 0.15 * i as f32, -0.1, z));
            }
        }
        let radius = CarParams::default().damage_zones.crumple.radius_m;
        let mut points = rest.clone();
        let mut offsets = vec![Vec3::ZERO; rest.len()];
        let mut last = None;
        for step in 0..steps {
            let face = 2.25 - 0.05 * step as f32;
            // The pillar's near face just inside the nose, as when the car drives into it.
            let block = pillar(face - 0.04, 0.0);
            let contacts = [Vec3::new(face, -0.2, -0.125), Vec3::new(face, 0.0, 0.125)];
            let dent = Dent::new(Vec3::X, &contacts, 0.05, radius).against(block);
            for (p, &r) in points.iter_mut().zip(&rest) {
                *p = dent.crumple_drawn(*p, r);
            }
            dent.imprint_drawn(&mut points);
            dent.draw_in(&points, &rest, &mut offsets);
            last = Some(dent);
        }
        let drawn = points.iter().zip(&offsets).map(|(p, o)| *p + *o).collect();
        (rest, points, drawn, last.expect("a step"))
    }

    /// The largest stretch between neighbours across the front row at mid height.
    fn front_row_stretch(rest: &[Vec3], points: &[Vec3]) -> f32 {
        let row: Vec<usize> = (0..rest.len())
            .filter(|&i| rest[i].x > 2.0 && rest[i].y == -0.1)
            .collect();
        row.windows(2)
            .map(|pair| {
                let (a, b) = (pair[0], pair[1]);
                points[a].distance(points[b]) / rest[a].distance(rest[b]) - 1.0
            })
            .fold(f32::MIN, f32::max)
    }

    #[test]
    fn drawing_in_keeps_the_sheet_round_a_pillar_from_stretching() {
        let (rest, dented, drawn, dent) = pressed_into_pillar(12);
        let before = front_row_stretch(&rest, &dented);
        let after = front_row_stretch(&rest, &drawn);
        assert!(before > 1.0, "{before}");
        // 226 % to 180 %: the sheet up to the anchor is spread evenly, the ends keep
        // their place.
        assert!(after < 0.85 * before, "{before} {after}");
        let block = dent.obstacle.expect("against a pillar");
        for ((&r, &d), &p) in rest.iter().zip(&dented).zip(&drawn) {
            assert!(!block.contains(p), "{r}: {p}");
            if r.x <= CORE_MAX.x {
                assert_eq!(p, d, "the core moved");
            }
            // Beyond the anchor the sheet keeps its place.
            if r.z.abs() - 0.125 >= DRAW_IN_ANCHOR {
                assert_eq!(p, d, "{r}");
            }
        }
    }

    /// A flat hood from x = 1 to 2, its points, and its fold.
    fn sheet() -> (Vec<Vec3>, HoodFold) {
        let rest: Vec<Vec3> = (-5..=5)
            .flat_map(|k| {
                (0..=20).map(move |i| Vec3::new(1.0 + i as f32 / 20.0, 0.1, 0.1 * k as f32))
            })
            .collect();
        let members: Vec<usize> = (0..rest.len()).collect();
        let fold = HoodFold::new(&members, &rest);
        (rest, fold)
    }

    /// The sheet with its front edge pushed back by `by`, evenly in between, and buckled.
    fn buckled(by: f32) -> (Vec<Vec3>, Vec<Vec3>, f32) {
        let (rest, fold) = sheet();
        let mut points: Vec<Vec3> = rest
            .iter()
            .map(|p| *p - Vec3::X * by * (p.x - 1.0))
            .collect();
        let height = fold.height(&points, &rest);
        fold.raise(height, &mut points);
        (rest, points, height)
    }

    #[test]
    fn a_shortened_hood_tents_upwards_between_fixed_edges() {
        let (rest, points, height) = buckled(0.4);
        for (p, from) in points.iter().zip(&rest) {
            if from.x == 1.0 {
                assert_eq!(p, from, "the rear edge moved");
            }
            assert!(p.y >= from.y);
            if from.x == 2.0 {
                assert!((p.y - from.y).abs() < 1e-6, "the front edge rose");
            }
        }
        // The crease is near the middle of each strip and about as high as the height.
        for (strip, from) in points.chunks(21).zip(rest.chunks(21)) {
            let top = (0..21)
                .max_by(|&a, &b| strip[a].y.total_cmp(&strip[b].y))
                .expect("points");
            assert!((0.35..0.6).contains(&(from[top].x - 1.0)), "{}", from[top]);
            assert!((strip[top].y - 0.1 - height).abs() < 0.2 * height);
        }
    }

    #[test]
    fn the_hump_grows_with_the_shortening_up_to_a_limit() {
        let height = |by| buckled(by).2;
        assert_eq!(height(0.0), 0.0);
        assert_eq!(height(BUCKLE_SLACK * 0.5), 0.0);
        assert!(height(0.1) > 0.05);
        assert!(height(0.2) > height(0.1) && height(0.4) > height(0.2));
        assert_eq!(height(0.8), BUCKLE_MAX);
        assert_eq!(height(1.5), BUCKLE_MAX);
    }

    #[test]
    fn zones_depend_on_place_and_direction() {
        let zones = CarParams::default().damage_zones;
        let zone = |section, direction, used| zone_for(&zones, section, direction, used);
        assert_eq!(zone(Section::Front, Vec3::X, 0.0).0, "crumple");
        assert_eq!(zone(Section::Rear, Vec3::NEG_X, 0.0).0, "crumple");
        assert_eq!(zone(Section::Cabin, Vec3::X, 0.0).0, "core");
        assert_eq!(zone(Section::Front, Vec3::Z, 0.0).0, "panel");
        assert_eq!(zone(Section::Front, Vec3::X, 0.72).0, "core");
        assert_eq!(zone(Section::Front, Vec3::X, 1.0).2, 0.0);
    }
}
