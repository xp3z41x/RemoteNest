use crate::raster::Raster;
use egui::{ClippedPrimitive, TexturesDelta};
use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wgpu::{DeviceType, TextureFormat};

const FORMAT: TextureFormat = TextureFormat::Bgra8Unorm;
const CPU_TEXTURE_SIDE: usize = 16384;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rendering {
    #[default]
    Cpu,
    Gpu,
}

impl Rendering {
    pub const ALL: [Self; 2] = [Self::Cpu, Self::Gpu];

    pub fn label(self) -> String {
        match self {
            Self::Cpu => t!("settings.cpu"),
            Self::Gpu => t!("settings.gpu"),
        }
        .into()
    }
}

pub struct Frame<'a> {
    pub size: [u32; 2],
    pub pixels_per_point: f32,
    pub primitives: &'a [ClippedPrimitive],
    pub textures: &'a TexturesDelta,
}

pub enum Canvas {
    Gpu(Box<Gpu>),
    Cpu(Raster),
}

impl Canvas {
    pub fn new(rendering: Rendering) -> Self {
        if rendering == Rendering::Cpu {
            return Self::Cpu(Raster::default());
        }
        Gpu::new().map_or_else(
            || Self::Cpu(Raster::default()),
            |gpu| Self::Gpu(Box::new(gpu)),
        )
    }

    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Gpu(gpu) => Some(&gpu.name),
            Self::Cpu(_) => None,
        }
    }

    pub fn max_side(&self) -> usize {
        match self {
            Self::Gpu(gpu) => gpu.device.limits().max_texture_dimension_2d as usize,
            Self::Cpu(_) => CPU_TEXTURE_SIDE,
        }
    }

    pub fn paint(&mut self, frame: &Frame<'_>, show: impl FnOnce(&[u8], u32)) -> Result<(), Lost> {
        match self {
            Self::Gpu(gpu) => {
                let paint = AssertUnwindSafe(|| gpu.paint(frame, show));
                catch_unwind(paint).unwrap_or(Err(Lost))
            }
            Self::Cpu(raster) => {
                let size = frame.size.map(|side| side as usize);
                let Frame {
                    pixels_per_point,
                    primitives,
                    textures,
                    ..
                } = *frame;
                let pixels = raster.paint(size, pixels_per_point, primitives, textures);
                show(bytemuck::cast_slice(pixels), frame.size[0] * 4);
                Ok(())
            }
        }
    }
}

#[derive(Debug)]
pub struct Lost;

pub struct Gpu {
    name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    target: Option<Target>,
    lost: Arc<AtomicBool>,
}

struct Target {
    size: [u32; 2],
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    pixels: wgpu::Buffer,
    stride: u32,
}

impl Gpu {
    fn new() -> Option<Self> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::DX12;
        descriptor.flags = wgpu::InstanceFlags::empty();
        let instance = wgpu::Instance::new(descriptor);
        let mut adapters: Vec<_> =
            pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12));
        adapters.retain(|adapter| adapter.get_info().device_type != DeviceType::Cpu);
        adapters.sort_by_key(|adapter| adapter.get_info().device_type != DeviceType::IntegratedGpu);
        adapters.iter().find_map(Self::open)
    }

    fn open(adapter: &wgpu::Adapter) -> Option<Self> {
        let request = adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        });
        let (device, queue) = pollster::block_on(request).ok()?;
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Relaxed));
        let flag = lost.clone();
        device.on_uncaptured_error(Arc::new(move |_| flag.store(true, Ordering::Relaxed)));
        Some(Self {
            name: adapter.get_info().name,
            renderer: Renderer::new(
                &device,
                FORMAT,
                RendererOptions {
                    dithering: false,
                    ..Default::default()
                },
            ),
            target: None,
            device,
            queue,
            lost,
        })
    }

    fn paint(&mut self, frame: &Frame<'_>, show: impl FnOnce(&[u8], u32)) -> Result<(), Lost> {
        if self.lost.load(Ordering::Relaxed) {
            return Err(Lost);
        }
        let Self {
            device,
            queue,
            renderer,
            ..
        } = self;
        let target = match &mut self.target {
            Some(target) if target.size == frame.size => target,
            target => target.insert(Target::new(device, frame.size)),
        };
        for (id, deltas) in &frame.textures.set {
            for delta in deltas.iter() {
                renderer.update_texture(device, queue, *id, delta);
            }
        }
        let screen = ScreenDescriptor {
            size_in_pixels: frame.size,
            pixels_per_point: frame.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.update_buffers(device, queue, &mut encoder, frame.primitives, &screen);
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        renderer.render(&mut pass, frame.primitives, &screen);
        drop(pass);
        encoder.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.pixels,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.stride),
                    rows_per_image: None,
                },
            },
            target.texture.size(),
        );
        queue.submit([encoder.finish()]);
        for id in &frame.textures.free {
            renderer.free_texture(id);
        }

        let slice = target.pixels.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let finished = device.poll(wgpu::PollType::wait_indefinitely());
        if finished.is_err() || self.lost.load(Ordering::Relaxed) {
            return Err(Lost);
        }
        let pixels = slice.get_mapped_range().map_err(|_| Lost)?;
        show(&pixels, target.stride);
        drop(pixels);
        target.pixels.unmap();
        Ok(())
    }
}

