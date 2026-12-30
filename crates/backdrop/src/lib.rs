//! Blurs or replaces what is behind someone in front of the camera. All of it happens on this computer.
//! Google's selfie segmentation model says which parts of a picture belong to a person. It only needs a dozen
//! simple steps, so it runs here without a library for such models.
//!
//! This is a crate of its own because it computes a lot for each picture: it is optimized for speed, the app for size.
use anyhow::{Context, Result, bail};

/// The model looks at pictures of this size.
const SIDE: usize = 256;

/// Google's MediaPipe selfie segmenter, version of 2023. Apache License 2.0.
static MODEL: &[u8] = include_bytes!("../../../assets/selfie_segmenter.tflite");

/// Reads the model's file, which is a FlatBuffer: tables that point at their fields.
struct File<'a>(&'a [u8]);

impl File<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N]> { Ok(self.0.get(at..at.checked_add(N).context("model")?).context("the model is damaged")?.try_into()?) }
    fn number(&self, at: usize) -> Result<usize> { Ok(u32::from_le_bytes(self.bytes(at)?) as usize) }
    fn follow(&self, at: usize) -> Result<usize> { Ok(at + self.number(at)?) }
    fn field(&self, table: usize, index: usize) -> Result<Option<usize>> {
        let layout = table.checked_add_signed(-(i32::from_le_bytes(self.bytes(table)?) as isize)).context("the model is damaged")?;
        let place = 4 + 2 * index;
        if place + 2 > usize::from(u16::from_le_bytes(self.bytes(layout)?)) { return Ok(None); }
        Ok(Some(usize::from(u16::from_le_bytes(self.bytes(layout + place)?))).filter(|o| *o > 0).map(|o| table + o))
    }
    /// Where the entries of a list are. Each is four bytes long.
    fn list(&self, table: usize, index: usize) -> Result<Vec<usize>> {
        let Some(at) = self.field(table, index)? else { return Ok(Vec::new()) };
        let start = self.follow(at)?;
        let count = self.number(start)?;
        if count > self.0.len() / 4 { bail!("the model is damaged"); }
        Ok((0..count).map(|i| start + 4 + 4 * i).collect())
    }
    fn numbers(&self, table: usize, index: usize) -> Result<Vec<usize>> { self.list(table, index)?.into_iter().map(|p| self.number(p)).collect() }
    fn small(&self, table: usize, index: usize) -> Result<usize> { Ok(match self.field(table, index)? { Some(at) => usize::from(self.bytes::<1>(at)?[0]), None => 0 }) }
}

fn half(bits: u16) -> f32 {
    let (sign, exponent, fraction) = (if bits >> 15 == 1 { -1.0 } else { 1.0 }, i32::from(bits >> 10 & 31), f32::from(bits & 1023));
    sign * if exponent == 0 { fraction * 2f32.powi(-24) } else { (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15) }
}

/// Height, width and depth.
type Shape = (usize, usize, usize);

enum Step {
    /// Weights by row, column, what goes in and what comes out.
    Mix { weights: Vec<f32>, bias: Vec<f32>, size: (usize, usize), stride: usize },
    /// The same, but every layer stays to itself.
    Each { weights: Vec<f32>, bias: Vec<f32>, size: (usize, usize), stride: usize },
    /// Every point becomes several.
    Spread { weights: Vec<f32>, bias: f32, stride: usize },
    Average, Add, Scale, Enlarge, Rectify, HardSwish, Logistic,
}

struct Net { steps: Vec<(Step, Vec<usize>, usize)>, shapes: Vec<Shape>, input: usize, output: usize, values: Vec<Vec<f32>> }

