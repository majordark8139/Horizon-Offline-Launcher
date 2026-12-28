// Entity models posed on the GPU (gfx/entity_skin.rs): each job is one draw of
// a model (`mobs::render::draw`), and writes the same vertices the CPU path
// would push, in the same order, into the entity vertex buffer. One workgroup
// per job; its invocations walk the model's vertices.
//
// Words, not structs: every record is read and written as u32 words, so the
// layouts are the Rust ones byte for byte.

// A model vertex (7 words): position / 16, model UV, the face's normal as an
// axis (0..2 = +x, +y, +z; 3..5 = -x, -y, -z), the part's index in the model.
const MODEL_WORDS: u32 = 7u;
// A posed part (25 words): the geometry matrix (16, by columns), then the
// normal matrix (9, by columns), its columns already normalized when the
// part's scale is not uniform (`ModelNormals.trusted` false).
const PART_WORDS: u32 = 25u;
// A job (16 words): first model vertex, vertex count, first part, first output
// vertex, the texture rect (4 floats), scroll, colour, light, overlay,
// whether the overlay is the armour glint (its model UV in `glint_uv`), the mode
// (`SkinJob::mode`: 0 a model, 1 an item's quads, 2 a model with no normal),
// whether its quads cull back faces (`SkinJob::cull`), 1 spare (0: `keep`'s).
const JOB_WORDS: u32 = 16u;
// `mesher::Vertex` (11 words): pos (3), uv (2), layer, color, light, normal
// (4 x i8), glint_uv (2).
const VERTEX_WORDS: u32 = 11u;

@group(0) @binding(0) var<storage, read> model: array<u32>;
@group(0) @binding(1) var<storage, read> parts: array<u32>;
@group(0) @binding(2) var<storage, read> jobs: array<u32>;
@group(0) @binding(3) var<storage, read_write> out: array<u32>;

fn f(words: u32) -> f32 {
    return bitcast<f32>(words);
}

// A zero the compiler cannot see (the job's last word). Metal compiles shaders
// with fast math: it would fuse `a * b + c` into one rounding and reorder sums,
// a bit off the CPU's separate operations. A value xored with `keep` is opaque
// to it, so each operation below rounds on its own, in the CPU's order.
var<private> keep: u32;

fn r(v: f32) -> f32 {
    return bitcast<f32>(bitcast<u32>(v) ^ keep);
}

fn r3(v: vec3<f32>) -> vec3<f32> {
    return bitcast<vec3<f32>>(bitcast<vec3<u32>>(v) ^ vec3(keep));
}

// `Polygon::vertex_normal`'s packing: clamped, times 127, cut toward zero.
fn pack(n: vec3<f32>, w_bits: u32) -> u32 {
    let b = vec3<i32>(clamp(n, vec3(-1.0), vec3(1.0)) * 127.0);
    return (u32(b.x) & 0xffu) | ((u32(b.y) & 0xffu) << 8u) | ((u32(b.z) & 0xffu) << 16u) | w_bits;
}

@compute @workgroup_size(64)
fn skin(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let job = group.y * groups.x + group.x;
    if job >= arrayLength(&jobs) / JOB_WORDS {
        return;
    }
    let j = job * JOB_WORDS;
    let count = jobs[j + 1u];
    if count == 0u {
        return;
    }
    let first = jobs[j];
    let first_part = jobs[j + 2u];
    let dst = jobs[j + 3u];
    let rect_x = f(jobs[j + 4u]);
    let rect_y = f(jobs[j + 5u]);
    let rect_z = f(jobs[j + 6u]);
    let rect_w = f(jobs[j + 7u]);
    let scroll = f(jobs[j + 8u]);
    let color = jobs[j + 9u];
    let light = jobs[j + 10u];
    let overlay = jobs[j + 11u];
    let glint = jobs[j + 12u] != 0u;
    let mode = jobs[j + 13u];
    let cull = jobs[j + 14u] != 0u;
    keep = jobs[j + 15u];
    let rect_du = r(rect_z - rect_x);
    let rect_dv = r(rect_w - rect_y);
    let has_scroll = scroll != 0.0;
    // `mesher::SHADED_CULL_W` (-126) or -127 in the normal's w byte.
    let normal_w = select(u32(-127 & 0xff) << 24u, u32(-126 & 0xff) << 24u, cull);
    for (var k = lane; k < count; k += 64u) {
        let v = (first + k) * MODEL_WORDS;
        let p = vec3(f(model[v]), f(model[v + 1u]), f(model[v + 2u]));
        let uv = vec2(f(model[v + 3u]), f(model[v + 4u]));
        let axis = model[v + 5u];
        let pb = (first_part + model[v + 6u]) * PART_WORDS;
        // glam's Mat4::transform_point3, in its order, each operation rounded.
        var pos = r3(vec3(f(parts[pb]), f(parts[pb + 1u]), f(parts[pb + 2u])) * p.x);
        pos = r3(r3(vec3(f(parts[pb + 4u]), f(parts[pb + 5u]), f(parts[pb + 6u])) * p.y) + pos);
        pos = r3(r3(vec3(f(parts[pb + 8u]), f(parts[pb + 9u]), f(parts[pb + 10u])) * p.z) + pos);
        pos = r3(vec3(f(parts[pb + 12u]), f(parts[pb + 13u]), f(parts[pb + 14u])) + pos);
        var vertex_color = color;
        var normal = 0u;
        if mode == 1u {
            // An item's colour by axis, shaded on the CPU, and `mesher::CULL_BACK`.
            vertex_color = parts[pb + 16u + axis];
            normal = 1u << 24u;
        } else if mode == 0u {
            // An axis normal times the normal matrix is that column, exactly.
            let c = pb + 16u + select(axis, axis - 3u, axis >= 3u) * 3u;
            var n = vec3(f(parts[c]), f(parts[c + 1u]), f(parts[c + 2u]));
            if axis >= 3u {
                n = -n;
            }
            normal = pack(n, normal_w);
        }
        var u = uv.x;
        if has_scroll {
            // Rust's `%` on floats: the remainder with the dividend's sign.
            let s = r(u + scroll);
            u = r(s - r(trunc(s)));
        }
        let o = (dst + k) * VERTEX_WORDS;
        out[o] = bitcast<u32>(pos.x);
        out[o + 1u] = bitcast<u32>(pos.y);
        out[o + 2u] = bitcast<u32>(pos.z);
        out[o + 3u] = bitcast<u32>(rect_x + r(rect_du * u));
        out[o + 4u] = bitcast<u32>(rect_y + r(rect_dv * uv.y));
        out[o + 5u] = overlay;
        out[o + 6u] = vertex_color;
        out[o + 7u] = light;
        out[o + 8u] = normal;
        if glint {
            out[o + 9u] = bitcast<u32>(uv.x);
            out[o + 10u] = bitcast<u32>(uv.y);
        } else {
            out[o + 9u] = 0u;
            out[o + 10u] = 0u;
        }
    }
}
