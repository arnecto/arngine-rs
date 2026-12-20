//! The engine bay of the car model (spec section 3.12): the nodes `EngineBay` and `Engine`.
//! Visual only: no physics, no collision, not in the state hash. The bay bends with the
//! body around it, the engine is only pushed back as a whole. No GPU dependency.

use glam::Vec3;

use crate::car_body::Follower;

/// The flat colours of the bay: paint, aluminium, iron, black plastic, rubber, battery,
/// reservoir and the yellow of caps.
pub const BAY_COLOUR_COUNT: usize = 8;

/// How far the engine can be pushed back (m), so that it stays in front of the cabin.
const MAX_PUSH: f32 = 0.35;
/// The bay gives way a little further along the car than the body next to it, so that the
/// wrinkles of a crushed nose do not uncover it.
const YIELD: f32 = 1.1;

/// Undamaged triangles of one node, welded, in the car frame.
#[derive(Default)]
pub struct BayMesh {
    pub points: Vec<Vec3>,
    /// By colour.
    pub faces: [Vec<[u32; 3]>; BAY_COLOUR_COUNT],
}

#[derive(Default)]
pub struct EngineBay {
    /// Inner fenders, towers, firewall, radiator, battery and the like.
    pub soft: BayMesh,
    /// The engine and gearbox.
    pub block: BayMesh,
    /// Ties each point of `soft` to the body: `point` indexes `soft.points`, `anchors`
    /// the points of the body.
    pub followers: Vec<Follower>,
    /// The same for places round the engine, whose mean movement is the engine's.
    pub mounts: Vec<Follower>,
    /// By triangle of `Surface::inner`: whether it is the dark copy of the hood, which
    /// would cover the bay and is not drawn when there is one.
    pub under_hood: Vec<bool>,
}

/// The movement of the body at the place a follower is tied to.
fn moved(follower: &Follower, body: &[Vec3], rest: &[Vec3]) -> Vec3 {
    follower
        .anchors
        .iter()
        .zip(follower.weights)
        .map(|(&anchor, weight)| (body[anchor as usize] - rest[anchor as usize]) * weight)
        .sum()
}

/// Writes the points of `mesh`, tied to the body at `rest` by `followers`, for the body at
/// `body` into `out`, which holds as many points as `mesh`. Along the car they give way
/// `give` times as far as the body.
pub fn bend(
    mesh: &BayMesh,
    followers: &[Follower],
    (body, rest): (&[Vec3], &[Vec3]),
    give: f32,
    out: &mut [Vec3],
) {
    for follower in followers {
        let point = follower.point as usize;
        let mut by = moved(follower, body, rest);
        by.x *= give;
        out[point] = mesh.points[point] + by;
    }
}

impl EngineBay {
    /// Whether the model has a bay at all.
    pub fn is_empty(&self) -> bool {
        self.soft.points.is_empty() && self.block.points.is_empty()
    }

    /// Writes the points of `soft` for the body at `body` (undamaged: `rest`) into `out`,
    /// which holds as many points as `soft`.
    pub fn bend(&self, body: &[Vec3], rest: &[Vec3], out: &mut [Vec3]) {
        bend(&self.soft, &self.followers, (body, rest), YIELD, out);
    }

    /// How far the engine has been pushed, by the movement in front of it: backwards only.
    pub fn push(&self, body: &[Vec3], rest: &[Vec3]) -> Vec3 {
        // Those with an odd number are at the front of the engine.
        let front = self.mounts.iter().filter(|m| m.point % 2 == 1);
        let count = front.clone().count().max(1) as f32;
        let mean = front.map(|m| moved(m, body, rest).x).sum::<f32>() / count;
        Vec3::new(mean.clamp(-MAX_PUSH, 0.0), 0.0, 0.0)
    }
}