impl Net {
    fn read(data: &[u8]) -> Result<Self> {
        let file = File(data);
        let model = file.follow(0)?;
        let codes: Vec<usize> = file.list(model, 1)?.into_iter().map(|p| { let t = file.follow(p)?; Ok(file.small(t, 0)?.max(match file.field(t, 3)? { Some(at) => file.number(at)?, None => 0 })) }).collect::<Result<_>>()?;
        let buffers = file.list(model, 4)?;
        let graph = file.follow(*file.list(model, 2)?.first().context("the model is empty")?)?;
        let (mut sizes, mut held) = (Vec::new(), Vec::new());
        for at in file.list(graph, 0)? {
            let tensor = file.follow(at)?;
            sizes.push(file.numbers(tensor, 0)?);
            let buffer = match file.field(tensor, 2)? { Some(at) => file.number(at)?, None => 0 };
            // Weights are stored in half precision.
            let weights = if buffer > 0 && file.small(tensor, 1)? == 1 {
                let table = file.follow(*buffers.get(buffer).context("the model is damaged")?)?;
                match file.field(table, 0)? {
                    Some(at) => { let start = file.follow(at)?; let long = file.number(start)?; data.get(start + 4..start + 4 + long).context("the model is damaged")?.as_chunks::<2>().0.iter().map(|b| half(u16::from_le_bytes(*b))).collect() }
                    None => Vec::new(),
                }
            } else { Vec::new() };
            held.push(weights);
        }
        let shape = |size: &[usize]| match size { [1, h, w, d] => (*h, *w, *d), _ => (0, 0, 0) };
        let mut steps = Vec::new();
        for at in file.list(graph, 3)? {
            let table = file.follow(at)?;
            let code = *codes.get(match file.field(table, 0)? { Some(at) => file.number(at)?, None => 0 }).context("the model is damaged")?;
            let (inputs, output) = (file.numbers(table, 1)?, *file.numbers(table, 2)?.first().context("the model is damaged")?);
            if inputs.iter().chain([&output]).any(|i| *i >= sizes.len()) { bail!("the model is damaged"); }
            let options = match file.field(table, 4)? { Some(at) => Some(file.follow(at)?), None => None };
            let stride = || Ok::<_, anyhow::Error>(match options { Some(o) => match file.field(o, 1)? { Some(at) => file.number(at)?, None => 1 }, None => 1 });
            let step = match code {
                // From half to full precision, which has happened already.
                6 => { held[output] = std::mem::take(&mut held[inputs[0]]); continue; }
                3 | 4 | 32 => {
                    let (bias, weights) = (std::mem::take(&mut held[inputs[2]]), std::mem::take(&mut held[inputs[1]]));
                    let [out, rows, columns, into] = sizes[inputs[1]][..] else { bail!("the model is damaged") };
                    if weights.len() != out * rows * columns * into { bail!("the model is damaged"); }
                    match code {
                        3 => {
                            let mut turned = vec![0.0; weights.len()];
                            for o in 0..out { for place in 0..rows * columns { for i in 0..into { turned[(place * into + i) * out + o] = weights[(o * rows * columns + place) * into + i]; } } }
                            Step::Mix { weights: turned, bias, size: (rows, columns), stride: stride()? }
                        }
                        4 => Step::Each { weights, bias, size: (rows, columns), stride: stride()? },
                        _ => { if out != 1 || rows != columns { bail!("the model has changed"); } Step::Spread { weights, bias: bias[0], stride: rows } }
                    }
                }
                0 => Step::Add, 1 => Step::Average, 14 => Step::Logistic, 18 => Step::Scale, 19 => Step::Rectify, 23 => Step::Enlarge, 117 => Step::HardSwish,
                other => bail!("the model needs an unknown step ({other})"),
            };
            let used = if matches!(step, Step::Add | Step::Scale) { 2 } else { 1 };
            steps.push((step, inputs[..used].to_vec(), output));
        }
        let shapes: Vec<Shape> = sizes.iter().map(|s| shape(s)).collect();
        let (input, output) = (*file.numbers(graph, 1)?.first().context("the model is damaged")?, *file.numbers(graph, 2)?.first().context("the model is damaged")?);
        if shapes[input] != (SIDE, SIDE, 3) || shapes[output] != (SIDE, SIDE, 1) { bail!("the model has changed"); }
        Ok(Self { steps, values: vec![Vec::new(); shapes.len()], shapes, input, output })
    }

