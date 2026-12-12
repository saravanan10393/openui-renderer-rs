//! A layer drawn by a fragment shader written in WGSL, run with wgpu on the machine's GPU
//! (Metal, Vulkan or DX12). The script writes one function, `fn shade(uv: vec2f) -> vec4f`;
//! this module supplies the rest and brings the pixels back as an image of the frame.
use fframes::media::{ImageData, ImageMetadata};
use fframes::usvgr::PreloadedImageData;
use fframes::wgpu;
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

const PRELUDE: &str = r#"
struct Globals {
    resolution: vec2f,
    time: f32,
    voice: f32,
    music: f32,
    p0: vec4f,
    p1: vec4f,
    p2: vec4f,
    p3: vec4f,
}
@group(0) @binding(0) var<uniform> u: Globals;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let color = shade(position.xy / u.resolution);
    let alpha = clamp(color.a, 0.0, 1.0);
    return vec4f(clamp(color.rgb, vec3f(0.0), vec3f(1.0)) * alpha, alpha);
}
"#;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
}

/// The machine's GPU, opened once. `None` when there is none to use.
fn gpu() -> Option<&'static Gpu> {
    static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| {
        pollster::block_on(async {
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            descriptor.backends = wgpu::Backends::PRIMARY;
            let instance = wgpu::Instance::new(descriptor);
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    force_fallback_adapter: false,
                    compatible_surface: None,
                    apply_limit_buckets: false,
                })
                .await
                .ok()?;
            let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor { label: Some("openui-fframes"), ..Default::default() }).await.ok()?;
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("globals"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                }],
            });
            Some(Gpu { device, queue, layout })
        })
    })
    .as_ref()
}

pub struct GpuShader {
    code: String,
    /// Up to 16 numbers the code reads as `u.p0` to `u.p3`.
    params: [f32; 16],
    pipeline: OnceLock<Option<wgpu::RenderPipeline>>,
    reported: AtomicBool,
}

impl std::fmt::Debug for GpuShader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GpuShader({} bytes)", self.code.len())
    }
}

impl GpuShader {
    pub fn new(code: String, params: &[f32]) -> GpuShader {
        let mut held = [0.0; 16];
        for (slot, value) in held.iter_mut().zip(params) {
            *slot = *value;
        }
        GpuShader { code, params: held, pipeline: OnceLock::new(), reported: AtomicBool::new(false) }
    }

    fn report(&self, message: &str) {
        if !self.reported.swap(true, Ordering::Relaxed) {
            eprintln!("GpuShader: {message}");
        }
    }

    /// Compiled on first use. A shader that does not compile is reported once and draws nothing.
    fn pipeline(&self, gpu: &Gpu) -> Option<&wgpu::RenderPipeline> {
        self.pipeline
            .get_or_init(|| {
                let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
                let module = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("layer"),
                    source: wgpu::ShaderSource::Wgsl(format!("{PRELUDE}\n{}", self.code).into()),
                });
                let layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("layer"),
                    bind_group_layouts: &[Some(&gpu.layout)],
                    ..Default::default()
                });
                let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("layer"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: wgpu::PipelineCompilationOptions::default(), buffers: &[] },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    }),
                    multiview_mask: None,
                    cache: None,
                });
                match pollster::block_on(scope.pop()) {
                    Some(error) => {
                        self.report(&format!("the shader does not compile, the layer is left out.\n{error}"));
                        None
                    }
                    None => Some(pipeline),
                }
            })
            .as_ref()
    }

    /// The layer at `time` seconds, `width` by `height` pixels. `None` without a GPU or
    /// when the shader does not compile.
    pub fn draw(&self, width: u32, height: u32, time: f32, voice: f32, music: f32) -> Option<ImageData<'static>> {
        let Some(gpu) = gpu() else {
            self.report("this machine has no GPU that wgpu can use, the layer is left out.");
            return None;
        };
        let pipeline = self.pipeline(gpu)?;
        let (width, height) = (width.clamp(1, 4096), height.clamp(1, 4096));

        let mut globals = [0.0f32; 24];
        globals[..5].copy_from_slice(&[width as f32, height as f32, time, voice, music]);
        globals[8..].copy_from_slice(&self.params);
        let bytes: Vec<u8> = globals.iter().flat_map(|value| value.to_le_bytes()).collect();
        let uniforms = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue.write_buffer(&uniforms, 0, &bytes);
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &gpu.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("layer"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // Rows in a buffer are padded to a multiple of 256 bytes.
        let row = width * 4;
        let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("layer"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) } },
            texture.size(),
        );
        let submission = gpu.queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let _ = gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: None });
        let mut rgba = vec![0u8; (row * height) as usize];
        if let Ok(Ok(())) = receiver.recv()
            && let Ok(mapped) = slice.get_mapped_range()
        {
            for (to, from) in rgba.chunks_exact_mut(row as usize).zip(mapped.chunks(padded as usize)) {
                to.copy_from_slice(&from[..row as usize]);
            }
        } else {
            self.report("the pixels could not be read back from the GPU.");
            return None;
        }

        static NEXT: AtomicU64 = AtomicU64::new(0);
        // A new id each time, so no cache keyed by it returns an earlier frame.
        let id = format!("openui-fframes:gpu:{}", NEXT.fetch_add(1, Ordering::Relaxed));
        Some(ImageData::new_from_raw_data(Arc::new(PreloadedImageData { data: Cow::Owned(rgba), width, height, id: id.clone() }), id, ImageMetadata { width, height }))
    }
}
