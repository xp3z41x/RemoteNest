use crate::parallel;
use egui::{
    ClippedPrimitive, Color32, ImageData, Rect, TextureFilter, TextureId, TexturesDelta,
    epaint::{ImageDelta, Primitive, Vertex},
};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

const BAND: usize = 32;

#[derive(Default)]
pub struct Raster {
    size: [usize; 2],
    pixels: Vec<u32>,
    bands: Vec<u64>,
    textures: HashMap<TextureId, Image>,
}

struct Image {
    size: [usize; 2],
    pixels: Vec<u32>,
    is_smooth: bool,
    version: u64,
}

struct Triangle<'a> {
    corners: [Corner; 3],
    clip: [usize; 4],
    image: &'a Image,
    hash: u64,
}

#[derive(Clone, Copy)]
struct Corner {
    x: f32,
    y: f32,
    values: [f32; 6],
}

struct Slope {
    start: [f32; 6],
    across: [f32; 6],
    down: [f32; 6],
}

impl Raster {
    pub fn paint(
        &mut self,
        size: [usize; 2],
        pixels_per_point: f32,
        primitives: &[ClippedPrimitive],
        textures: &TexturesDelta,
    ) -> &[u32] {
        for (&id, deltas) in &textures.set {
            for delta in deltas.iter() {
                self.load(id, delta);
            }
        }
        if self.size != size {
            self.size = size;
            self.pixels = vec![0; size[0] * size[1]];
            self.bands = vec![0; size[1].div_ceil(BAND)];
        }

        let triangles = triangles(&self.textures, size, primitives, pixels_per_point);
        let mut lists = vec![Vec::new(); self.bands.len()];
        for triangle in &triangles {
            let [_, top, _, bottom] = triangle.clip;
            if top < bottom {
                for list in &mut lists[top / BAND..=(bottom - 1) / BAND] {
                    list.push(triangle);
                }
            }
        }
        let mut stale = Vec::new();
        let rows = self.pixels.chunks_mut(size[0] * BAND);
        for (index, ((list, known), pixels)) in
            lists.into_iter().zip(&mut self.bands).zip(rows).enumerate()
        {
            let mut hasher = DefaultHasher::new();
            list.iter()
                .for_each(|triangle| triangle.hash.hash(&mut hasher));
            let hash = hasher.finish();
            if std::mem::replace(known, hash) != hash {
                stale.push((index * BAND, list, pixels));
            }
        }
        parallel::for_each(stale, |(top, list, pixels)| {
            pixels.fill(0xFF00_0000);
            for triangle in list {
                triangle.fill(pixels, size[0], top);
            }
        });

        for id in &textures.free {
            self.textures.remove(id);
        }
        &self.pixels
    }

    fn load(&mut self, id: TextureId, delta: &ImageDelta) {
        let ImageData::Color(source) = &delta.image;
        let convert = |color: &Color32| {
            let [r, g, b, a] = color.to_array();
            u32::from_le_bytes([b, g, r, a])
        };
        let [width, height] = source.resolution();
        match (delta.pos, self.textures.get_mut(&id)) {
            (Some([left, top]), Some(image)) => {
                for (row, line) in source.pixels().chunks(width.max(1)).enumerate() {
                    let start = (top + row) * image.size[0] + left;
                    let target = &mut image.pixels[start..start + width];
                    for (target, color) in target.iter_mut().zip(line) {
                        *target = convert(color);
                    }
                }
                image.version += 1;
            }
            (Some(_), None) => {}
            (None, known) => {
                let version = known.map_or(0, |image| image.version + 1);
                let mut pixels = vec![0; width * height];
                let chunk = (width * BAND).max(1);
                let parts = pixels.chunks_mut(chunk).zip(source.pixels().chunks(chunk));
                parallel::for_each(parts.collect(), |(target, colors)| {
                    for (target, color) in target.iter_mut().zip(colors) {
                        *target = convert(color);
                    }
                });
                let image = Image {
                    size: source.resolution(),
                    pixels,
                    is_smooth: delta.options.magnification == TextureFilter::Linear,
                    version,
                };
                self.textures.insert(id, image);
            }
        }
    }
}

impl Corner {
    fn new(vertex: &Vertex, scale: f32, [width, height]: [usize; 2]) -> Self {
        let [r, g, b, a] = vertex.color.to_array().map(f32::from);
        Self {
            x: vertex.pos.x * scale,
            y: vertex.pos.y * scale,
            values: [
                b,
                g,
                r,
                a,
                vertex.uv.x * width as f32,
                vertex.uv.y * height as f32,
            ],
        }
    }
}

