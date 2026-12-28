//! `MipmapGenerator`: the mip levels of a sprite. Cutout textures keep the
//! alpha-test coverage of their base level at every level
//! (`scaleAlphaToCoverage`), so thin cutout edges (cactus sides, leaves,
//! flowers) don't erode into gaps with distance; colours average in linear
//! light (`ARGB.meanLinear`).

/// `MipmapStrategy`, from the texture's `.mcmeta` `texture` section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strategy {
    #[default]
    Auto,
    Mean,
    Cutout,
    StrictCutout,
    DarkCutout,
}
impl Strategy {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "auto" => Self::Auto,
            "mean" => Self::Mean,
            "cutout" => Self::Cutout,
            "strict_cutout" => Self::StrictCutout,
            "dark_cutout" => Self::DarkCutout,
            _ => return None,
        })
    }
}

/// How a sprite's mips are made: its `.mcmeta` `texture` section, whether
/// it has a fully transparent pixel and whether it is an `item/` sprite.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    /// Original square frame edge, before fitting the sprite into the array.
    /// Zero means the supplied image is already at its native size.
    pub native_size: u32,
    pub strategy: Strategy,
    pub alpha_cutoff_bias: f32,
    pub has_transparent: bool,
    pub item: bool,
    /// Whether a high-resolution cutout's small levels are dithered ([`dither_cutout_levels`]).
    pub dither_cutouts: bool,
}

/// The `ditherCutoutMips` setting, for textures loaded from now on.
static DITHER_CUTOUTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sets `ditherCutoutMips`; true if that changes it, when the textures must load again.
pub fn set_dither_cutouts(on: bool) -> bool {
    DITHER_CUTOUTS.swap(on, std::sync::atomic::Ordering::Relaxed) != on
}

/// The `ditherCutoutMips` setting.
pub fn dither_cutouts() -> bool {
    DITHER_CUTOUTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// A square or rectangular RGBA8 image, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 4]>,
}
impl Image {
    fn resized(&self, size: u32) -> Self {
        let s = size as usize;
        let sw = self.width as usize;
        let sh = self.height as usize;
        let mut pixels = vec![[0u8; 4]; s * s];
        for y in 0..s {
            let sy = y * sh / s;
            let src_row = &self.pixels[sy * sw..(sy + 1) * sw];
            let dst_row = &mut pixels[y * s..(y + 1) * s];
            for (x, dst) in dst_row.iter_mut().enumerate() {
                *dst = src_row[x * sw / s];
            }
        }
        Self {
            width: size,
            height: size,
            pixels,
        }
    }
    #[inline(always)]
    fn get(&self, x: u32, y: u32) -> [u8; 4] {
        self.pixels[(x + y * self.width) as usize]
    }
    #[inline(always)]
    #[allow(dead_code)]
    fn set(&mut self, x: u32, y: u32, p: [u8; 4]) {
        self.pixels[(x + y * self.width) as usize] = p;
    }
}

/// `ARGB.SRGB_TO_LINEAR`: an sRGB channel in linear light, 0 to 1023.
fn srgb_to_linear() -> &'static [u16; 256] {
    static TABLE: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let x = i as f32 / 255.0;
            let linear = if x >= 0.04045 {
                ((f64::from(x) + 0.055) / 1.055).powf(2.4) as f32
            } else {
                x / 12.92
            };
            horizon_core::jmath::round_f32(linear * 1023.0) as u16
        })
    })
}
/// `ARGB.LINEAR_TO_SRGB`: 1024 linear steps back to sRGB.
fn linear_to_srgb() -> &'static [u8; 1024] {
    static TABLE: std::sync::OnceLock<[u8; 1024]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let x = i as f32 / 1023.0;
            let srgb = if x >= 0.003_130_8 {
                (1.055 * f64::from(x).powf(0.416_666_666_666_666_7) - 0.055) as f32
            } else {
                12.92 * x
            };
            horizon_core::jmath::round_f32(srgb * 255.0) as u8
        })
    })
}
/// `ARGB.alphaFloat`.
fn alpha_float(p: [u8; 4]) -> f32 {
    f32::from(p[3]) / 255.0
}

