//! Fluid surfaces following `FluidRenderer.tesselate`: corner heights, face
//! occlusion against neighbour shapes, flow-rotated top UVs, the water overlay
//! beside glass and leaves, back faces, cardinal shading and max(self, above)
//! light.
use super::{
    Info, MeshTables, Padded, SectionMesh, TerrainVertex, fluid_face, lighting, pack_coords,
    pack_rgb, pi,
};
use horizon_core::{
    geometry::{Axis, Direction, VoxelShape, trig},
    position::BlockPos,
};
use horizon_world::{
    fluid::{FluidKind, FluidState},
    fluid_flow::{FluidFlowWorld, flow_at},
};
use std::{convert::Infallible, sync::OnceLock};

/// `FluidRenderer.MAX_FLUID_HEIGHT`.
const MAX_HEIGHT: f32 = 0.888_888_9;
const EPSILON: f32 = 0.001;
/// `super::step_index` of the unit steps of the padded index: one block east
/// (+x), one south (+z), one up (+y).
const X_STEP: isize = 1;
const P_STEP: isize = super::P as isize;
const UP: isize = super::step_index([0, 1, 0]);

/// For the occlusion face toward `direction`: the height from the bottom over
/// which its slice flush with the `direction` side covers the whole width
/// (vertical faces: 1 when the whole square is covered, else 0). This is what
/// `Shapes.blockOccludes` decides for a fluid box of a given height.
pub(super) fn coverage(shape: &VoxelShape, direction: Direction) -> f32 {
    let boxes = shape.boxes();
    if boxes.is_empty() {
        return 0.0;
    }
    let (axis, u, v) = match direction {
        Direction::Down | Direction::Up => (Axis::Y, Axis::X, Axis::Z),
        Direction::North | Direction::South => (Axis::Z, Axis::X, Axis::Y),
        Direction::West | Direction::East => (Axis::X, Axis::Z, Axis::Y),
    };
    let positive = matches!(
        direction,
        Direction::Up | Direction::South | Direction::East
    );
    if boxes.len() == 1 {
        let b = &boxes[0];
        let flush = if positive {
            b.max(axis) >= 1.0 - 1e-7
        } else {
            b.min(axis) <= 1e-7
        };
        if !flush {
            return 0.0;
        }
        let covered = if b.min(u) <= 1e-7
            && b.max(u) >= 1.0 - 1e-7
            && b.min(v) <= 0.0
            && b.max(v) > 0.0
        {
            b.max(v).min(1.0)
        } else {
            0.0
        };
        if matches!(direction, Direction::Down | Direction::Up) && covered < 1.0 {
            return 0.0;
        }
        return covered as f32;
    }
    let rects: Vec<[f64; 4]> = boxes
        .iter()
        .filter(|b| {
            if positive {
                b.max(axis) >= 1.0 - 1e-7
            } else {
                b.min(axis) <= 1e-7
            }
        })
        .map(|b| [b.min(u), b.max(u), b.min(v), b.max(v)])
        .collect();
    if rects.is_empty() {
        return 0.0;
    }
    let mut cuts: Vec<f64> = Vec::with_capacity(rects.len() * 2 + 2);
    cuts.push(0.0);
    cuts.push(1.0);
    for r in &rects {
        if (0.0..=1.0).contains(&r[2]) {
            cuts.push(r[2]);
        }
        if (0.0..=1.0).contains(&r[3]) {
            cuts.push(r[3]);
        }
    }
    cuts.sort_unstable_by(f64::total_cmp);
    cuts.dedup();
    let mut spans: Vec<(f64, f64)> = Vec::with_capacity(rects.len());
    let mut covered = 0.0;
    for w in cuts.windows(2) {
        let middle = (w[0] + w[1]) * 0.5;
        spans.clear();
        for r in &rects {
            if r[2] <= middle && middle <= r[3] {
                spans.push((r[0], r[1]));
            }
        }
        spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut reach = 0.0f64;
        for &(lo, hi) in &spans {
            if lo > reach + 1e-7 {
                break;
            }
            reach = reach.max(hi);
        }
        if reach < 1.0 - 1e-7 {
            break;
        }
        covered = w[1];
    }
    if matches!(direction, Direction::Down | Direction::Up) && covered < 1.0 {
        return 0.0;
    }
    covered as f32
}
/// `isFaceOccludedByState` for a fluid box `height` tall against `state`'s
/// face opposite `direction`.
#[inline]
fn occluded_by(direction: Direction, height: f32, state: &Info) -> bool {
    let opposite = direction.opposite() as usize;
    match state.face[opposite] {
        0 => false,
        1 => direction != Direction::Up || height == 1.0,
        _ => match direction {
            Direction::Up => {
                f64::from(height) >= 1.0 - 1e-7 && state.cover[Direction::Down as usize] >= 1.0
            }
            Direction::Down => state.cover[Direction::Up as usize] >= 1.0,
            _ => f64::from(height) <= f64::from(state.cover[opposite]) + 1e-7,
        },
    }
}
/// `isFaceOccludedBySelf`: the cell's own occlusion face toward `direction`.
#[inline]
fn occluded_by_self(state: &Info, direction: Direction) -> bool {
    match state.face[direction as usize] {
        0 => false,
        1 => true,
        _ => state.cover[direction as usize] >= 1.0,
    }
}
/// `Mth.atan2`: the client's table-driven arctangent.
fn atan2(mut y: f64, mut x: f64) -> f64 {
    static TABLES: OnceLock<([f64; 257], [f64; 257])> = OnceLock::new();
    let (asin, cos) = TABLES.get_or_init(|| {
        let mut asin = [0.0f64; 257];
        let mut cos = [0.0f64; 257];
        for i in 0..257 {
            let a = (f64::from(i as u32) / 256.0).asin();
            asin[i] = a;
            cos[i] = a.cos();
        }
        (asin, cos)
    });
    let frac_bias = f64::from_bits(4_805_340_802_404_319_232);
    let d2 = x * x + y * y;
    if d2.is_nan() {
        return f64::NAN;
    }
    let negative_y = y < 0.0;
    if negative_y {
        y = -y;
    }
    let negative_x = x < 0.0;
    if negative_x {
        x = -x;
    }
    let steep = y > x;
    if steep {
        std::mem::swap(&mut x, &mut y);
    }
    // Mth.fastInvSqrt
    let half = 0.5 * d2;
    let mut r = f64::from_bits((6_910_469_410_427_058_090i64 - (d2.to_bits() as i64 >> 1)) as u64);
    r *= 1.5 - half * r * r;
    x *= r;
    y *= r;
    let yp = frac_bias + y;
    let index = yp.to_bits() as i32 as usize;
    let s_phi = yp - frac_bias;
    let sd = y * cos[index] - x * s_phi;
    let mut theta = asin[index] + (6.0 + sd * sd) * sd * 0.166_666_666_666_666_66;
    if steep {
        theta = std::f64::consts::FRAC_PI_2 - theta;
    }
    if negative_x {
        theta = std::f64::consts::PI - theta;
    }
    if negative_y {
        theta = -theta;
    }
    theta
}
/// The padded section as `FlowingFluid.getFlow` sees it (section-relative positions).
struct FlowView<'a> {
    pad: &'a Padded,
    info: &'a [Info],
}
impl FlowView<'_> {
    #[inline(always)]
    fn id(&self, p: BlockPos) -> u32 {
        self.pad.blocks[pi(p.x, p.y, p.z)]
    }
}
impl FluidFlowWorld for FlowView<'_> {
    type Error = Infallible;
    type Block = u32;
    #[inline(always)]
    fn fluid(&mut self, p: BlockPos) -> Result<FluidState, Infallible> {
        Ok(self.info[self.id(p) as usize].fluid)
    }
    #[inline(always)]
    fn block(&mut self, p: BlockPos) -> Result<u32, Infallible> {
        Ok(self.id(p))
    }
    #[inline(always)]
    fn blocks_fluid_flow(&self, state: u32) -> bool {
        self.info[state as usize].blocks_flow
    }
    #[inline(always)]
    fn is_ice_class(&self, state: u32) -> bool {
        self.info[state as usize].ice
    }
    #[inline(always)]
    fn is_face_sturdy(
        &mut self,
        state: u32,
        _: BlockPos,
        d: Direction,
    ) -> Result<bool, Infallible> {
        Ok(self.info[state as usize].sturdy & 1 << d as u8 != 0)
    }
}
/// Whether a `shaders/` pack's fluid top with these corner heights is split into triangles along
/// its north-east to south-west diagonal, as Iris 1.11.7 draws it, rather than along vanilla's
/// north-west to south-east one (`FluidRenderer.tesselate` puts its vertices NW, SW, SE, NE, and
/// `RenderSystem`'s quad indices join vertex 0 to 2).
///
/// Our probe packs' readings of Iris (#8464) fit this: a top is split along the diagonal whose
/// corners differ more in height, and a top whose north-west and south-east corners are level
/// (a still, flat top among them) along north-east to south-west. It is a fit, not Iris's code:
/// it covers every lava top we read and every still top but one, and misses 26 of the 343 water
/// tops we read (undiagnosed).
#[inline]
pub(super) fn splits_north_east(nw: f32, ne: f32, sw: f32, se: f32) -> bool {
    let (along_nw, along_ne) = ((nw - se).abs(), (ne - sw).abs());
    along_nw < along_ne || along_nw == 0.0
}
/// Emits one fluid cell at section-relative `[x, y, z]`.
/// `(nether, shader_pack_lighting, separate_ao, shader_pack)`: the Nether's face shading, only the
/// up-face value when a shader pack lights the faces (`Mesher::shader_pack_lighting`), whether to
/// keep pure alpha for separate AO, and whether a `shaders/` pack draws the terrain
/// (`Mesher::shader_pack`: tops split as Iris splits them, [`splits_north_east`]).
pub(super) fn tesselate(
    tables: &MeshTables,
    (nether, shader_pack_lighting, separate_ao, shader_pack): (bool, bool, bool, bool),
    pad: &Padded,
    water_color: u32,
    out: &mut SectionMesh,
    [x, y, z]: [i32; 3],
) {
    use horizon_assets::model::Direction as D;
    let info = &tables.info;
    // The cell's own padded index: every other cell sampled here is a constant
    // step from it (`super::step_index`), so no `pi` per sample.
    let cell = pi(x, y, z) as isize;
    let at = |step: isize| &info[pad.blocks[(cell + step) as usize] as usize];
    let me = at(0);
    let kind = me.fluid.kind();
    let same = |s: &Info| s.fluid.kind().same_family(kind);
    let down = at(super::OFFSETS[Direction::Down as usize]);
    let up = at(super::OFFSETS[Direction::Up as usize]);
    let north = at(super::OFFSETS[Direction::North as usize]);
    let south = at(super::OFFSETS[Direction::South as usize]);
    let west = at(super::OFFSETS[Direction::West as usize]);
    let east = at(super::OFFSETS[Direction::East as usize]);
    let render_up = !same(up);
    let render_down = !same(down)
        && !occluded_by_self(me, Direction::Down)
        && !occluded_by(Direction::Down, MAX_HEIGHT, down);
    let sides = [
        !same(north) && !occluded_by_self(me, Direction::North),
        !same(south) && !occluded_by_self(me, Direction::South),
        !same(west) && !occluded_by_self(me, Direction::West),
        !same(east) && !occluded_by_self(me, Direction::East),
    ];
    let any_side = sides[0] | sides[1] | sides[2] | sides[3];
    if !render_up && !render_down && !any_side {
        return;
    }
    let (mut ne, mut nw, mut se, mut sw) = (1.0f32, 1.0f32, 1.0f32, 1.0f32);
    if render_up || any_side {
        let height_of = |s: &Info, above_step: isize| -> f32 {
            if same(s) {
                if same(at(above_step)) {
                    1.0
                } else {
                    s.fluid.own_height()
                }
            } else if !s.legacy_solid {
                0.0
            } else {
                -1.0
            }
        };
        let own = if same(me) {
            if !render_up {
                1.0
            } else {
                me.fluid.own_height()
            }
        } else if !me.legacy_solid {
            0.0
        } else {
            -1.0
        };
        if own < 1.0 {
            let n = height_of(north, -P_STEP + UP);
            let s = height_of(south, P_STEP + UP);
            let e = height_of(east, X_STEP + UP);
            let w = height_of(west, -X_STEP + UP);
            let (own_num, own_den) = if own >= 0.8 {
                (own * 10.0, 10.0)
            } else if own >= 0.0 {
                (own, 1.0)
            } else {
                (0.0, 0.0)
            };
            // calculateAverageHeight(self, height2, height1, corner)
            let average = |h2: f32, h1: f32, corner: isize| -> f32 {
                if h1 >= 1.0 || h2 >= 1.0 {
                    return 1.0;
                }
                let mut sum0 = 0.0f32;
                let mut sum1 = 0.0f32;
                fn add(sum0: &mut f32, sum1: &mut f32, h: f32) {
                    if h >= 0.8 {
                        *sum0 += h * 10.0;
                        *sum1 += 10.0;
                    } else if h >= 0.0 {
                        *sum0 += h;
                        *sum1 += 1.0;
                    }
                }
                if h1 > 0.0 || h2 > 0.0 {
                    let hc = height_of(at(corner), corner + UP);
                    if hc >= 1.0 {
                        return 1.0;
                    }
                    add(&mut sum0, &mut sum1, hc);
                }
                if own_den != 0.0 {
                    sum0 += own_num;
                    sum1 += own_den;
                }
                add(&mut sum0, &mut sum1, h1);
                add(&mut sum0, &mut sum1, h2);
                sum0 / sum1
            };
            ne = average(n, e, X_STEP - P_STEP);
            nw = average(n, w, -X_STEP - P_STEP);
            se = average(s, e, X_STEP + P_STEP);
            sw = average(s, w, -X_STEP + P_STEP);
        }
    }
    let render_up_visible =
        render_up && !occluded_by(Direction::Up, nw.min(sw).min(se.min(ne)), up);
    if !render_up_visible && !render_down && !any_side {
        return;
    }
    let cardinal = |d: D| {
        if shader_pack_lighting {
            lighting::pack_flat(nether)
        } else {
            lighting::cardinal(nether, d)
        }
    };
    let water = matches!(kind, FluidKind::Water | FluidKind::FlowingWater);
    let tint = if water {
        water_color & 0xFF_FFFF
    } else {
        0xFF_FFFF
    };
    let (tr, tg, tb) = (
        ((tint >> 16) & 255) as i32,
        ((tint >> 8) & 255) as i32,
        (tint & 255) as i32,
    );
    let emission = if water {
        0
    } else {
        crate::mesher::hdr_tier("lava", 15)
    };
    let color = |by: f32| {
        let rgb = [
            lighting::scale(tr, by) as u32,
            lighting::scale(tg, by) as u32,
            lighting::scale(tb, by) as u32,
        ];
        if separate_ao {
            pack_rgb(rgb)
        } else {
            crate::mesher::emitting(pack_rgb(rgb), emission)
        }
    };
    let self_coords = lighting::coords_at(pad, me, cell as usize);
    let self_light = if render_up_visible || any_side {
        pack_coords(lighting::max_coords(
            self_coords,
            lighting::coords_at(pad, up, (cell + UP) as usize),
        ))
    } else {
        0
    };
    let (still, flow, overlay) = if water {
        (
            tables.water_still,
            tables.water_flow,
            Some(tables.water_overlay),
        )
    } else {
        (tables.lava_still, tables.lava_flow, None)
    };
    let target = if water {
        &mut out.translucent
    } else {
        &mut out.solid
    };
    let mut sprite_layers = [0u16; 3];
    let mut sprite_count = 0usize;
    let mut quad = |v: [([f32; 3], [f32; 2]); 4],
                    layer: u16,
                    color: u32,
                    light: u16,
                    back: bool,
                    face: usize| {
        if tables.is_animated(layer) && !sprite_layers[..sprite_count].contains(&layer) {
            sprite_layers[sprite_count] = layer;
            sprite_count += 1;
        }
        let color = if separate_ao {
            color
        } else {
            fluid_face(color, face)
        };
        let v0 = TerrainVertex::new(v[0].0, v[0].1, layer, color, light);
        let v1 = TerrainVertex::new(v[1].0, v[1].1, layer, color, light);
        let v2 = TerrainVertex::new(v[2].0, v[2].1, layer, color, light);
        let v3 = TerrainVertex::new(v[3].0, v[3].1, layer, color, light);
        if back {
            target.extend_from_slice(&[v0, v1, v2, v3, v0, v3, v2, v1]);
        } else {
            target.extend_from_slice(&[v0, v1, v2, v3]);
        }
    };
    let (fx, fy, fz) = (x as f32, y as f32, z as f32);
    let bottom = if render_down { EPSILON } else { 0.0 };
    if render_up_visible {
        nw -= EPSILON;
        sw -= EPSILON;
        se -= EPSILON;
        ne -= EPSILON;
        let flow_vector = flow_at(
            &mut FlowView { pad, info },
            me.fluid,
            BlockPos::new(x, y, z),
        )
        .unwrap_or_else(|e| match e {});
        let (layer, uv) = if flow_vector.x == 0.0 && flow_vector.z == 0.0 {
            (still, [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]])
        } else {
            let angle =
                atan2(flow_vector.z, flow_vector.x) as f32 - std::f64::consts::FRAC_PI_2 as f32;
            let s = trig::sin(f64::from(angle)) * 0.25;
            let c = trig::cos(f64::from(angle)) * 0.25;
            (
                flow,
                [
                    [0.5 + (-c - s), 0.5 + (-c + s)],
                    [0.5 + (-c + s), 0.5 + (c + s)],
                    [0.5 + (c + s), 0.5 + (c - s)],
                    [0.5 + (c - s), 0.5 + (-c - s)],
                ],
            )
        };
        // FluidState.shouldRenderBackwardUpFace over the 3x3 cells above.
        // Since `render_up` already proved `!same(up)`, check the centre cell first.
        let backward = !up.solid
            || [
                UP - X_STEP - P_STEP,
                UP - X_STEP,
                UP - X_STEP + P_STEP,
                UP - P_STEP,
                UP + P_STEP,
                UP + X_STEP - P_STEP,
                UP + X_STEP,
                UP + X_STEP + P_STEP,
            ]
            .into_iter()
            .any(|step| {
                let s = at(step);
                !same(s) && !s.solid
            });
        let mut corners = [
            ([fx, fy + nw, fz], uv[0]),
            ([fx, fy + sw, fz + 1.0], uv[1]),
            ([fx + 1.0, fy + se, fz + 1.0], uv[2]),
            ([fx + 1.0, fy + ne, fz], uv[3]),
        ];
        // Starting from the south-west corner joins it to the north-east one (0 to 2), with the
        // same winding.
        if shader_pack && splits_north_east(nw, ne, sw, se) {
            corners.rotate_left(1);
        }
        quad(
            corners,
            layer,
            color(cardinal(D::Up)),
            self_light,
            backward,
            Direction::Up as usize,
        );
    }
    if render_down {
        let y0 = fy + bottom;
        let down_light = pack_coords(lighting::max_coords(
            lighting::coords_at(pad, down, (cell - UP) as usize),
            self_coords,
        ));
        quad(
            [
                ([fx, y0, fz], [0.0, 0.0]),
                ([fx + 1.0, y0, fz], [1.0, 0.0]),
                ([fx + 1.0, y0, fz + 1.0], [1.0, 1.0]),
                ([fx, y0, fz + 1.0], [0.0, 1.0]),
            ],
            still,
            color(cardinal(D::Down)),
            down_light,
            false,
            Direction::Down as usize,
        );
    }
    if any_side {
        let up_shade = cardinal(D::Up);
        let side_neighbors = [
            (Direction::North, north),
            (Direction::South, south),
            (Direction::West, west),
            (Direction::East, east),
        ];
        for (i, &(d, face_state)) in side_neighbors.iter().enumerate() {
            if !sides[i] {
                continue;
            }
            let (h0, h1, [x0, z0], [x1, z1]) = match d {
                Direction::North => (nw, ne, [fx, fz + EPSILON], [fx + 1.0, fz + EPSILON]),
                Direction::South => (
                    se,
                    sw,
                    [fx + 1.0, fz + 1.0 - EPSILON],
                    [fx, fz + 1.0 - EPSILON],
                ),
                Direction::West => (sw, nw, [fx + EPSILON, fz + 1.0], [fx + EPSILON, fz]),
                _ => (
                    ne,
                    se,
                    [fx + 1.0 - EPSILON, fz],
                    [fx + 1.0 - EPSILON, fz + 1.0],
                ),
            };
            if occluded_by(d, h0.max(h1), face_state) {
                continue;
            }
            let (layer, is_overlay) = match overlay {
                Some(layer) if face_state.overlay => (layer, true),
                _ => (flow, false),
            };
            // Vanilla's side is the up value times the side's; a shader pack's has no side factor.
            let side = if shader_pack_lighting {
                1.0
            } else if matches!(d, Direction::North | Direction::South) {
                cardinal(D::North)
            } else {
                cardinal(D::West)
            };
            let (v0, v1) = ((1.0 - h0) * 0.5, (1.0 - h1) * 0.5);
            quad(
                [
                    ([x0, fy + h0, z0], [0.0, v0]),
                    ([x1, fy + h1, z1], [0.5, v1]),
                    ([x1, fy + bottom, z1], [0.5, 0.5]),
                    ([x0, fy + bottom, z0], [0.0, 0.5]),
                ],
                layer,
                color(up_shade * side),
                self_light,
                !is_overlay,
                d as usize,
            );
        }
    }
    if sprite_count > 0 {
        out.sprite_layers
            .extend_from_slice(&sprite_layers[..sprite_count]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atan2_follows_the_table_approximation() {
        for (y, x) in [
            (1.0, 0.0),
            (0.0, 1.0),
            (-0.5, 0.25),
            (0.3, -0.9),
            (-1.0, -1.0),
            (0.1, 0.7),
        ] {
            let exact = f64::atan2(y, x);
            assert!((atan2(y, x) - exact).abs() < 1e-6, "{y} {x}");
        }
        assert!(atan2(f64::NAN, 1.0).is_nan());
    }
    /// Corner heights read back from Iris 1.11.7 with a probe pack of ours (#8464), from water
    /// and lava spreading over a floor and from a still lake, and whether Iris split each top
    /// along north-east to south-west. Each height is the vanilla average it reads as (for
    /// example 13/27 for 0.48047 + 0.001), less `FluidRenderer`'s 0.001.
    #[test]
    fn fluid_tops_split_where_iris_splits_them() {
        let h = |num: f32, den: f32| num / den - 0.001;
        // (north-west, north-east, south-west, south-east)
        let cases = [
            // Still and flat: a lake's water, a lava pool.
            ([h(8.0, 9.0); 4], true),
            ([h(96.0, 117.0); 4], true),
            // Level along one axis: both diagonals equally steep.
            (
                [h(5.0, 9.0), h(13.0, 27.0), h(5.0, 9.0), h(13.0, 27.0)],
                false,
            ),
            (
                [h(100.0, 117.0), h(100.0, 117.0), h(2.0, 3.0), h(2.0, 3.0)],
                false,
            ),
            // North-west to south-east steeper.
            ([h(5.0, 9.0), h(4.0, 9.0), h(4.0, 9.0), h(7.0, 18.0)], false),
            ([h(7.0, 18.0), h(4.0, 9.0), h(4.0, 9.0), h(5.0, 9.0)], false),
            ([h(5.0, 6.0), h(4.0, 9.0), h(2.0, 9.0), h(2.0, 9.0)], false),
            // North-east to south-west steeper.
            ([h(1.0, 2.0), h(5.0, 9.0), h(7.0, 18.0), h(4.0, 9.0)], true),
            (
                [h(4.0, 9.0), h(2.0, 9.0), h(96.0, 117.0), h(4.0, 9.0)],
                true,
            ),
            // North-west and south-east level: a saddle.
            ([h(4.0, 9.0), h(7.0, 18.0), h(7.0, 18.0), h(4.0, 9.0)], true),
        ];
        for ([nw, ne, sw, se], iris) in cases {
            assert_eq!(
                splits_north_east(nw, ne, sw, se),
                iris,
                "{:?}",
                [nw, ne, sw, se]
            );
        }
    }
    #[test]
    fn coverage_of_full_and_partial_faces() {
        assert_eq!(coverage(&VoxelShape::block(), Direction::North), 1.0);
        assert_eq!(coverage(&VoxelShape::block(), Direction::Up), 1.0);
        assert_eq!(coverage(&VoxelShape::empty(), Direction::East), 0.0);
        // A bottom slab covers the lower half of each side and the whole floor.
        let slab = VoxelShape::from_cube([1, 2, 1], &[true, false]).unwrap();
        assert_eq!(coverage(&slab, Direction::South), 0.5);
        assert_eq!(coverage(&slab, Direction::Down), 1.0);
        assert_eq!(coverage(&slab, Direction::Up), 0.0);
    }
}