impl Triangle<'_> {
    fn fill(&self, pixels: &mut [u32], width: usize, top: usize) {
        let mut corners = self.corners;
        corners.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        let [high, middle, low] = corners;
        let Some(slope) = Slope::new(&corners) else {
            return;
        };
        let is_plain = [middle, low]
            .iter()
            .all(|corner| corner.values[..4] == high.values[..4]);
        let is_flat = [middle, low]
            .iter()
            .all(|corner| corner.values[4..] == high.values[4..]);
        let [left, first, right, last] = self.clip;
        for y in first.max(top)..last.min(top + pixels.len() / width) {
            let middle_y = y as f32 + 0.5;
            let short = if middle_y < middle.y {
                cross(&high, &middle, middle_y)
            } else {
                cross(&middle, &low, middle_y)
            };
            let long = cross(&high, &low, middle_y);
            let edge = |x: f32| (x - 0.5).ceil().max(0.0) as usize;
            let start = edge(short.min(long)).max(left);
            let end = edge(short.max(long)).min(right);
            if start >= end {
                continue;
            }
            let row = &mut pixels[(y - top) * width..][start..end];
            let begin = slope.at(start as f32 + 0.5, middle_y);
            match (is_plain, is_flat) {
                (true, true) => {
                    let texel = self.image.sample(begin[4], begin[5]);
                    let color = multiply(pack(&begin), texel);
                    if color >> 24 == 255 {
                        row.fill(color);
                    } else if color != 0 {
                        row.iter_mut()
                            .for_each(|pixel| *pixel = over(color, *pixel));
                    }
                }
                (false, true) => {
                    let texel = self.image.sample(begin[4], begin[5]);
                    let mut values = begin;
                    for pixel in row {
                        *pixel = over(multiply(pack(&values), texel), *pixel);
                        slope.step(&mut values);
                    }
                }
                (true, false) if !self.image.is_smooth && slope.is_unscaled() => {
                    let color = pack(&begin);
                    let line = self.image.line(begin[4], begin[5], row.len());
                    if color == u32::MAX && line.len() == row.len() {
                        row.copy_from_slice(line);
                    } else {
                        for (pixel, &texel) in row.iter_mut().zip(line) {
                            *pixel = over(multiply(color, texel), *pixel);
                        }
                    }
                }
                (_, false) => {
                    let mut values = begin;
                    for pixel in row {
                        let texel = self.image.sample(values[4], values[5]);
                        if texel != 0 {
                            *pixel = over(multiply(pack(&values), texel), *pixel);
                        }
                        slope.step(&mut values);
                    }
                }
            }
        }
    }
}

impl Slope {
    fn new([a, b, c]: &[Corner; 3]) -> Option<Self> {
        let (bx, by, cx, cy) = (b.x - a.x, b.y - a.y, c.x - a.x, c.y - a.y);
        let area = bx * cy - cx * by;
        if area.abs() < 1e-6 {
            return None;
        }
        let across = std::array::from_fn(|i| {
            ((b.values[i] - a.values[i]) * cy - (c.values[i] - a.values[i]) * by) / area
        });
        let down = std::array::from_fn(|i| {
            ((c.values[i] - a.values[i]) * bx - (b.values[i] - a.values[i]) * cx) / area
        });
        let start = std::array::from_fn(|i: usize| {
            let (across, down): (&[f32; 6], &[f32; 6]) = (&across, &down);
            a.values[i] - across[i] * a.x - down[i] * a.y
        });
        Some(Self {
            start,
            across,
            down,
        })
    }

    fn at(&self, x: f32, y: f32) -> [f32; 6] {
        std::array::from_fn(|i| self.start[i] + self.across[i] * x + self.down[i] * y)
    }

    fn step(&self, values: &mut [f32; 6]) {
        for (value, across) in values.iter_mut().zip(self.across) {
            *value += across;
        }
    }

    fn is_unscaled(&self) -> bool {
        (self.across[4] - 1.0).abs() < 1e-3 && self.across[5].abs() < 1e-3
    }
}

impl Image {
    fn line(&self, u: f32, v: f32, length: usize) -> &[u32] {
        let [width, height] = self.size;
        let row = (v.max(0.0) as usize).min(height - 1) * width;
        let start = (u.max(0.0) as usize).min(width - 1);
        &self.pixels[row + start..row + (start + length).min(width)]
    }