/// `MipmapGenerator.alphaTestCoverage`: the share of the image (bilinearly
/// subsampled 4x4 per texel) whose scaled alpha passes `alpha_ref`.
fn alpha_test_coverage(image: &Image, alpha_ref: f32, alpha_scale: f32) -> f32 {
    const F: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
    const OF: [f32; 4] = [0.875, 0.625, 0.375, 0.125];
    let (width, height) = (image.width as usize, image.height as usize);
    let lut: [f32; 256] =
        std::array::from_fn(|i| ((i as f32 / 255.0) * alpha_scale).clamp(0.0, 1.0));
    let mut coverage = 0.0f32;
    let hi_safe = alpha_ref + 1.0e-6;
    let lo_safe = alpha_ref - 1.0e-6;
    for y in 0..height - 1 {
        let row0 = &image.pixels[y * width..(y + 1) * width];
        let row1 = &image.pixels[(y + 1) * width..(y + 2) * width];
        for x in 0..width - 1 {
            let a00 = lut[usize::from(row0[x][3])];
            let a10 = lut[usize::from(row0[x + 1][3])];
            let a01 = lut[usize::from(row1[x][3])];
            let a11 = lut[usize::from(row1[x + 1][3])];
            let min_a = a00.min(a10).min(a01.min(a11));
            if min_a > hi_safe {
                coverage += 1.0;
                continue;
            }
            let max_a = a00.max(a10).max(a01.max(a11));
            if max_a <= lo_safe {
                continue;
            }
            let mut texel = 0u32;
            for sy in 0..4 {
                let fy = F[sy];
                let ofy = OF[sy];
                for sx in 0..4 {
                    let fx = F[sx];
                    let ofx = OF[sx];
                    let alpha = a00 * ofx * ofy + a10 * fx * ofy + a01 * ofx * fy + a11 * fx * fy;
                    if alpha > alpha_ref {
                        texel += 1;
                    }
                }
            }
            coverage += texel as f32 * 0.0625;
        }
    }
    coverage / ((width - 1) * (height - 1)) as f32
}

/// `MipmapGenerator.scaleAlphaToCoverage`: five bisection steps for the
/// alpha scale whose coverage is nearest `desired`, then every alpha scaled
/// and biased.
fn scale_alpha_to_coverage(image: &mut Image, desired: f32, alpha_ref: f32, bias: f32) {
    let (mut min_scale, mut max_scale) = (0.0f32, 4.0f32);
    let mut scale = 1.0f32;
    let mut best_scale = 1.0f32;
    let mut best_error = f32::MAX;
    for _ in 0..5 {
        let current = alpha_test_coverage(image, alpha_ref, scale);
        let error = (current - desired).abs();
        if error < best_error {
            best_error = error;
            best_scale = scale;
        }
        if current < desired {
            min_scale = scale;
        } else if current > desired {
            max_scale = scale;
        } else {
            break;
        }
        scale = (min_scale + max_scale) * 0.5;
    }
    let remap: [u8; 256] = std::array::from_fn(|i| {
        let alpha = ((i as f32 / 255.0) * best_scale + bias + 0.025).clamp(0.0, 1.0);
        (alpha * 255.0).floor() as u8
    });
    for p in &mut image.pixels {
        p[3] = remap[usize::from(p[3])];
    }
}

/// `TextureUtil.solidify`: every transparent pixel takes the colour of the
/// nearest opaque one (breadth first, keeping its zero alpha).
fn solidify(image: &mut Image) {
    let (width, height) = (image.width as i32, image.height as i32);
    let n = image.pixels.len();
    let mut remaining = 0usize;
    for p in &image.pixels {
        if p[3] == 0 {
            remaining += 1;
        }
    }
    if remaining == 0 {
        return;
    }
    if remaining == n {
        image.pixels.fill([0, 0, 0, 0]);
        return;
    }
    let mut visited = vec![0u8; n];
    let mut queue = std::collections::VecDeque::with_capacity(n);
    // Preserve exact column-major seed order for equidistant tie-breaking.
    for x in 0..width {
        for y in 0..height {
            let i = (x + y * width) as usize;
            if image.pixels[i][3] != 0 {
                visited[i] = 1;
                queue.push_back((x, y, i));
            }
        }
    }
    let w_usize = width as usize;
    while let Some((x, y, i)) = queue.pop_front() {
        let c = image.pixels[i];
        let fill = [c[0], c[1], c[2], 0];
        if x + 1 < width {
            let j = i + 1;
            if visited[j] == 0 {
                visited[j] = 1;
                image.pixels[j] = fill;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
                queue.push_back((x + 1, y, j));
            }
        }
        if x > 0 {
            let j = i - 1;
            if visited[j] == 0 {
                visited[j] = 1;
                image.pixels[j] = fill;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
                queue.push_back((x - 1, y, j));
            }
        }
        if y + 1 < height {
            let j = i + w_usize;
            if visited[j] == 0 {
                visited[j] = 1;
                image.pixels[j] = fill;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
                queue.push_back((x, y + 1, j));
            }
        }
        if y > 0 {
            let j = i - w_usize;
            if visited[j] == 0 {
                visited[j] = 1;
                image.pixels[j] = fill;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
                queue.push_back((x, y - 1, j));
            }
        }
    }
}

