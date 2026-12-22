use crate::parallel;
use egui::{
    Color32, ColorImage, Context, CornerRadius, Id, Rect, Shape, Stroke, StrokeKind, TextureHandle,
    TextureId, TextureOptions, Ui, epaint::RectShape, pos2,
};

const CELL: usize = 16;
const ROWS: usize = 32;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub top: Color32,
    pub bottom: Color32,
    pub lights: [(Color32, f32); 4],
}

#[derive(Clone, Copy)]
pub struct Material {
    pub radius: f32,
    pub tint: (Color32, f32),
    pub rim: (Color32, f32),
    pub frosted: bool,
}

#[derive(Default)]
pub struct Scenery {
    painted: Option<([usize; 2], Palette)>,
    textures: Option<[TextureHandle; 2]>,
}

impl Scenery {
    pub fn show(&mut self, context: &Context, palette: &Palette) -> Shape {
        let screen = context.content_rect();
        let side = |points: f32| ((points * context.pixels_per_point()).round() as usize).max(1);
        let size = [side(screen.width()), side(screen.height())];
        if self.painted != Some((size, *palette)) {
            let [clear, frosted] = [false, true].map(|frosted| scene(size, palette, frosted));
            match &mut self.textures {
                Some([sharp, soft]) => {
                    sharp.set(clear, TextureOptions::NEAREST);
                    soft.set(frosted, TextureOptions::NEAREST);
                }
                None => {
                    self.textures = Some([
                        context.load_texture("clear", clear, TextureOptions::NEAREST),
                        context.load_texture("frosted", frosted, TextureOptions::NEAREST),
                    ]);
                }
            }
            self.painted = Some((size, *palette));
        }
        let Some([clear, frosted]) = &self.textures else {
            return Shape::Noop;
        };
        context.data_mut(|data| data.insert_temp(frosted_id(), frosted.id()));
        textured(context, screen, 0.0, clear.id())
    }
}

pub fn panel(context: &Context, rect: Rect, material: &Material) -> Shape {
    let (tint, strength) = material.tint;
    let (rim, rim_strength) = material.rim;
    let corners = CornerRadius::same(material.radius as u8);
    let stroke = Stroke::new(hairline(context), rim.gamma_multiply(rim_strength));
    let fill = RectShape::filled(rect, corners, tint.gamma_multiply(strength));
    let edge = RectShape::stroke(rect, corners, stroke, StrokeKind::Inside);
    let mut layers = Vec::with_capacity(3);
    if material.frosted
        && let Some(texture) = context.data(|data| data.get_temp::<TextureId>(frosted_id()))
    {
        layers.push(textured(context, rect, material.radius, texture));
    }
    layers.extend([fill.into(), edge.into()]);
    Shape::Vec(layers)
}

pub fn hairline(context: &Context) -> f32 {
    let scale = context.pixels_per_point();
    scale.round().max(1.0) / scale
}

pub fn paint(ui: &Ui, rect: Rect, material: &Material) {
    ui.painter().add(panel(ui.ctx(), rect, material));
}

fn textured(context: &Context, rect: Rect, radius: f32, texture: TextureId) -> Shape {
    let screen = context.content_rect();
    let place = |x: f32, y: f32| {
        pos2(
            (x - screen.left()) / screen.width(),
            (y - screen.top()) / screen.height(),
        )
    };
    let uv = Rect::from_min_max(
        place(rect.left(), rect.top()),
        place(rect.right(), rect.bottom()),
    );
    RectShape::filled(rect, CornerRadius::same(radius as u8), Color32::WHITE)
        .with_texture(texture, uv)
        .into()
}

fn frosted_id() -> Id {
    Id::unique("frosted")
}

struct Light {
    color: [f32; 3],
    strength: f32,
    center: [f32; 2],
    radius: f32,
    softness: f32,
    facing: [f32; 2],
}

impl Light {
    fn shine(&self, under: &mut [f32; 3], x: f32, y: f32) {
        let (dx, dy) = (x - self.center[0], y - self.center[1]);
        let reach = self.radius + self.softness * 0.5;
        let squared = dx * dx + dy * dy;
        if squared >= reach * reach {
            return;
        }
        let edge = (0.5 - (squared.sqrt() - self.radius) / self.softness).min(1.0);
        let facing = dx * self.facing[0] + dy * self.facing[1];
        let across = (facing / self.radius * 0.5 + 0.5).clamp(0.0, 1.0);
        let cover =
            edge * edge * (3.0 - 2.0 * edge) * (0.04 + 0.96 * across * across) * self.strength;
        for (under, color) in under.iter_mut().zip(self.color) {
            *under += (color - *under) * cover;
        }
    }
}