    /// Takes colours from 0 to 1, row by row, and says for each point how surely it is part of a person.
    fn run(&mut self, picture: Vec<f32>) -> &[f32] {
        self.values[self.input] = picture;
        for (step, inputs, output) in &self.steps {
            let mut out = std::mem::take(&mut self.values[*output]);
            let (from, to) = (self.shapes[inputs[0]], self.shapes[*output]);
            out.clear();
            out.resize(to.0 * to.1 * to.2, 0.0);
            step.run(&self.values[inputs[0]], inputs.get(1).map(|i| &self.values[*i][..]), from, to, &mut out);
            self.values[*output] = out;
        }
        &self.values[self.output]
    }
}

/// Which row or column a filter starts at, so that its middle is over the point.
fn before(from: usize, to: usize, size: usize, stride: usize) -> usize { ((to - 1) * stride + size).saturating_sub(from) / 2 }

impl Step {
    fn run(&self, a: &[f32], b: Option<&[f32]>, (h, w, d): Shape, (oh, ow, od): Shape, out: &mut [f32]) {
        match self {
            Self::Mix { bias, size, stride, .. } | Self::Each { bias, size, stride, .. } => {
                let (top, left) = (before(h, oh, size.0, *stride), before(w, ow, size.1, *stride));
                for (at, point) in out.chunks_exact_mut(od).enumerate() {
                    let (y, x) = (at / ow, at % ow);
                    point.copy_from_slice(bias);
                    for row in 0..size.0 {
                        let Some(from_y) = (y * stride + row).checked_sub(top).filter(|y| *y < h) else { continue };
                        for column in 0..size.1 {
                            let Some(from_x) = (x * stride + column).checked_sub(left).filter(|x| *x < w) else { continue };
                            let source = &a[(from_y * w + from_x) * d..][..d];
                            let place = row * size.1 + column;
                            match self {
                                Self::Mix { weights, .. } => for (value, weights) in source.iter().zip(weights[place * d * od..][..d * od].chunks_exact(od)) {
                                    if *value != 0.0 { for (p, w) in point.iter_mut().zip(weights) { *p += value * w; } }
                                },
                                Self::Each { weights, .. } => for ((p, value), w) in point.iter_mut().zip(source).zip(&weights[place * d..][..d]) { *p += value * w; },
                                _ => {}
                            }
                        }
                    }
                }
            }
            Self::Spread { weights, bias, stride } => for (at, point) in out.iter_mut().enumerate() {
                let (y, x) = (at / ow, at % ow);
                let source = &a[(y / stride * w + x / stride) * d..][..d];
                *point = bias + source.iter().zip(&weights[(y % stride * stride + x % stride) * d..][..d]).map(|(v, w)| v * w).sum::<f32>();
            },
            Self::Average => {
                for point in a.chunks_exact(d) { for (o, v) in out.iter_mut().zip(point) { *o += v; } }
                out.iter_mut().for_each(|o| *o /= (h * w) as f32);
            }
            Self::Add => for ((o, a), b) in out.iter_mut().zip(a).zip(b.unwrap_or_default()) { *o = a + b; },
            Self::Scale => for (o, a) in out.chunks_exact_mut(d).zip(a.chunks_exact(d)) { for ((o, a), b) in o.iter_mut().zip(a).zip(b.unwrap_or_default()) { *o = a * b; } },
            Self::Enlarge => for y in 0..oh {
                let (up, down, part_y) = between(y, oh, h);
                for x in 0..ow {
                    let (left, right, part_x) = between(x, ow, w);
                    let corner = |y: usize, x: usize| &a[(y * w + x) * d..][..d];
                    let (nw, ne, sw, se) = (corner(up, left), corner(up, right), corner(down, left), corner(down, right));
                    for (i, o) in out[(y * ow + x) * d..][..d].iter_mut().enumerate() {
                        let (above, below) = (nw[i] + (ne[i] - nw[i]) * part_x, sw[i] + (se[i] - sw[i]) * part_x);
                        *o = above + (below - above) * part_y;
                    }
                }
            },
            Self::Rectify => for (o, a) in out.iter_mut().zip(a) { *o = a.max(0.0); },
            Self::HardSwish => for (o, a) in out.iter_mut().zip(a) { *o = a * (a + 3.0).clamp(0.0, 6.0) / 6.0; },
            Self::Logistic => for (o, a) in out.iter_mut().zip(a) { *o = 1.0 / (1.0 + (-a).exp()); },
        }
    }
}

