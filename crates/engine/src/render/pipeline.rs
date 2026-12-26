//! A loaded scene shader, alone or with a module's file after it, and the pipelines made of
//! it: they share the engine's bind groups, depth settings and shadow passes.

use super::ShadowMap;
use super::mesh::{INSTANCE_LAYOUT, VERTEX_LAYOUT};
use crate::gpu::DEPTH_FORMAT;

/// Slope-scaled depth bias of the shadow passes.
const SHADOW_SLOPE_BIAS: f32 = 1.5;

/// The bind groups that the engine sets before a layer draws.
pub(super) struct SceneLayouts {
    /// Group 0: the uniform block (all passes).
    pub(super) uniforms: wgpu::BindGroupLayout,
    /// Group 1 (main pass only): the two shadow maps and the comparison sampler.
    pub(super) shadow_maps: wgpu::BindGroupLayout,
}

/// What pipelines are made of; lent to a module by `SceneRenderer::load_shader`.
pub struct SceneShader<'a> {
    pub(super) device: &'a wgpu::Device,
    pub(super) module: wgpu::ShaderModule,
    pub(super) layouts: &'a SceneLayouts,
    pub(super) format: wgpu::TextureFormat,
    pub(super) shadows_enabled: bool,
}

/// A pipeline of the main pass.
pub struct LitPipeline<'a> {
    pub label: &'a str,
    pub layout: &'a wgpu::PipelineLayout,
    /// The vertex and the fragment stage.
    pub entry_points: (&'a str, &'a str),
    /// Those of the vertex stage; `MESH_BUFFERS` for the engine's own.
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    /// The faces left out.
    pub cull: Option<wgpu::Face>,
    /// Blended (premultiplied alpha) over what is there. Depth is then tested but not
    /// written, so that one pane does not hide another.
    pub blended: bool,
}

/// The vertex buffers of a mesh and its instances.
pub const MESH_BUFFERS: [Option<wgpu::VertexBufferLayout<'static>>; 2] =
    [Some(VERTEX_LAYOUT), Some(INSTANCE_LAYOUT)];

impl SceneShader<'_> {
    /// The layout of a pipeline of the main pass: the engine's groups 0 and 1, then
    /// `groups`.
    pub fn layout(&self, label: &str, groups: &[&wgpu::BindGroupLayout]) -> wgpu::PipelineLayout {
        let engine = [&self.layouts.uniforms, &self.layouts.shadow_maps];
        let all: Vec<_> = engine
            .into_iter()
            .chain(groups.iter().copied())
            .map(Some)
            .collect();
        self.pipeline_layout(label, &all)
    }

    fn pipeline_layout(
        &self,
        label: &str,
        groups: &[Option<&wgpu::BindGroupLayout>],
    ) -> wgpu::PipelineLayout {
        self.device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
    }

    /// A pipeline of the main pass.
    pub fn lit(&self, wanted: &LitPipeline<'_>) -> wgpu::RenderPipeline {
        let blend = wanted
            .blended
            .then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let depth = wgpu::DepthStencilState {
            depth_write_enabled: Some(!wanted.blended),
            ..depth_state()
        };
        self.pipeline(wanted, blend, depth)
    }

    /// The sky: at the far plane, so only where the depth is still clear.
    pub(super) fn sky(&self, layout: &wgpu::PipelineLayout) -> wgpu::RenderPipeline {
        let sky = LitPipeline {
            label: "sky pipeline",
            layout,
            entry_points: ("vs_sky", "fs_sky"),
            buffers: &[],
            cull: None,
            blended: false,
        };
        let depth = wgpu::DepthStencilState {
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            ..depth_state()
        };
        self.pipeline(&sky, None, depth)
    }

    fn pipeline(
        &self,
        wanted: &LitPipeline<'_>,
        blend: Option<wgpu::BlendState>,
        depth: wgpu::DepthStencilState,
    ) -> wgpu::RenderPipeline {
        let constants: &[(&str, f64)] = if self.shadows_enabled {
            &[]
        } else {
            &[("SHADOWS", 0.0)]
        };
        let (vertex, fragment) = wanted.entry_points;
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(wanted.label),
                layout: Some(wanted.layout),
                vertex: wgpu::VertexState {
                    module: &self.module,
                    entry_point: Some(vertex),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: wanted.buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: wanted.cull,
                    ..Default::default()
                },
                depth_stencil: Some(depth),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &self.module,
                    entry_point: Some(fragment),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants,
                        ..Default::default()
                    },
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
    }

    /// A pipeline that draws meshes (`MESH_BUFFERS`) into a shadow map.
    pub fn shadow(
        &self,
        label: &str,
        map: ShadowMap,
        cull: Option<wgpu::Face>,
    ) -> wgpu::RenderPipeline {
        let entry_point = match map {
            ShadowMap::Near => "vs_shadow",
            ShadowMap::Far => "vs_shadow_far",
        };
        self.depth_only(label, &[], entry_point, &MESH_BUFFERS, cull)
    }

    /// A pipeline that draws into a shadow map with a vertex stage of its own. It gets the
    /// engine's group 0 and then `groups`, which begin at 1.
    pub(super) fn depth_only(
        &self,
        label: &str,
        groups: &[Option<&wgpu::BindGroupLayout>],
        entry_point: &str,
        buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
        cull: Option<wgpu::Face>,
    ) -> wgpu::RenderPipeline {
        let mut all = vec![Some(&self.layouts.uniforms)];
        all.extend_from_slice(groups);
        let layout = self.pipeline_layout("shadow pipeline layout", &all);
        let mut depth = depth_state();
        depth.bias.slope_scale = SHADOW_SLOPE_BIAS;
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &self.module,
                    entry_point: Some(entry_point),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(depth),
                multisample: wgpu::MultisampleState::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            })
    }
}

fn depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}