    fn sample(&self, u: f32, v: f32) -> u32 {
        let [width, height] = self.size;
        let texel = |x: i32, y: i32| {
            let x = x.clamp(0, width as i32 - 1) as usize;
            let y = y.clamp(0, height as i32 - 1) as usize;
            self.pixels[y * width + x]
        };
        if !self.is_smooth {
            return texel(u.floor() as i32, v.floor() as i32);
        }
        let (u, v) = (u - 0.5 + 1e-3, v - 0.5 + 1e-3);
        let (x, y) = (u.floor(), v.floor());
        let (across, down) = (u - x, v - y);
        let (x, y) = (x as i32, y as i32);
        let near = texel(x, y);
        if across < 4e-3 && down < 4e-3 {
            return near;
        }
        let blend = |a: u32, b: u32, amount: f32| {
            let amount = (amount * 256.0) as u32;
            mix(a, b, amount)
        };
        let above = blend(near, texel(x + 1, y), across);
        let below = blend(texel(x, y + 1), texel(x + 1, y + 1), across);
        blend(above, below, down)
    }
}

fn triangles<'a>(
    textures: &'a HashMap<TextureId, Image>,
    size: [usize; 2],
    primitives: &[ClippedPrimitive],
    scale: f32,
) -> Vec<Triangle<'a>> {
    let mut triangles = Vec::new();
    for ClippedPrimitive {
        clip_rect,
        primitive,
    } in primitives
    {
        let Primitive::Mesh(mesh) = primitive else {
            continue;
        };
        let Some(image) = textures.get(&mesh.texture_id) else {
            continue;
        };
        let clip = clipped(*clip_rect, size, scale);
        let mut seed = DefaultHasher::new();
        (clip, mesh.texture_id, image.version).hash(&mut seed);
        for corners in mesh.indices.as_chunks::<3>().0 {
            let corners = corners.map(|index| mesh.vertices[index as usize]);
            let mut hasher = seed.clone();
            for corner in &corners {
                let place = [corner.pos.x, corner.pos.y, corner.uv.x, corner.uv.y];
                (place.map(f32::to_bits), corner.color).hash(&mut hasher);
            }
            let corners = corners.map(|vertex| Corner::new(&vertex, scale, image.size));
            let reach = |pick: fn(f32, f32) -> f32, axis: fn(&Corner) -> f32| {
                let far = pick(
                    pick(axis(&corners[0]), axis(&corners[1])),
                    axis(&corners[2]),
                );
                (far - 0.5).ceil().max(0.0) as usize
            };
            let clip = [
                clip[0].max(reach(f32::min, |corner| corner.x)),
                clip[1].max(reach(f32::min, |corner| corner.y)),
                clip[2].min(reach(f32::max, |corner| corner.x)),
                clip[3].min(reach(f32::max, |corner| corner.y)),
            ];
            if clip[0] < clip[2] && clip[1] < clip[3] {
                triangles.push(Triangle {
                    corners,
                    clip,
                    image,
                    hash: hasher.finish(),
                });
            }
        }
    }
    triangles
}

fn clipped(rect: Rect, [width, height]: [usize; 2], scale: f32) -> [usize; 4] {
    let side = |value: f32, limit: usize| (value * scale).round().clamp(0.0, limit as f32) as usize;
    [
        side(rect.min.x, width),
        side(rect.min.y, height),
        side(rect.max.x, width),
        side(rect.max.y, height),
    ]
}

fn cross(from: &Corner, to: &Corner, y: f32) -> f32 {
    let height = to.y - from.y;
    if height <= 0.0 {
        return from.x;
    }
    from.x + (to.x - from.x) * ((y - from.y) / height)
}

fn pack(values: &[f32; 6]) -> u32 {
    let [b, g, r, a, ..] = values.map(|value| (value + 0.5) as u8);
    u32::from_le_bytes([b, g, r, a])
}

fn mix(from: u32, to: u32, amount: u32) -> u32 {
    let pair =
        |from: u32, to: u32| (from & 0x00FF_00FF) * (256 - amount) + (to & 0x00FF_00FF) * amount;
    (pair(from, to) >> 8 & 0x00FF_00FF) | (pair(from >> 8, to >> 8) & 0xFF00_FF00)
}

fn multiply(left: u32, right: u32) -> u32 {
    if left == u32::MAX {
        return right;
    }
    if right == u32::MAX {
        return left;
    }
    let (left, right) = (left.to_le_bytes(), right.to_le_bytes());
    u32::from_le_bytes(std::array::from_fn(|i| {
        ((u32::from(left[i]) * u32::from(right[i]) + 127) / 255) as u8
    }))
}

fn over(color: u32, under: u32) -> u32 {
    let rest = 255 - (color >> 24);
    if rest == 0 {
        return color;
    }
    let scale = |pair: u32| {
        let product = pair * rest + 0x0080_0080;
        (product + ((product >> 8) & 0x00FF_00FF)) >> 8 & 0x00FF_00FF
    };
    let even = scale(under & 0x00FF_00FF);
    let odd = scale(under >> 8 & 0x00FF_00FF) << 8;
    add(color, even | odd)
}