/// The two points of a smaller row that a point of a larger one lies between, and how far it is to the second.
fn between(at: usize, large: usize, small: usize) -> (usize, usize, f32) {
    let place = ((at as f32 + 0.5) * small as f32 / large as f32 - 0.5).max(0.0);
    let first = (place as usize).min(small - 1);
    (first, (first + 1).min(small - 1), place - first as f32)
}

/// Brightness and the two colours of a picture, each with its width and the length of a row.
pub struct Planes<'a> { pub width: usize, pub height: usize, pub y: (&'a mut [u8], usize), pub u: (&'a mut [u8], usize), pub v: (&'a mut [u8], usize) }

/// What is shown behind the person.
enum Behind { Blur, Picture(image::RgbImage) }

/// The parts of a picture in a certain size.
type Fitted = ((usize, usize), [Vec<u8>; 3]);

pub struct Backdrop { net: Net, behind: Behind, /** The picture that fits the size in use, as brightness and colours. */ ready: Option<Fitted>, /** From the last picture, which keeps the edge from flickering. */ mask: Vec<f32> }

impl Backdrop {
    /// `choice` is one of the settings: nothing, `blur` or a picture's path, which `open` reads.
    pub fn new(choice: &str, open: impl FnOnce(&str) -> Result<image::DynamicImage>) -> Result<Option<Self>> {
        if choice.is_empty() { return Ok(None); }
        let behind = if choice == "blur" { Behind::Blur } else { Behind::Picture(open(choice).context("the background picture can't be used")?.into_rgb8()) };
        Ok(Some(Self { net: Net::read(MODEL)?, behind, ready: None, mask: Vec::new() }))
    }

    pub fn apply(&mut self, to: &mut Planes) {
        let (width, height) = (to.width, to.height);
        if width < 16 || height < 16 { return; }
        let mut picture = vec![0.0; SIDE * SIDE * 3];
        for (at, point) in picture.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let (y, x) = (at / SIDE * height / SIDE, at % SIDE * width / SIDE);
            let bright = 1.164 * (f32::from(to.y.0[y * to.y.1 + x]) - 16.0);
            let (u, v) = (f32::from(to.u.0[y / 2 * to.u.1 + x / 2]) - 128.0, f32::from(to.v.0[y / 2 * to.v.1 + x / 2]) - 128.0);
            *point = [bright + 1.596 * v, bright - 0.392 * u - 0.813 * v, bright + 2.017 * u].map(|c| (c / 255.0).clamp(0.0, 1.0));
        }
        let fresh = self.net.run(picture);
        if self.mask.len() == fresh.len() { for (m, f) in self.mask.iter_mut().zip(fresh) { *m = *m * 0.3 + f * 0.7; } } else { self.mask = fresh.to_vec(); }
        let small = (width.div_ceil(2), height.div_ceil(2));
        let blurred;
        let behind = match &self.behind {
            Behind::Blur => {
                let reach = (width / 40).max(3);
                blurred = [soft(to.y.0, to.y.1, width, height, reach), soft(to.u.0, to.u.1, small.0, small.1, reach / 2), soft(to.v.0, to.v.1, small.0, small.1, reach / 2)];
                &blurred
            }
            Behind::Picture(picture) => {
                if self.ready.as_ref().is_none_or(|r| r.0 != (width, height)) { self.ready = Some(((width, height), fill(picture, width, height))); }
                &self.ready.as_ref().expect("just made").1
            }
        };
        blend(to.y.0, to.y.1, width, height, &behind[0], &self.mask);
        blend(to.u.0, to.u.1, small.0, small.1, &behind[1], &self.mask);
        blend(to.v.0, to.v.1, small.0, small.1, &behind[2], &self.mask);
    }
}

