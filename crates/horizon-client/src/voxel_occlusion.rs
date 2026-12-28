//! Conservative, budgeted occlusion against full opaque block cross-sections.
//!
//! A covered projection rectangle proves that an entire bounding box is hidden.
//! Testing a few rays would miss openings between those rays.
use horizon_core::geometry::Aabb;
use std::cell::Cell;

const EPSILON: f64 = 1.0e-5;

pub struct Culler {
    pub camera: [f64; 3],
    remaining: Cell<usize>,
}

impl Culler {
    #[inline]
    pub fn new(camera: [f64; 3], budget: usize) -> Self {
        Self {
            camera,
            remaining: Cell::new(budget),
        }
    }

    /// Remaining block lookups in this frame's shared culling budget.
    #[inline]
    pub fn remaining(&self) -> usize {
        self.remaining.get()
    }

    /// Remove only this entity's completed camera-relative mesh when hidden.
    pub fn cull_vertices(
        &self,
        vertices: &mut Vec<crate::mesher::Vertex>,
        start: usize,
        opaque: impl FnMut([i32; 3]) -> bool,
    ) -> bool {
        let hidden = self.hidden(vertices, start, opaque);
        if hidden {
            vertices.truncate(start);
        }
        hidden
    }

    /// Whether this entity's completed camera-relative mesh (`vertices[start..]`) is hidden.
    #[inline]
    pub fn hidden(
        &self,
        vertices: &[crate::mesher::Vertex],
        start: usize,
        opaque: impl FnMut([i32; 3]) -> bool,
    ) -> bool {
        if self.remaining.get() == 0 {
            return false;
        }
        let Some((min, max)) = Self::bounds(self.camera, vertices, start) else {
            return false;
        };
        self.occluded(min, max, opaque)
    }

    /// Whether a declared world-space entity AABB is hidden. Entity model
    /// bounds receive the same small edge margin as mesh-derived bounds.
    #[inline]
    pub fn hidden_bounds(&self, bounds: Aabb, opaque: impl FnMut([i32; 3]) -> bool) -> bool {
        if self.remaining.get() == 0 {
            return false;
        }
        let Some((min, max)) = Self::aabb_bounds(bounds) else {
            return false;
        };
        self.occluded(min, max, opaque)
    }

    /// Whether camera-relative model bounds are hidden. This avoids building
    /// synthetic vertices when a renderer already has a conservative AABB.
    #[inline]
    pub fn hidden_camera_bounds(
        &self,
        lo: [f32; 3],
        hi: [f32; 3],
        opaque: impl FnMut([i32; 3]) -> bool,
    ) -> bool {
        if self.remaining.get() == 0
            || !self.camera[0].is_finite()
            || !self.camera[1].is_finite()
            || !self.camera[2].is_finite()
            || !lo[0].is_finite()
            || !lo[1].is_finite()
            || !lo[2].is_finite()
            || !hi[0].is_finite()
            || !hi[1].is_finite()
            || !hi[2].is_finite()
        {
            return false;
        }
        let min = [
            f64::from(lo[0].min(hi[0])) + self.camera[0] - 0.05,
            f64::from(lo[1].min(hi[1])) + self.camera[1] - 0.05,
            f64::from(lo[2].min(hi[2])) + self.camera[2] - 0.05,
        ];
        let max = [
            f64::from(lo[0].max(hi[0])) + self.camera[0] + 0.05,
            f64::from(lo[1].max(hi[1])) + self.camera[1] + 0.05,
            f64::from(lo[2].max(hi[2])) + self.camera[2] + 0.05,
        ];
        self.occluded(min, max, opaque)
    }

    /// World-space bounds expanded for floating-point and rasterization edges.
    #[inline]
    pub fn aabb_bounds(bounds: Aabb) -> Option<([f64; 3], [f64; 3])> {
        let lo = bounds.min_position();
        let hi = bounds.max_position();
        if !lo.x.is_finite()
            || !lo.y.is_finite()
            || !lo.z.is_finite()
            || !hi.x.is_finite()
            || !hi.y.is_finite()
            || !hi.z.is_finite()
            || lo.x > hi.x
            || lo.y > hi.y
            || lo.z > hi.z
        {
            return None;
        }
        Some((
            [lo.x - 0.05, lo.y - 0.05, lo.z - 0.05],
            [hi.x + 0.05, hi.y + 0.05, hi.z + 0.05],
        ))
    }

