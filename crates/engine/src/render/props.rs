//! The ground and the props of a world (`World::props`) as boxes in the colours and
//! checkers of their looks. One box mesh for each size; those of a size are one draw call.

use glam::Vec3;

use super::mesh::{FLOATS_PER_INSTANCE, Mesh, box_mesh, highlighted, instance, instance_buffer};
use crate::gpu::Gpu;
use crate::stats::DrawCount;
use crate::world::{ObjectId, Prop};

/// The instances there is room for at first; more props get a larger buffer.
const FIRST_CAPACITY: usize = 33;

/// The box of one size, in metres, and how many props of the last frame have it.
struct SizedBox {
    half_extents: Vec3,
    mesh: Mesh,
    count: u32,
}

impl SizedBox {
    fn new(gpu: &Gpu, half_extents: Vec3) -> Self {
        Self {
            half_extents,
            mesh: Mesh::new(gpu, box_mesh(half_extents)),
            count: 0,
        }
    }
}

pub(super) struct PropMeshes {
    ground: Option<SizedBox>,
    /// The other props' sizes, in the order in which they are drawn. A size stays when its
    /// last prop goes, for the next one.
    boxes: Vec<SizedBox>,
    /// The ground, then the props by size.
    instance_buffer: wgpu::Buffer,
    capacity: usize,
    /// Scratch space for the instances.
    data: Vec<f32>,
}

impl PropMeshes {
    pub(super) fn new(gpu: &Gpu) -> Self {
        Self {
            ground: None,
            boxes: Vec::new(),
            instance_buffer: instance_buffer(gpu, "prop instances", FIRST_CAPACITY),
            capacity: FIRST_CAPACITY,
            data: Vec::with_capacity(FIRST_CAPACITY * FLOATS_PER_INSTANCE),
        }
    }

    /// Makes the mesh of a size that has none yet.
    pub(super) fn prepare(&mut self, gpu: &Gpu, half_extents: Vec3) {
        if self.boxes.iter().all(|b| b.half_extents != half_extents) {
            self.boxes.push(SizedBox::new(gpu, half_extents));
        }
    }

    /// Uploads the instances of `props`; those of `highlight` are shown as selected.
    pub(super) fn update(&mut self, gpu: &Gpu, props: &[Prop], highlight: &[ObjectId]) {
        let (ground, others) = split_ground(props);
        for prop in others {
            self.prepare(gpu, prop.half_extents());
        }
        self.data.clear();
        let mut push = |prop: &Prop| {
            let look = prop.look();
            let colour = match highlight.contains(&prop.id()) {
                true => highlighted(look.colour),
                false => look.colour,
            };
            self.data
                .extend_from_slice(&instance(prop.pose(), colour, look.checker));
        };
        match ground {
            Some(prop) => {
                push(prop);
                let known = self.ground.as_ref().map(|b| b.half_extents);
                if known != Some(prop.half_extents()) {
                    self.ground = Some(SizedBox::new(gpu, prop.half_extents()));
                }
            }
            None => self.ground = None,
        }
        for sized in &mut self.boxes {
            sized.count = 0;
            for prop in of_size(others, sized.half_extents) {
                push(prop);
                sized.count += 1;
            }
        }
        if props.len() > self.capacity {
            self.capacity = props.len().next_power_of_two();
            self.instance_buffer = instance_buffer(gpu, "prop instances", self.capacity);
        }
        gpu.queue
            .write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&self.data));
    }

    /// Draws the props, and the ground if `with_ground`: closed boxes, whose back faces are
    /// culled. The ground is left out of the shadow passes: nothing is below it, and at a
    /// low sun it would shade itself in stripes.
    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        counted: &mut DrawCount,
        with_ground: bool,
    ) {
        pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
        let mut first = 0;
        if let Some(ground) = &self.ground {
            if with_ground {
                ground.mesh.draw(pass, counted, 0..1);
            }
            first = 1;
        }
        for sized in &self.boxes {
            if sized.count > 0 {
                sized.mesh.draw(pass, counted, first..first + sized.count);
            }
            first += sized.count;
        }
    }
}

/// The ground, which is the first prop of every world, and the others.
fn split_ground(props: &[Prop]) -> (Option<&Prop>, &[Prop]) {
    match props {
        [ground, others @ ..] if ground.id() == ObjectId::GROUND => (Some(ground), others),
        _ => (None, props),
    }
}

/// Those of `props` that have a size, in their order.
fn of_size(props: &[Prop], half_extents: Vec3) -> impl Iterator<Item = &Prop> {
    props
        .iter()
        .filter(move |prop| prop.half_extents() == half_extents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Pose;
    use crate::world::{PropLook, PropSpec, World};
    use glam::Quat;

    fn spec(half_extents: Vec3) -> PropSpec {
        PropSpec {
            half_extents,
            friction: 0.5,
            restitution: 0.0,
            look: PropLook::plain([0.5; 3]),
        }
    }

    #[test]
    fn the_ground_is_told_apart_and_the_props_of_a_size_keep_their_order() {
        let (wide, tall) = (Vec3::new(2.0, 0.5, 2.0), Vec3::new(0.5, 2.0, 0.5));
        // The ground is one apart even from a prop of its size.
        let mut world = World::new(spec(wide), Vec3::ZERO);
        for size in [tall, wide, tall] {
            let id = world.ids.issue();
            world.add_prop(
                id,
                spec(size),
                Pose {
                    position: Vec3::Y,
                    rotation: Quat::IDENTITY,
                },
            );
        }
        let (ground, others) = split_ground(world.props());
        assert_eq!(ground.map(Prop::id), Some(ObjectId::GROUND));
        let ids = |size| -> Vec<u32> { of_size(others, size).map(|p| p.id().raw()).collect() };
        assert_eq!(ids(tall), [1, 3]);
        assert_eq!(ids(wide), [2]);
        let (ground, others) = split_ground(&world.props()[1..]);
        assert!(ground.is_none() && others.len() == 3);
    }
}