fn blend(plane: &mut [u8], stride: usize, width: usize, height: usize, behind: &[u8], mask: &[f32]) {
    let columns: Vec<_> = (0..width).map(|x| between(x, width, SIDE)).collect();
    for (y, row) in plane.chunks_mut(stride).take(height).enumerate() {
        let (up, down, part) = between(y, height, SIDE);
        let (up, down) = (&mask[up * SIDE..][..SIDE], &mask[down * SIDE..][..SIDE]);
        for ((value, behind), (left, right, across)) in row.iter_mut().zip(&behind[y * width..][..width]).zip(&columns) {
            let (above, below) = (up[*left] + (up[*right] - up[*left]) * across, down[*left] + (down[*right] - down[*left]) * across);
            // Sure ones are kept as they are, so that nobody looks washed out.
            let person = ((above + (below - above) * part - 0.25) * 2.0).clamp(0.0, 1.0);
            *value = (f32::from(*value) * person + f32::from(*behind) * (1.0 - person)) as u8;
        }
    }
}

/// Averages over a square twice, which looks much like the blur of a lens.
fn soft(plane: &[u8], stride: usize, width: usize, height: usize, reach: usize) -> Vec<u8> {
    let mut now: Vec<u8> = plane.chunks(stride).take(height).flat_map(|r| r[..width].iter().copied()).collect();
    let mut next = vec![0; now.len()];
    let window = (2 * reach + 1) as u32;
    for _ in 0..2 {
        for (from, to) in now.chunks_exact(width).zip(next.chunks_exact_mut(width)) {
            let at = |x: isize| u32::from(from[x.clamp(0, width as isize - 1) as usize]);
            let mut sum: u32 = (-(reach as isize)..=reach as isize).map(at).sum();
            for (x, to) in to.iter_mut().enumerate() { *to = (sum / window) as u8; let x = x as isize; sum = sum + at(x + reach as isize + 1) - at(x - reach as isize); }
        }
        // Whole rows at once, as walking down columns is slow.
        let row = |y: isize| &next[y.clamp(0, height as isize - 1) as usize * width..][..width];
        let mut sums = vec![0u32; width];
        for y in -(reach as isize)..=reach as isize { for (s, v) in sums.iter_mut().zip(row(y)) { *s += u32::from(*v); } }
        for (y, to) in now.chunks_exact_mut(width).enumerate() {
            let y = y as isize;
            for (((to, sum), new), old) in to.iter_mut().zip(&mut sums).zip(row(y + reach as isize + 1)).zip(row(y - reach as isize)) { *to = (*sum / window) as u8; *sum = *sum + u32::from(*new) - u32::from(*old); }
        }
    }
    now
}