fn add(left: u32, right: u32) -> u32 {
    let (left, right) = (left.to_le_bytes(), right.to_le_bytes());
    u32::from_le_bytes(std::array::from_fn(|i| left[i].saturating_add(right[i])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{ColorImage, Mesh, TextureOptions, epaint::ImageDelta, pos2, vec2};

    const WHITE: TextureId = TextureId::Managed(0);

    fn white() -> TexturesDelta {
        let image = ColorImage::filled([4, 4], Color32::WHITE);
        let mut delta = TexturesDelta::default();
        let image = ImageDelta::full(image, TextureOptions::LINEAR);
        delta.set.insert(WHITE, vec![image].into());
        delta
    }

    fn paint<'a>(
        raster: &'a mut Raster,
        size: [usize; 2],
        scale: f32,
        primitives: &[ClippedPrimitive],
    ) -> &'a [u32] {
        let mut textures = if raster.textures.is_empty() {
            white()
        } else {
            TexturesDelta::default()
        };
        raster.paint(size, scale, primitives, &textures);
        textures.clear();
        &raster.pixels
    }

    fn mesh(build: impl FnOnce(&mut Mesh)) -> ClippedPrimitive {
        let mut mesh = Mesh::with_texture(WHITE);
        build(&mut mesh);
        ClippedPrimitive {
            clip_rect: Rect::EVERYTHING,
            primitive: Primitive::Mesh(mesh),
        }
    }

    #[test]
    fn neighbouring_triangles_cover_each_pixel_once() {
        let half = Color32::from_black_alpha(128);
        let fan = mesh(|mesh| {
            let center = pos2(40.3, 40.7);
            for index in 0..23u32 {
                let angle = |index: u32| index as f32 / 23.0 * std::f32::consts::TAU;
                let first = mesh.vertices.len() as u32;
                for place in [
                    center,
                    center + vec2(angle(index).cos(), angle(index).sin()) * 300.0,
                    center
                        + vec2(angle((index + 1) % 23).cos(), angle((index + 1) % 23).sin())
                            * 300.0,
                ] {
                    mesh.vertices.push(Vertex {
                        pos: place,
                        uv: pos2(0.5, 0.5),
                        color: half,
                    });
                }
                mesh.add_triangle(first, first + 1, first + 2);
            }
        });
        let back = mesh(|mesh| {
            mesh.add_colored_rect(
                Rect::from_min_size(pos2(0.0, 0.0), vec2(90.0, 90.0)),
                Color32::WHITE,
            );
        });
        let mut raster = Raster::default();
        let pixels = paint(&mut raster, [80, 80], 1.0, &[back, fan]);
        assert!(
            pixels.iter().all(|&pixel| pixel == 0xFF7F_7F7F),
            "{:x}",
            pixels[0]
        );
    }

    #[test]
    fn unchanged_bands_are_kept_and_changes_are_drawn() {
        let square = |top: f32, color| {
            mesh(|mesh| {
                let rect = Rect::from_min_size(pos2(0.0, top), vec2(8.0, 8.0));
                mesh.add_colored_rect(rect, color);
            })
        };
        let mut raster = Raster::default();
        paint(&mut raster, [8, 96], 1.0, &[square(0.0, Color32::RED)]);
        raster.pixels[8 * 70] = 7;
        let scene = [square(0.0, Color32::RED), square(40.0, Color32::GREEN)];
        let pixels = paint(&mut raster, [8, 96], 1.0, &scene);
        assert_eq!(pixels[0], 0xFFFF_0000);
        assert_eq!(pixels[8 * 41], 0xFF00_FF00);
        assert_eq!(pixels[8 * 70], 7);
    }

    #[test]
    fn clipping_scaling_and_odd_shapes_stay_inside() {
        let mut shape = mesh(|mesh| {
            let rect = Rect::from_min_max(pos2(-1e6, -50.0), pos2(1e6, 1e6));
            mesh.add_colored_rect(rect, Color32::BLUE);
        });
        shape.clip_rect = Rect::from_min_max(pos2(1.0, 1.0), pos2(2.0, 500.0));
        let mut raster = Raster::default();
        let pixels = paint(&mut raster, [10, 10], 2.0, &[shape]);
        let blue = pixels.iter().filter(|&&pixel| pixel == 0xFF00_00FF).count();
        assert_eq!(blue, 2 * 8);
    }

    #[test]
    fn blending_matches_exact_arithmetic() {
        for alpha in [0u32, 1, 100, 128, 254, 255] {
            for under in [0u32, 1, 77, 200, 255] {
                let exact = (f64::from(under) * f64::from(255 - alpha) / 255.0).round() as u32;
                let result = over(alpha << 24, 0xFF00_0000 | under);
                assert!((result & 0xFF).abs_diff(exact) <= 1);
                assert_eq!(result >> 24, 255);
            }
        }
    }
}