/// `TextureUtil.fillEmptyAreasWithDarkColor`: transparent pixels take three
/// quarters of the darkest visible colour.
fn fill_empty_dark(image: &mut Image) {
    if !image.pixels.iter().any(|p| p[3] == 0) {
        return;
    }
    let mut darkest = [255u8; 4];
    let mut min = i32::MAX;
    for x in 0..image.width {
        for y in 0..image.height {
            let p = image.get(x, y);
            if p[3] != 0 {
                let brightness = i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2]);
                if brightness < min {
                    min = brightness;
                    darkest = p;
                }
            }
        }
    }
    let dark = |c: u8| (3 * i32::from(c) / 4) as u8;
    let fill = [dark(darkest[0]), dark(darkest[1]), dark(darkest[2]), 0];
    for p in &mut image.pixels {
        if p[3] == 0 {
            *p = fill;
        }
    }
}

/// `ARGB.meanLinear`.
#[inline(always)]
fn mean_linear_with(c: [[u8; 4]; 4], to_linear: &[u16; 256], to_srgb: &[u8; 1024]) -> [u8; 4] {
    let r = u32::from(to_linear[usize::from(c[0][0])])
        + u32::from(to_linear[usize::from(c[1][0])])
        + u32::from(to_linear[usize::from(c[2][0])])
        + u32::from(to_linear[usize::from(c[3][0])]);
    let g = u32::from(to_linear[usize::from(c[0][1])])
        + u32::from(to_linear[usize::from(c[1][1])])
        + u32::from(to_linear[usize::from(c[2][1])])
        + u32::from(to_linear[usize::from(c[3][1])]);
    let b = u32::from(to_linear[usize::from(c[0][2])])
        + u32::from(to_linear[usize::from(c[1][2])])
        + u32::from(to_linear[usize::from(c[2][2])])
        + u32::from(to_linear[usize::from(c[3][2])]);
    let a = u32::from(c[0][3]) + u32::from(c[1][3]) + u32::from(c[2][3]) + u32::from(c[3][3]);
    [
        to_srgb[(r >> 2) as usize],
        to_srgb[(g >> 2) as usize],
        to_srgb[(b >> 2) as usize],
        (a >> 2) as u8,
    ]
}

#[allow(dead_code)]
fn mean_linear(c: [[u8; 4]; 4]) -> [u8; 4] {
    mean_linear_with(c, srgb_to_linear(), linear_to_srgb())
}

/// `MipmapGenerator.darkenedAlphaBlend`: the visible pixels' mean in linear
/// light, transparent ones counting as black.
#[inline(always)]
fn darkened_alpha_blend_with(
    c: [[u8; 4]; 4],
    to_linear: &[u16; 256],
    to_srgb: &[u8; 1024],
) -> [u8; 4] {
    let linear = |v: u8| f32::from(to_linear[usize::from(v)]) / 1023.0;
    let mut total = [0.0f32; 4];
    for p in &c {
        if p[3] != 0 {
            total[3] += linear(p[3]);
            total[0] += linear(p[0]);
            total[1] += linear(p[1]);
            total[2] += linear(p[2]);
        }
    }
    let to_u8 = |v: f32| to_srgb[(v * 0.25 * 1023.0).floor() as usize];
    [
        to_u8(total[0]),
        to_u8(total[1]),
        to_u8(total[2]),
        to_u8(total[3]),
    ]
}