/// Cuts a picture so that it fills the size.
fn fill(picture: &image::RgbImage, width: usize, height: usize) -> [Vec<u8>; 3] {
    let scale = (width as f32 / picture.width() as f32).max(height as f32 / picture.height() as f32);
    let part = ((width as f32 / scale).round().max(1.0) as u32, (height as f32 / scale).round().max(1.0) as u32);
    let part = (part.0.min(picture.width()), part.1.min(picture.height()));
    let cut = image::imageops::crop_imm(picture, (picture.width() - part.0) / 2, (picture.height() - part.1) / 2, part.0, part.1).to_image();
    let fits = image::imageops::resize(&cut, width as u32, height as u32, image::imageops::FilterType::Triangle);
    let colour = |x: usize, y: usize| fits.get_pixel(x.min(width - 1) as u32, y.min(height - 1) as u32).0.map(f32::from);
    let small = (width.div_ceil(2), height.div_ceil(2));
    let bright = (0..width * height).map(|i| { let [r, g, b] = colour(i % width, i / width); (16.0 + 0.257 * r + 0.504 * g + 0.098 * b) as u8 }).collect();
    let tone = |weights: [f32; 3]| (0..small.0 * small.1).map(|i| { let c = colour(i % small.0 * 2, i / small.0 * 2); (128.0 + c[0] * weights[0] + c[1] * weights[1] + c[2] * weights[2]) as u8 }).collect();
    [bright, tone([-0.148, -0.291, 0.439]), tone([0.439, -0.368, -0.071])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_gives_what_googles_own_code_gives() {
        // Compared with the TensorFlow Lite runtime for the same picture; see `tests/data/backdrop.py`.
        let mut net = Net::read(MODEL).unwrap();
        let parts: [([f32; 4], [f32; 3]); 7] = [([128., 240., 88., 86.], [0.2, 0.25, 0.5]), ([128., 150., 16., 26.], [0.8, 0.6, 0.5]), ([128., 88., 40., 48.], [0.25, 0.15, 0.1]), ([128., 100., 34., 42.], [0.88, 0.68, 0.56]), ([115., 94., 4., 3.], [0.1; 3]), ([141., 94., 4., 3.], [0.1; 3]), ([128., 122., 11., 3.], [0.7, 0.3, 0.3])];
        let picture = (0..SIDE * SIDE).flat_map(|i| {
            let (y, x) = ((i / SIDE) as f32, (i % SIDE) as f32);
            parts.iter().rev().find(|(p, _)| ((x - p[0]) / p[2]).powi(2) + ((y - p[1]) / p[3]).powi(2) < 1.0).map_or([0.3 + y / 1024.0, 0.4 + x / 1024.0, 0.5 + y / 2048.0], |p| p.1)
        }).collect();
        let mask = net.run(picture);
        let expected: Vec<f32> = include_str!("../../../tests/data/backdrop.txt").split_whitespace().map(|n| n.parse().unwrap()).collect();
        for (i, wanted) in expected.iter().enumerate() {
            let (y, x) = (i / 16 * 16 + 8, i % 16 * 16 + 8);
            assert!((mask[y * SIDE + x] - wanted).abs() < 0.01, "{x},{y}: {} instead of {wanted}", mask[y * SIDE + x]);
        }
        assert!(expected.len() == 256 && expected.iter().filter(|e| **e > 0.9).count() > 40);
    }

    #[test]
    fn only_what_is_behind_changes() {
        let mut plane: Vec<u8> = (0..64 * 64).map(|i| if i % 2 == 0 { 0 } else { 200 }).collect();
        let before = plane.clone();
        let flat = soft(&plane, 64, 64, 64, 3);
        assert!(flat.iter().all(|v| (50..150).contains(v)));
        // A person on the left half.
        let mask: Vec<f32> = (0..SIDE * SIDE).map(|i| if i % SIDE < SIDE / 2 { 1.0 } else { 0.0 }).collect();
        blend(&mut plane, 64, 64, 64, &flat, &mask);
        assert_eq!(plane[..30], before[..30]);
        assert_eq!(plane[34..64], flat[34..64]);
        let [y, u, v] = fill(&image::RgbImage::from_pixel(10, 40, image::Rgb([255, 0, 0])), 32, 16);
        assert!(y.len() == 512 && u.len() == 128 && v.len() == 128 && y[0].abs_diff(82) < 2 && v[0].abs_diff(240) < 2);
        assert!(Net::read(&MODEL[..5000]).is_err());
    }
}