    /// World-space bounds from camera-relative vertices, grown for floating-point
    /// and rasterization edges. The asynchronous path sends these to its worker.
    #[inline]
    pub fn bounds(
        camera: [f64; 3],
        vertices: &[crate::mesher::Vertex],
        start: usize,
    ) -> Option<([f64; 3], [f64; 3])> {
        let slice = vertices.get(start..)?;
        let first = slice.first()?;
        if !camera[0].is_finite() || !camera[1].is_finite() || !camera[2].is_finite() {
            return None;
        }
        let [fx, fy, fz] = first.pos;
        if !fx.is_finite() || !fy.is_finite() || !fz.is_finite() {
            return None;
        }
        // Keep extrema in f32 during the vertex scan (f32 -> f64 is strictly
        // order-preserving on finite values), avoiding 3 f32->f64 conversions
        // per vertex and letting LLVM emit branchless minss/maxss instructions.
        let (mut min_x, mut min_y, mut min_z) = (fx, fy, fz);
        let (mut max_x, mut max_y, mut max_z) = (fx, fy, fz);
        for vertex in &slice[1..] {
            let [x, y, z] = vertex.pos;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return None;
            }
            if x < min_x {
                min_x = x;
            }
            if x > max_x {
                max_x = x;
            }
            if y < min_y {
                min_y = y;
            }
            if y > max_y {
                max_y = y;
            }
            if z < min_z {
                min_z = z;
            }
            if z > max_z {
                max_z = z;
            }
        }
        // Camera translation is monotonic, so offsetting the extrema is exact
        // and avoids three f64 additions for every scanned vertex.
        // Cover floating-point and rasterization edges as well as the vertices.
        let min = [
            (f64::from(min_x) + camera[0]) - 0.05,
            (f64::from(min_y) + camera[1]) - 0.05,
            (f64::from(min_z) + camera[2]) - 0.05,
        ];
        let max = [
            (f64::from(max_x) + camera[0]) + 0.05,
            (f64::from(max_y) + camera[1]) + 0.05,
            (f64::from(max_z) + camera[2]) + 0.05,
        ];
        Some((min, max))
    }

    /// Returns true only when a complete opaque block plane covers the bounds.
    /// Unknown blocks, invalid bounds and an exhausted lookup budget stay visible.
    #[inline]
    pub fn occluded(
        &self,
        min: [f64; 3],
        max: [f64; 3],
        mut opaque: impl FnMut([i32; 3]) -> bool,
    ) -> bool {
        let mut remaining = self.remaining.get();
        let hidden = Self::occluded_with_budget(self.camera, &mut remaining, min, max, &mut opaque);
        self.remaining.set(remaining);
        hidden
    }

    /// The worker-facing form of [`Self::occluded`]. Keeping the budget in a
    /// local integer avoids `Cell` loads and stores for every projected plane
    /// while preserving the same conservative lookup accounting.
    pub fn occluded_with_budget(
        camera: [f64; 3],
        remaining: &mut usize,
        min: [f64; 3],
        max: [f64; 3],
        mut opaque: impl FnMut([i32; 3]) -> bool,
    ) -> bool {
        if !camera[0].is_finite()
            || !camera[1].is_finite()
            || !camera[2].is_finite()
            || !min[0].is_finite()
            || !min[1].is_finite()
            || !min[2].is_finite()
            || !max[0].is_finite()
            || !max[1].is_finite()
            || !max[2].is_finite()
            || min[0] > max[0]
            || min[1] > max[1]
            || min[2] > max[2]
        {
            return false;
        }
        let mut best = (0, 0.0, 0.0);
        for a in 0..3 {
            let (gap, sign) = if camera[a] < min[a] {
                (min[a] - camera[a], 1.0)
            } else {
                (camera[a] - max[a], -1.0)
            };
            if gap > best.1 {
                best = (a, gap, sign);
            }
        }
        let (axis, gap, sign) = best;
        if !gap.is_finite() || gap <= EPSILON {
            return false;
        }
        let a0 = (axis + 1) % 3;
        let a1 = (axis + 2) % 3;
        let Some(mut cell) = floor_cell(camera[axis]) else {
            return false;
        };
        let step = if sign > 0.0 { 1 } else { -1 };
        if (f64::from(cell) + 0.5 - camera[axis]) * sign <= EPSILON {
            let Some(next) = cell.checked_add(step) else {
                return false;
            };
            cell = next;
        }
        // These two reciprocals are invariant for every plane along the ray.
        let denominator_min = (min[axis] - camera[axis]) * sign;
        let denominator_max = (max[axis] - camera[axis]) * sign;
        if !denominator_min.is_finite()
            || !denominator_max.is_finite()
            || denominator_min.abs() <= EPSILON
            || denominator_max.abs() <= EPSILON
        {
            return false;
        }
        let reciprocal_min = 1.0 / denominator_min;
        let reciprocal_max = 1.0 / denominator_max;
        let cam_axis = camera[axis];
        let cam_a0 = camera[a0];
        let cam_a1 = camera[a1];
        let tmin0 = min[a0] - cam_a0;
        let tmin1 = min[a1] - cam_a1;
        let tmax0 = max[a0] - cam_a0;
        let tmax1 = max[a1] - cam_a1;
        let depth_limit = gap - EPSILON;
        loop {
            let depth = (f64::from(cell) + 0.5 - cam_axis) * sign;
            if depth >= depth_limit || *remaining == 0 {
                return false;
            }
            let t_min = depth * reciprocal_min;
            let t_max = depth * reciprocal_max;
            // Since t_min > 0, t_max > 0 and tmin <= tmax, the lower bound only
            // depends on tmin and the upper bound only depends on tmax.
            let p0_min_a = cam_a0 + t_min * tmin0;
            let p0_min_b = cam_a0 + t_max * tmin0;
            let p0_max_a = cam_a0 + t_min * tmax0;
            let p0_max_b = cam_a0 + t_max * tmax0;
            let p1_min_a = cam_a1 + t_min * tmin1;
            let p1_min_b = cam_a1 + t_max * tmin1;
            let p1_max_a = cam_a1 + t_min * tmax1;
            let p1_max_b = cam_a1 + t_max * tmax1;
            if !p0_min_a.is_finite()
                || !p0_min_b.is_finite()
                || !p0_max_a.is_finite()
                || !p0_max_b.is_finite()
                || !p1_min_a.is_finite()
                || !p1_min_b.is_finite()
                || !p1_max_a.is_finite()
                || !p1_max_b.is_finite()
            {
                return false;
            }
            let lo0 = p0_min_a.min(p0_min_b);
            let hi0 = p0_max_a.max(p0_max_b);
            let lo1 = p1_min_a.min(p1_min_b);
            let hi1 = p1_max_a.max(p1_max_b);
            let (Some(x0), Some(x1), Some(y0), Some(y1)) = (
                floor_cell(lo0 - EPSILON),
                floor_cell(hi0 + EPSILON),
                floor_cell(lo1 - EPSILON),
                floor_cell(hi1 + EPSILON),
            ) else {
                return false;
            };
            let center_x = x0 + ((i64::from(x1) - i64::from(x0)) / 2) as i32;
            let center_y = y0 + ((i64::from(y1) - i64::from(y0)) / 2) as i32;
            let mut pos = [0; 3];
            pos[axis] = cell;
            pos[a0] = center_x;
            pos[a1] = center_y;
            *remaining -= 1;
            if opaque(pos) {
                if x0 == x1 && y0 == y1 {
                    return true;
                }
                let area = (i64::from(x1) - i64::from(x0) + 1)
                    .checked_mul(i64::from(y1) - i64::from(y0) + 1)
                    .and_then(|n| usize::try_from(n).ok());
                let Some(additional) = area.and_then(|n| n.checked_sub(1)) else {
                    return false;
                };
                if additional > *remaining {
                    return false;
                }
                // Keep Y in the inner loop for X-facing planes. This keeps
                // consecutive probes in one chunk column. Charge only probes
                // actually visited when a gap short-circuits the rectangle.
                let mut covered = true;
                if a0 == 1 {
                    'rect_y: for y in y0..=y1 {
                        pos[a1] = y;
                        for x in x0..=x1 {
                            if x == center_x && y == center_y {
                                continue;
                            }
                            *remaining -= 1;
                            pos[a0] = x;
                            if !opaque(pos) {
                                covered = false;
                                break 'rect_y;
                            }
                        }
                    }
                } else {
                    'rect_x: for x in x0..=x1 {
                        pos[a0] = x;
                        for y in y0..=y1 {
                            if x == center_x && y == center_y {
                                continue;
                            }
                            *remaining -= 1;
                            pos[a1] = y;
                            if !opaque(pos) {
                                covered = false;
                                break 'rect_x;
                            }
                        }
                    }
                }
                if covered {
                    return true;
                }
            }
            let Some(next) = cell.checked_add(step) else {
                return false;
            };
            cell = next;
        }
    }
}

#[inline]
fn floor_cell(value: f64) -> Option<i32> {
    let n = value.floor();
    (n.is_finite() && n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX)).then_some(n as i32)
}

#[cfg(test)]
#[path = "voxel_occlusion_tests.rs"]
mod tests;