#[allow(dead_code)]
fn darkened_alpha_blend(c: [[u8; 4]; 4]) -> [u8; 4] {
    darkened_alpha_blend_with(c, srgb_to_linear(), linear_to_srgb())
}

/// `MipmapGenerator.generateMipLevels` from the base image (`levels` mips
/// below it). Array-only enlargement must not run extra alpha-coverage steps
/// before the sprite's native mip chain.
pub fn generate(base: Image, levels: u32, settings: Settings) -> Vec<Image> {
    let native = settings.native_size;
    if native.is_power_of_two()
        && native < base.width
        && base.width == base.height
        && base.width.is_power_of_two()
    {
        let extra = (base.width / native).ilog2();
        let mut mips =
            generate_native(base.resized(native), levels.saturating_sub(extra), settings);
        let mut out: Vec<_> = (0..extra.min(levels + 1))
            .map(|level| mips[0].resized(base.width >> level))
            .collect();
        if levels >= extra {
            out.append(&mut mips);
        }
        return out;
    }
    generate_native(base, levels, settings)
}

fn generate_native(mut base: Image, levels: u32, settings: Settings) -> Vec<Image> {
    let Settings {
        strategy,
        alpha_cutoff_bias,
        has_transparent,
        item,
        ..
    } = settings;
    let strategy = match strategy {
        Strategy::Auto if has_transparent => Strategy::Cutout,
        Strategy::Auto => Strategy::Mean,
        s => s,
    };
    if !item {
        match strategy {
            Strategy::Cutout | Strategy::StrictCutout => solidify(&mut base),
            Strategy::DarkCutout => fill_empty_dark(&mut base),
            _ => {}
        }
    }
    let cutout = matches!(
        strategy,
        Strategy::Cutout | Strategy::StrictCutout | Strategy::DarkCutout
    );
    let alpha_ref = if strategy == Strategy::StrictCutout {
        0.3
    } else {
        0.5
    };
    let coverage = if cutout {
        alpha_test_coverage(&base, alpha_ref, 1.0)
    } else {
        0.0
    };
    let to_linear = srgb_to_linear();
    let to_srgb = linear_to_srgb();
    let dark_cutout = strategy == Strategy::DarkCutout;
    let mut out = Vec::with_capacity(levels as usize + 1);
    out.push(base);
    for _ in 1..=levels {
        let last = out.last().expect("the base level");
        let (width, height) = (last.width >> 1, last.height >> 1);
        let (w, h, lw) = (width as usize, height as usize, last.width as usize);
        let mut pixels = vec![[0u8; 4]; w * h];
        if dark_cutout {
            for y in 0..h {
                let row0 = &last.pixels[(y * 2) * lw..(y * 2 + 1) * lw];
                let row1 = &last.pixels[(y * 2 + 1) * lw..(y * 2 + 2) * lw];
                let dst = &mut pixels[y * w..(y + 1) * w];
                for x in 0..w {
                    let sx = x * 2;
                    dst[x] = darkened_alpha_blend_with(
                        [row0[sx], row0[sx + 1], row1[sx], row1[sx + 1]],
                        to_linear,
                        to_srgb,
                    );
                }
            }
        } else {
            for y in 0..h {
                let row0 = &last.pixels[(y * 2) * lw..(y * 2 + 1) * lw];
                let row1 = &last.pixels[(y * 2 + 1) * lw..(y * 2 + 2) * lw];
                let dst = &mut pixels[y * w..(y + 1) * w];
                for x in 0..w {
                    let sx = x * 2;
                    dst[x] = mean_linear_with(
                        [row0[sx], row0[sx + 1], row1[sx], row1[sx + 1]],
                        to_linear,
                        to_srgb,
                    );
                }
            }
        }
        let mut data = Image {
            width,
            height,
            pixels,
        };
        if cutout {
            scale_alpha_to_coverage(&mut data, coverage, alpha_ref, alpha_cutoff_bias);
        }
        out.push(data);
    }
    if settings.dither_cutouts && cutout && out[0].width >= DITHERED_CUTOUT_SIZE {
        dither_cutout_levels(&mut out);
    }
    out
}