impl Target {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let [width, height] = size;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        Self {
            size,
            view: texture.create_view(&Default::default()),
            texture,
            pixels: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(stride) * u64::from(height),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            stride,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        glass::{self, Scenery},
        theme::{self, Look},
    };
    use egui::{Context, LayerId, RawInput, Rect, pos2, vec2};

    const SIZE: [u32; 2] = [500, 333];

    fn draw(canvas: &mut Canvas, context: &Context, scenery: &mut Scenery) -> Vec<u8> {
        let look = Look::new(1.0);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 333.0));
        let mut textures = TexturesDelta::default();
        let mut output = Vec::new();
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let full = context.run_ui(input, |ui| {
                let scene = scenery.show(ui.ctx(), &look.palette);
                ui.ctx().layer_painter(LayerId::background()).add(scene);
                let card = Rect::from_min_max(pos2(20.3, 20.6), pos2(460.0, 300.0));
                glass::paint(ui, card, &look.surface);
                glass::paint(ui, card.shrink(60.0), &look.primary);
                ui.label("The quick brown fox");
            });
            textures.append(full.textures_delta);
            let frame = Frame {
                size: SIZE,
                pixels_per_point: 1.0,
                primitives: &context.tessellate(full.shapes, 1.0),
                textures: &textures,
            };
            output.clear();
            let painted = canvas.paint(&frame, |pixels, stride| {
                for row in pixels.chunks(stride as usize) {
                    output.extend_from_slice(&row[..SIZE[0] as usize * 4]);
                }
            });
            textures.clear();
            if painted.is_err() {
                return Vec::new();
            }
        }
        output
    }

    fn picture(canvas: &mut Canvas) -> Vec<u8> {
        let context = Context::default();
        theme::install(&context);
        draw(canvas, &context, &mut Scenery::default())
    }

    #[test]
    fn processor_and_graphics_card_draw_the_same_picture() {
        let processor = picture(&mut Canvas::new(Rendering::Cpu));
        assert_eq!(processor.len(), 500 * 333 * 4);
        let mut canvas = Canvas::new(Rendering::Gpu);
        if matches!(canvas, Canvas::Cpu(_)) {
            return;
        }
        let card = picture(&mut canvas);
        let differences = processor.iter().zip(&card).map(|(a, b)| a.abs_diff(*b));
        let visible = differences
            .clone()
            .filter(|&difference| difference > 1)
            .count();
        let worst = differences.max();
        assert!(visible < 200, "{visible} values differ, worst {worst:?}");
    }

    #[test]
    fn a_lost_graphics_card_is_noticed() {
        let mut canvas = Canvas::new(Rendering::Gpu);
        let Canvas::Gpu(gpu) = &canvas else {
            return;
        };
        gpu.device.destroy();
        assert!(picture(&mut canvas).is_empty());
    }
}
