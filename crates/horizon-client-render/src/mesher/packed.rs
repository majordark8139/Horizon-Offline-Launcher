//! The compact layout of a section's solid quads in the arena: most of them are whole faces
//! of a block's cube on the block grid, and those take one 24-byte record each instead of
//! four 24-byte vertices. terrain.wgsl's `section_corner` expands a record into the very
//! vertex words `TerrainVertex` would hold (`packed_vertex` here is the same on the CPU, and
//! a record is kept only when it gives back the quad's four vertices bit for bit), so every
//! pass draws the same picture from either layout.
//!
//! A mesh's solid range is then one record per quad in mesh order (so `Sides` and the draws
//! count quads as before), padding to a multiple of 4 slots, and the quads no record fits as
//! their four vertices: their record holds the distance to those (`FULL`). A record:
//!
//! - word 0: the tint (0xRRGGBB as the mesher multiplies it) and the colour's alpha byte;
//! - word 1: each corner's grey level before the tint;
//! - word 2: the UV rectangle in 1/32 of the sprite (u0, u1, v0, v1, 6 bits each) and, per
//!   corner, which edge of it its u and v take;
//! - word 3: the layer, and corner 0's light (sky and block light over 4, 6 bits each);
//! - word 4: corners 1 and 2's light;
//! - word 5: corner 3's light, the face (block x, y, z, the axis it faces along, which side
//!   of the block, and where and which way its corners go round), and `FULL` clear.
use super::TerrainVertex;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

/// A solid quad's tint the mesher does not know (fluids): only untinted colours pack.
pub const UNKNOWN_TINT: u32 = u32::MAX;
/// The tint of an untinted quad, whose colour is its grey level.
pub const WHITE: u32 = 0xFF_FFFF;
/// Word 5's bit of a quad kept as four vertices; word 0 is then the slots from the record
/// to its first vertex.
pub const FULL: u32 = 1 << 31;
/// The draws' base vertex of a compact mesh: `PACKED_BASE + 4 * slot + corner` is a corner of
/// the quad whose record is at `slot`; below it, vertex indices name vertices.
pub const PACKED_BASE: u32 = 1 << 28;

/// Whether meshes sorted from now on get the compact layout: set by the renderer while its
/// passes read it (no shader pack).
static PACK: AtomicBool = AtomicBool::new(false);

pub fn pack_quads(on: bool) {
    PACK.store(on, Ordering::Relaxed);
}

#[inline]
pub fn packing() -> bool {
    PACK.load(Ordering::Relaxed)
}

/// The order corners go round a face: (du, dw) of each step.
const ROUND: [[u32; 2]; 4] = [[0, 0], [1, 0], [1, 1], [0, 1]];