/// From this size a cutout texture's mips can be dithered ([`dither_cutout_levels`]).
const DITHERED_CUTOUT_SIZE: u32 = 64;
/// A high-resolution cutout's detail is finer than its small mips: grass blades a few
/// texels wide at 2048 average to about the same alpha everywhere at 64, and no scale of
/// that alpha can keep the coverage, so the alpha test passes the whole quad or none of it.
/// Each level below the base takes the base's mean alpha through an ordered dither instead:
/// its texels are in or out, about as many in as the base has.
fn dither_cutout_levels(levels: &mut [Image]) {
    const THRESHOLDS: [[f32; 4]; 4] = [
        [0.5 / 16.0, 8.5 / 16.0, 2.5 / 16.0, 10.5 / 16.0],
        [12.5 / 16.0, 4.5 / 16.0, 14.5 / 16.0, 6.5 / 16.0],
        [3.5 / 16.0, 11.5 / 16.0, 1.5 / 16.0, 9.5 / 16.0],
        [15.5 / 16.0, 7.5 / 16.0, 13.5 / 16.0, 5.5 / 16.0],
    ];
    let (mut w, mut h) = (levels[0].width as usize, levels[0].height as usize);
    let mut alpha: Vec<f32> = levels[0]
        .pixels
        .iter()
        .map(|p| f32::from(p[3]) / 255.0)
        .collect();
    for level in &mut levels[1..] {
        let (nw, nh) = (level.width as usize, level.height as usize);
        let mut next = vec![0.0; nw * nh];
        for y in 0..nh {
            let y0 = (y * 2).min(h - 1) * w;
            let y1 = (y * 2 + 1).min(h - 1) * w;
            let thresh_row = &THRESHOLDS[y & 3];
            let dst_row = &mut level.pixels[y * nw..(y + 1) * nw];
            let next_row = &mut next[y * nw..(y + 1) * nw];
            for x in 0..nw {
                let x0 = (x * 2).min(w - 1);
                let x1 = (x * 2 + 1).min(w - 1);
                let mean = (alpha[y0 + x0] + alpha[y0 + x1] + alpha[y1 + x0] + alpha[y1 + x1]) * 0.25;
                next_row[x] = mean;
                dst_row[x][3] = if mean > thresh_row[x & 3] { 255 } else { 0 };
            }
        }
        alpha = next;
        (w, h) = (nw, nh);
    }
}

#[cfg(test)]
mod dither_tests {
    use super::*;
    #[test]
    fn the_dither_only_runs_when_asked_for_and_from_its_size() {
        let cutout = |side: u32| Image {
            width: side,
            height: side,
            pixels: (0..side * side)
                .map(|i| {
                    [
                        90,
                        140,
                        40,
                        if (i % side).is_multiple_of(4) { 255 } else { 0 },
                    ]
                })
                .collect(),
        };
        let settings = |dither_cutouts| Settings {
            has_transparent: true,
            dither_cutouts,
            ..Settings::default()
        };
        assert_ne!(
            generate(cutout(128), 4, settings(false)),
            generate(cutout(128), 4, settings(true))
        );
        assert_eq!(
            generate(cutout(32), 4, settings(false)),
            generate(cutout(32), 4, settings(true))
        );
    }
    #[test]
    fn a_high_resolution_cutouts_fine_detail_keeps_its_coverage_in_small_mips() {
        // Blades one texel wide, one column in four: too fine for the mips to hold.
        let side = 128u32;
        let pixels = (0..side * side)
            .map(|i| {
                [
                    90,
                    140,
                    40,
                    if (i % side).is_multiple_of(4) { 255 } else { 0 },
                ]
            })
            .collect();
        let base = Image {
            width: side,
            height: side,
            pixels,
        };
        let settings = Settings {
            has_transparent: true,
            dither_cutouts: true,
            ..Settings::default()
        };
        let mips = generate(base, 4, settings);
        for level in &mips[3..] {
            let passing = level.pixels.iter().filter(|p| p[3] >= 128).count() as f32;
            let coverage = passing / level.pixels.len() as f32;
            assert!((0.15..0.35).contains(&coverage), "{coverage}");
        }
    }
}
