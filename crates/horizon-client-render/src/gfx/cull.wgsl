// Occlusion culling of solid section draws (gfx/cull.rs).

struct Params {
    // This frame's test: a test that sees its box stores the number.
    stamp: u32,
    // Boxes covering more than this share of the screen count as seen.
    big: f32,
}
// The leading member of terrain.wgsl's Globals.
struct Globals {
    view_proj: mat4x4<f32>,
}

// One test per section or far tile: its visible index (which names its
// origin), then its draws in `phase2` for each solid pass (gfx/cull.rs's
// `place`): the first pass's first draw, both passes' draw counts (the
// second's in the high 16 bits), the second pass's first draw. No draws:
// phase 1 drew it, and the test only tells whether it is still in sight.
// Then its box's lowest and highest corner around the origin (a section's:
// -1 and 17, `SECTION_BOX`).
struct Test {
    data: vec4<u32>,
    low: vec4<f32>,
    high: vec4<f32>,
}
@group(0) @binding(0) var<storage, read> tests: array<Test>;
// Per test: the stamp of the frame whose test saw the box.
@group(0) @binding(1) var<storage, read_write> results: array<u32>;
// Phase 2's draws, 5 words each, with instance counts of 0 until seen.
@group(0) @binding(2) var<storage, read_write> phase2: array<u32>;
// Camera-relative origin of each visible section.
@group(0) @binding(3) var<storage, read> origins: array<vec4<f32>>;
@group(0) @binding(4) var<uniform> globals: Globals;
@group(0) @binding(5) var<uniform> params: Params;

// The corners (bit 0: x, bit 1: y, bit 2: z) of the box's 12 triangles,
// counter-clockwise seen from outside.
const CORNERS = array<u32, 36>(
    0u, 6u, 2u, 0u, 4u, 6u, 1u, 3u, 7u, 1u, 7u, 5u, 0u, 1u, 5u, 0u, 5u, 4u,
    2u, 7u, 3u, 2u, 6u, 7u, 0u, 3u, 1u, 0u, 2u, 3u, 4u, 5u, 7u, 4u, 7u, 6u,
);

struct Box {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) test: u32,
}

fn corner(origin: vec3<f32>, low: vec3<f32>, high: vec3<f32>, c: u32) -> vec3<f32> {
    return origin + vec3(
        select(low.x, high.x, (c & 1u) != 0u),
        select(low.y, high.y, (c & 2u) != 0u),
        select(low.z, high.z, (c & 4u) != 0u),
    );
}

// Each tested section's or far tile's box, grown by a block (block models
// reach one block out of their cell), drawn after phase 1 against its depth
// with back faces culled: a front face fragment that passes the depth test
// is the box's nearest point on that pixel in front of phase 1's depth, so
// the section may show there. A box failing everywhere would have every
// fragment of its section fail the depth test against the final depth,
// which is only nearer.
@vertex
fn vs_box(@builtin(vertex_index) v: u32, @builtin(instance_index) t: u32) -> Box {
    let test = tests[t];
    let origin = origins[test.data.x].xyz;
    let low = test.low.xyz;
    let high = test.high.xyz;
    var out: Box;
    out.test = t;
    // A box within a block of the camera may cross the near plane, which
    // clips its front faces away: mark it seen immediately without projecting
    // its eight corners.
    let near = all(origin < vec3(1.0) - low) && all(origin > vec3(-1.0) - high);
    if near {
        var p = vec2(-1.0, 1.0);
        if v == 1u {
            p.y -= 0.05;
        } else if v == 2u {
            p.x += 0.05;
        }
        out.position = select(vec4(0.0, 0.0, 0.0, 1.0), vec4(p, 1.0, 1.0), v < 3u);
        return out;
    }
    // Project the base corner once and reuse the three scaled basis vectors for
    // the remaining seven corners and the output vertex.
    let ext = high - low;
    let p000 = globals.view_proj * vec4(origin + low, 1.0);
    let dx = globals.view_proj[0] * ext.x;
    let dy = globals.view_proj[1] * ext.y;
    let dz = globals.view_proj[2] * ext.z;
    let p100 = p000 + dx;
    let p010 = p000 + dy;
    let p110 = p100 + dy;
    let p001 = p000 + dz;
    let p101 = p100 + dz;
    let p011 = p010 + dz;
    let p111 = p110 + dz;
    let behind = p000.w <= 0.0 || p100.w <= 0.0 || p010.w <= 0.0 || p110.w <= 0.0
        || p001.w <= 0.0 || p101.w <= 0.0 || p011.w <= 0.0 || p111.w <= 0.0;
    if !behind {
        let q0 = p000.xy / p000.w;
        let q1 = p100.xy / p100.w;
        let q2 = p010.xy / p010.w;
        let q3 = p110.xy / p110.w;
        let q4 = p001.xy / p001.w;
        let q5 = p101.xy / p101.w;
        let q6 = p011.xy / p011.w;
        let q7 = p111.xy / p111.w;
        let lo = min(min(min(q0, q1), min(q2, q3)), min(min(q4, q5), min(q6, q7)));
        let hi = max(max(max(q0, q1), max(q2, q3)), max(max(q4, q5), max(q6, q7)));
        let size = max(min(hi, vec2(1.0)) - max(lo, vec2(-1.0)), vec2(0.0));
        // A box over a large part of the screen is nearly always in sight and
        // costly to test: count it seen through a small triangle at nearest depth.
        if size.x * size.y > params.big * 4.0 {
            var p = vec2(-1.0, 1.0);
            if v == 1u {
                p.y -= 0.05;
            } else if v == 2u {
                p.x += 0.05;
            }
            out.position = select(vec4(0.0, 0.0, 0.0, 1.0), vec4(p, 1.0, 1.0), v < 3u);
            return out;
        }
    }
    let c = CORNERS[v];
    var pos = p000;
    if (c & 1u) != 0u { pos += dx; }
    if (c & 2u) != 0u { pos += dy; }
    if (c & 4u) != 0u { pos += dz; }
    out.position = pos;
    return out;
}

// The box is seen at this fragment: store the stamp, and give its phase 2
// draws their instance.
fn see(t: u32) {
    if results[t] != params.stamp {
        results[t] = params.stamp;
        let test = tests[t].data;
        for (var k = 0u; k < (test.z & 0xffffu); k++) {
            phase2[(test.y + k) * 5u + 1u] = 1u;
        }
        for (var k = 0u; k < (test.z >> 16u); k++) {
            phase2[(test.w + k) * 5u + 1u] = 1u;
        }
    }
}

// Phase 1's depth, where the test runs in the shader (gfx/cull.rs). A depth
// view bound as an unfilterable float: naga's GLSL backend cannot `textureLoad`
// a depth texture, and the texel is the same value.
@group(1) @binding(0) var depth: texture_2d<f32>;

// The world pass's reversed depth test, greater or equal passing, made here:
// where it cannot be forced before a shader that writes storage, a fragment
// that fails it would still write. Where it can, `fs_box_early` (cull.rs)
// runs only for the fragments that pass it.
@fragment
fn fs_box(in: Box) {
    if in.position.z >= textureLoad(depth, vec2<u32>(in.position.xy), 0).r {
        see(in.test);
    }
}