thread_local! {
    /// Per-worker scratch for indices of unpacked quads during `layout`.
    static UNPACKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Exact integer coordinate in `0..=16`, rejecting NaN, `-0.0`, out-of-range
/// values, and non-integers without calling libm `truncf`.
#[inline(always)]
fn grid_coord(x: f32) -> Option<u32> {
    if !(0.0..=16.0).contains(&x) {
        return None;
    }
    let c = x as u32;
    ((c as f32).to_bits() == x.to_bits()).then_some(c)
}

/// `quad`'s record, if one gives back its four vertices exactly. `tint`: what the mesher
/// multiplied its grey levels by (`UNKNOWN_TINT` when it does not say).
#[inline]
pub fn pack_quad(quad: &[TerrainVertex; 4], tint: u32) -> Option<[u32; 6]> {
    // Cheap integer prechecks before float/grid decoding or colour inversion.
    let layer = quad[0].layer;
    if quad[1].layer != layer || quad[2].layer != layer || quad[3].layer != layer {
        return None;
    }
    let alpha = quad[0].color & 0xFF00_0000;
    if ((quad[1].color ^ alpha) | (quad[2].color ^ alpha) | (quad[3].color ^ alpha)) & 0xFF00_0000
        != 0
    {
        return None;
    }
    if ((quad[0].light | quad[1].light | quad[2].light | quad[3].light) & 0x0303) != 0 {
        return None;
    }
    if ((quad[0].uv[0]
        | quad[0].uv[1]
        | quad[1].uv[0]
        | quad[1].uv[1]
        | quad[2].uv[0]
        | quad[2].uv[1]
        | quad[3].uv[0]
        | quad[3].uv[1])
        & 1023)
        != 0
    {
        return None;
    }

    // Corners on the block grid of the section.
    let mut p = [[0u32; 3]; 4];
    for i in 0..4 {
        p[i][0] = grid_coord(quad[i].pos[0])?;
        p[i][1] = grid_coord(quad[i].pos[1])?;
        p[i][2] = grid_coord(quad[i].pos[2])?;
    }
    let axis = if p[0][0] == p[1][0] && p[0][0] == p[2][0] && p[0][0] == p[3][0] {
        0usize
    } else if p[0][1] == p[1][1] && p[0][1] == p[2][1] && p[0][1] == p[3][1] {
        1usize
    } else if p[0][2] == p[1][2] && p[0][2] == p[2][2] && p[0][2] == p[3][2] {
        2usize
    } else {
        return None;
    };
    let (u, w) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let lo_u = p[0][u].min(p[1][u]).min(p[2][u].min(p[3][u]));
    let lo_w = p[0][w].min(p[1][w]).min(p[2][w].min(p[3][w]));
    if lo_u > 15 || lo_w > 15 {
        return None;
    }
    let mut steps = [0u32; 4];
    for i in 0..4 {
        let du = p[i][u] - lo_u;
        let dw = p[i][w] - lo_w;
        if (du | dw) > 1 {
            return None;
        }
        // Maps (0,0)->0, (1,0)->1, (1,1)->2, (0,1)->3 to match ROUND.
        steps[i] = (dw << 1) | (du ^ dw);
    }
    let start = steps[0];
    let dir = if steps[1] == ((start + 1) & 3)
        && steps[2] == ((start + 2) & 3)
        && steps[3] == ((start + 3) & 3)
    {
        0u32
    } else if steps[1] == ((start + 3) & 3)
        && steps[2] == ((start + 2) & 3)
        && steps[3] == ((start + 1) & 3)
    {
        1u32
    } else {
        return None;
    };
    let plane = p[0][axis];
    let mut block = [0u32; 3];
    block[axis] = plane.min(15);
    block[u] = lo_u;
    block[w] = lo_w;
    let side = plane - block[axis];
    let orient = block[0]
        | (block[1] << 4)
        | (block[2] << 8)
        | ((axis as u32) << 12)
        | (side << 14)
        | (start << 15)
        | (dir << 17);

    // UVs in 1/32 of the sprite, at most two values each way.
    let u0 = u32::from(quad[0].uv[0]) >> 10;
    let v0 = u32::from(quad[0].uv[1]) >> 10;
    let u1 = u32::from(quad[1].uv[0]) >> 10;
    let v1 = u32::from(quad[1].uv[1]) >> 10;
    let u2 = u32::from(quad[2].uv[0]) >> 10;
    let v2 = u32::from(quad[2].uv[1]) >> 10;
    let u3 = u32::from(quad[3].uv[0]) >> 10;
    let v3 = u32::from(quad[3].uv[1]) >> 10;
    let u_min = u0.min(u1).min(u2.min(u3));
    let u_max = u0.max(u1).max(u2.max(u3));
    let v_min = v0.min(v1).min(v2.min(v3));
    let v_max = v0.max(v1).max(v2.max(v3));
    if (u0 != u_min && u0 != u_max)
        || (u1 != u_min && u1 != u_max)
        || (u2 != u_min && u2 != u_max)
        || (u3 != u_min && u3 != u_max)
        || (v0 != v_min && v0 != v_max)
        || (v1 != v_min && v1 != v_max)
        || (v2 != v_min && v2 != v_max)
        || (v3 != v_min && v3 != v_max)
    {
        return None;
    }
    let select = u32::from(u0 != u_min)
        | (u32::from(v0 != v_min) << 1)
        | (u32::from(u1 != u_min) << 2)
        | (u32::from(v1 != v_min) << 3)
        | (u32::from(u2 != u_min) << 4)
        | (u32::from(v2 != v_min) << 5)
        | (u32::from(u3 != u_min) << 6)
        | (u32::from(v3 != v_min) << 7);
    let rect = u_min | (u_max << 6) | (v_min << 12) | (v_max << 18);

    // Light in steps of 4 (smooth light averages four levels of 16).
    let pack_light = |raw: u16| -> u32 {
        let sky = u32::from(raw & 0xFF) >> 2;
        let block = u32::from(raw >> 8) >> 2;
        sky | (block << 6)
    };
    let l0 = pack_light(quad[0].light);
    let l1 = pack_light(quad[1].light);
    let l2 = pack_light(quad[2].light);
    let l3 = pack_light(quad[3].light);

    // The colour: each channel the grey level times the tint's, over 255.
    let tint = if tint == UNKNOWN_TINT {
        WHITE
    } else {
        tint & WHITE
    };
    let grays = if tint == WHITE {
        let g0 = gray_of_white(quad[0].color)?;
        let g1 = gray_of_white(quad[1].color)?;
        let g2 = gray_of_white(quad[2].color)?;
        let g3 = gray_of_white(quad[3].color)?;
        g0 | (g1 << 8) | (g2 << 16) | (g3 << 24)
    } else {
        let t = channels(tint);
        let max_k = if t[0] >= t[1] && t[0] >= t[2] {
            0
        } else if t[1] >= t[2] {
            1
        } else {
            2
        };
        let max_t = t[max_k];
        let c0 = quad[0].color;
        let g0 = gray_of_tinted(c0, t, max_k, max_t)?;
        let c1 = quad[1].color;
        let g1 = if c1 == c0 {
            g0
        } else {
            gray_of_tinted(c1, t, max_k, max_t)?
        };
        let c2 = quad[2].color;
        let g2 = if c2 == c1 {
            g1
        } else if c2 == c0 {
            g0
        } else {
            gray_of_tinted(c2, t, max_k, max_t)?
        };
        let c3 = quad[3].color;
        let g3 = if c3 == c2 {
            g2
        } else if c3 == c0 {
            g0
        } else {
            gray_of_tinted(c3, t, max_k, max_t)?
        };
        g0 | (g1 << 8) | (g2 << 16) | (g3 << 24)
    };

    let words = [
        tint | alpha,
        grays,
        rect | (select << 24),
        u32::from(layer) | (l0 << 16),
        l1 | (l2 << 12),
        l3 | (orient << 12),
    ];
    debug_assert!((0..4).all(|c| {
        let (a, b) = (packed_vertex(&words, c), quad[c]);
        bytemuck::bytes_of(&a) == bytemuck::bytes_of(&b)
    }));
    Some(words)
}

/// The tint's channels, as the mesher takes them for red, green and blue.
#[inline(always)]
fn channels(tint: u32) -> [u32; 3] {
    [(tint >> 16) & 255, (tint >> 8) & 255, tint & 255]
}

/// Fast path for untinted quads (`tint == WHITE`): RGB channels must match.
#[inline(always)]
fn gray_of_white(color: u32) -> Option<u32> {
    let r = color & 255;
    let gr = (color >> 8) & 255;
    let b = (color >> 16) & 255;
    (r == gr && r == b).then_some(r)
}

/// A grey level that `t` turns into `color`'s red, green and blue.
#[inline]
fn gray_of_tinted(color: u32, t: [u32; 3], max_k: usize, max_t: u32) -> Option<u32> {
    let want = [color & 255, (color >> 8) & 255, (color >> 16) & 255];
    if want[0] > t[0] || want[1] > t[1] || want[2] > t[2] {
        return None;
    }
    if max_t == 0 {
        return Some(0);
    }
    let num = want[max_k] * 255 + max_t - 1;
    let lo = num / max_t;
    let hi = if max_t >= 128 {
        let rem = num % max_t;
        (lo + u32::from(rem + 255 >= max_t * 2)).min(255)
    } else {
        ((want[max_k] * 255 + 254) / max_t).min(255)
    };
    for g in lo..=hi {
        if g * t[0] / 255 == want[0] && g * t[1] / 255 == want[1] && g * t[2] / 255 == want[2] {
            return Some(g);
        }
    }
    None
}

/// Corner `corner` of the quad `words` holds, as terrain.wgsl's `packed_corner` expands it.
#[inline]
pub fn packed_vertex(words: &[u32; 6], corner: usize) -> TerrainVertex {
    let [w0, w1, w2, w3, w4, w5] = *words;
    let orient = (w5 >> 12) & 0x3_FFFF;
    let block = [orient & 15, (orient >> 4) & 15, (orient >> 8) & 15];
    let axis = ((orient >> 12) & 3) as usize;
    let side = (orient >> 14) & 1;
    let (start, dir) = ((orient >> 15) & 3, (orient >> 17) & 1);
    let i = corner as u32;
    let step = (start + if dir == 1 { 4 - i } else { i }) & 3;
    let [du, dw] = ROUND[step as usize];
    let mut pos = block;
    pos[axis] += side;
    pos[(axis + 1) % 3] += du;
    pos[(axis + 2) % 3] += dw;
    let select = w2 >> 24;
    let us = (select >> (2 * i)) & 1;
    let vs = (select >> (2 * i + 1)) & 1;
    let uv = [
        (((w2 >> (6 * us)) & 63) << 10) as u16,
        (((w2 >> (12 + 6 * vs)) & 63) << 10) as u16,
    ];
    let light = match corner {
        0 => w3 >> 16,
        1 => w4,
        2 => w4 >> 12,
        _ => w5,
    } & 0xFFF;
    let light = (((light & 63) << 2) | (((light >> 6) & 63) << 10)) as u16;
    let g = (w1 >> (8 * i)) & 255;
    let [r, gr, b] = channels(w0).map(|t| g * t / 255);
    TerrainVertex {
        pos: [pos[0] as f32, pos[1] as f32, pos[2] as f32],
        uv,
        layer: (w3 & 0xFFFF) as u16,
        light,
        color: r | (gr << 8) | (b << 16) | (w0 & 0xFF00_0000),
    }
}

/// The compact layout of sorted solid quads with their tints (`SectionMesh::packed`), or
/// nothing when it would be no smaller than their vertices.
pub fn layout(solid: &[TerrainVertex], tints: &[u32]) -> Vec<[u32; 6]> {
    let quads = solid.as_chunks::<4>().0;
    let n = quads.len();
    if n == 0 {
        return Vec::new();
    }
    let m = n.min(tints.len());
    let pad_if_full = n.next_multiple_of(4) - n;
    let mut full = n - m;
    if full > 0 && n + pad_if_full + 4 * full >= 4 * n {
        return Vec::new();
    }

    UNPACKED.with_borrow_mut(|unpacked| {
        unpacked.clear();
        let mut out = Vec::with_capacity(n);
        for (i, (q, &t)) in quads[..m].iter().zip(&tints[..m]).enumerate() {
            if let Some(record) = pack_quad(q, t) {
                out.push(record);
            } else {
                full += 1;
                if n + pad_if_full + 4 * full >= 4 * n {
                    unpacked.clear();
                    return Vec::new();
                }
                out.push([0, 0, 0, 0, 0, FULL]);
                unpacked.push(i as u32);
            }
        }
        if full == 0 {
            return out;
        }
        let pad = pad_if_full;
        let final_len = n + pad + 4 * unpacked.len();
        out.reserve_exact(final_len.saturating_sub(out.len()));
        let mut next = n + pad;
        for &idx in unpacked.iter() {
            let i = idx as usize;
            out[i][0] = (next - i) as u32;
            next += 4;
        }
        out.resize(n + pad, [0; 6]);
        for &idx in unpacked.iter() {
            let q = &quads[idx as usize];
            out.extend_from_slice(bytemuck::cast_slice::<TerrainVertex, [u32; 6]>(q));
        }
        unpacked.clear();
        out
    })
}

/// Quads `layout` gave a record of their own.
#[inline]
pub fn packed_quads(layout: &[[u32; 6]], quads: usize) -> usize {
    layout
        .iter()
        .take(quads)
        .filter(|w| w[5] & FULL == 0)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINT: u32 = 0x7F_B238;

    /// An opaque colour the mesher makes of grey level `g` times `tint`.
    fn tinted(g: u32, tint: u32) -> u32 {
        let [r, gr, b] = channels(tint).map(|t| g * t / 255);
        r | gr << 8 | b << 16 | 0xFF00_0000
    }

    /// The top face of block (3, 15, 5), corners in `order`: tinted, smooth lit, with
    /// ambient occlusion darkening its corners differently.
    fn top(order: [usize; 4]) -> [TerrainVertex; 4] {
        let pos = [
            [3.0, 16.0, 5.0],
            [3.0, 16.0, 6.0],
            [4.0, 16.0, 6.0],
            [4.0, 16.0, 5.0],
        ];
        let uv = [[0, 0], [16 << 10, 0], [16 << 10, 16 << 10], [0, 16 << 10]];
        let grays = [200, 180, 160, 200];
        order.map(|i| TerrainVertex {
            pos: pos[i],
            uv: uv[i],
            layer: 7,
            light: 0xF0 | 0x40 << 8,
            color: tinted(grays[i], TINT),
        })
    }

    fn same(a: &TerrainVertex, b: &TerrainVertex) -> bool {
        bytemuck::bytes_of(a) == bytemuck::bytes_of(b)
    }

    #[test]
    fn a_whole_cube_face_takes_one_record_either_way_round() {
        for order in [[0, 1, 2, 3], [2, 3, 0, 1], [0, 3, 2, 1]] {
            let quad = top(order);
            let words = pack_quad(&quad, TINT).expect("a whole face on the block grid packs");
            for (corner, v) in quad.iter().enumerate() {
                assert!(
                    same(&packed_vertex(&words, corner), v),
                    "{order:?} corner {corner}"
                );
            }
        }
    }

    #[test]
    fn quads_off_the_grid_or_the_steps_keep_their_vertices() {
        // Half a block up: a slab's top.
        let mut slab = top([0, 1, 2, 3]);
        for v in &mut slab {
            v.pos[1] = 8.5;
        }
        assert!(pack_quad(&slab, TINT).is_none());
        // A UV between the 1/32 steps.
        let mut uv = top([0, 1, 2, 3]);
        uv[2].uv[0] += 1;
        assert!(pack_quad(&uv, TINT).is_none());
        // Light between the steps of 4.
        let mut light = top([0, 1, 2, 3]);
        light[1].light += 1;
        assert!(pack_quad(&light, TINT).is_none());
    }

    #[test]
    fn a_quad_without_a_record_points_at_its_own_vertices() {
        let mut odd = top([0, 1, 2, 3]);
        for v in &mut odd {
            v.pos[1] = 8.5;
        }
        let mut solid: Vec<TerrainVertex> = Vec::new();
        for _ in 0..4 {
            solid.extend(top([0, 1, 2, 3]));
        }
        solid.extend(odd);
        let out = layout(&solid, &[TINT; 5]);
        // Five records, padded to eight slots, then the odd quad's four vertices.
        assert_eq!(out.len(), 12);
        assert_eq!(packed_quads(&out, 5), 4);
        assert_eq!(out[4][5], FULL);
        let at = 4 + out[4][0] as usize;
        for (slot, v) in out[at..at + 4].iter().zip(&odd) {
            assert!(same(&bytemuck::cast::<[u32; 6], TerrainVertex>(*slot), v));
        }
        // Nothing smaller to gain: no layout at all.
        assert!(layout(&odd, &[TINT]).is_empty());
    }
}