fn scene(size: [usize; 2], palette: &Palette, frosted: bool) -> ColorImage {
    let [width, height] = size;
    let (wide, high) = (width as f32, height as f32);
    let unit = (wide * high).sqrt();
    let crisp = if frosted { unit * 0.22 } else { 1.0 };
    let place = |index: usize, x, y, radius, softness, facing| {
        let (color, strength) = palette.lights[index];
        Light {
            color: channels(color),
            strength,
            center: [wide * x, high * y],
            radius: unit * radius,
            softness,
            facing,
        }
    };
    let haze = [
        place(0, 0.10, 0.10, 0.42, unit * 0.6, [-0.6, -0.8]),
        place(1, 0.98, 0.92, 0.46, unit * 0.6, [0.8, 0.6]),
    ];
    let orbs = [
        place(2, 0.76, 0.27, 0.30, crisp, [0.6, -0.8]),
        place(3, 0.36, 0.88, 0.24, crisp, [-0.8, 0.6]),
    ];
    let (top, bottom) = (channels(palette.top), channels(palette.bottom));
    let columns = width.div_ceil(CELL) + 1;
    let smooth = |x: f32, y: f32| {
        let down = (x * 0.35 + y) / (wide * 0.35 + high);
        let down = down * down * (3.0 - 2.0 * down);
        let mut color = [0, 1, 2].map(|i| top[i] + (bottom[i] - top[i]) * down);
        haze.iter().for_each(|light| light.shine(&mut color, x, y));
        if frosted {
            orbs.iter().for_each(|light| light.shine(&mut color, x, y));
        }
        color
    };
    let line = |row: usize| -> Vec<[f32; 3]> {
        (0..columns)
            .map(|column| smooth((column * CELL) as f32, (row * CELL) as f32))
            .collect()
    };

    let mut pixels: Vec<Color32> = bytemuck::zeroed_vec(width * height);
    let bands = pixels.chunks_mut(width * ROWS).enumerate().collect();
    parallel::for_each(bands, |(band, pixels): (usize, &mut [Color32])| {
        for (index, row) in pixels.chunks_mut(width * CELL).enumerate() {
            let first = band * ROWS / CELL + index;
            let (above, below) = (line(first), line(first + 1));
            for (offset, pixels) in row.chunks_mut(width).enumerate() {
                let y = first * CELL + offset;
                let down = (offset as f32 + 0.5) / CELL as f32;
                let mix = |column: usize| {
                    [0, 1, 2]
                        .map(|i| above[column][i] + (below[column][i] - above[column][i]) * down)
                };
                let mut right = mix(0);
                for (column, pixels) in pixels.chunks_mut(CELL).enumerate() {
                    let left = right;
                    right = mix(column + 1);
                    for (offset, pixel) in pixels.iter_mut().enumerate() {
                        let x = column * CELL + offset;
                        let across = (offset as f32 + 0.5) / CELL as f32;
                        let mut color = [0, 1, 2].map(|i| left[i] + (right[i] - left[i]) * across);
                        if !frosted {
                            for light in &orbs {
                                light.shine(&mut color, x as f32 + 0.5, y as f32 + 0.5);
                            }
                        }
                        let noise = noise(x, y);
                        let [r, g, b] = color.map(|value| (value + noise) as u8);
                        *pixel = Color32::from_rgb(r, g, b);
                    }
                }
            }
        }
    });
    ColorImage::new(size, pixels)
}

fn channels(color: Color32) -> [f32; 3] {
    [color.r(), color.g(), color.b()].map(f32::from)
}

fn noise(x: usize, y: usize) -> f32 {
    (52.982_918 * (0.067_110_56 * x as f32 + 0.005_837_15 * y as f32).fract()).fract()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Look;

    #[test]
    fn scene_fills_every_size_without_bands_or_seams() {
        let palette = Look::new(1.0).palette;
        for size in [[1, 1], [17, 33], [640, 401]] {
            for frosted in [false, true] {
                let image = scene(size, &palette, frosted);
                assert_eq!(image.resolution(), size);
                assert!(image.pixels().iter().all(|pixel| pixel.a() == 255));
            }
        }
        let image = scene([640, 401], &palette, true);
        for (above, below) in image.pixels().iter().zip(&image.pixels()[640..]) {
            assert!(above.g().abs_diff(below.g()) <= 4);
        }
        for row in image.pixels().chunks(640) {
            for pair in row.windows(2) {
                assert!(pair[0].g().abs_diff(pair[1].g()) <= 4);
            }
        }
    }
}
