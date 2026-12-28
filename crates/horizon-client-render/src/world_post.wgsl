// Horizon's world post pass: the world, rendered at the resolution scale,
// copied (bilinear) or anti-aliased with FXAA onto the screen before the
// hand and HUD. Only used when a non-vanilla setting asks for it.
@group(0) @binding(0) var world: texture_2d<f32>;
@group(0) @binding(1) var world_sampler: sampler;

struct PostOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex fn vs_post(@builtin(vertex_index) i: u32) -> PostOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: PostOut;
    out.clip = vec4(p * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2(p.x, 1.0 - p.y);
    return out;
}

@fragment fn fs_copy(in: PostOut) -> @location(0) vec4<f32> {
    // The alpha carries the emissive mark through to HDR output (hdr.wgsl).
    return textureSampleLevel(world, world_sampler, in.uv, 0.0);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

// FXAA 3.11 (console quality): blend along the local edge direction.
@fragment fn fs_fxaa(in: PostOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(world));
    let half_texel = texel * 0.5;
    let centre = textureSampleLevel(world, world_sampler, in.uv, 0.0);
    let nw = luma(textureSampleLevel(world, world_sampler, in.uv - half_texel, 0.0).rgb);
    let ne = luma(textureSampleLevel(world, world_sampler, in.uv + vec2(half_texel.x, -half_texel.y), 0.0).rgb);
    let sw = luma(textureSampleLevel(world, world_sampler, in.uv + vec2(-half_texel.x, half_texel.y), 0.0).rgb);
    let se = luma(textureSampleLevel(world, world_sampler, in.uv + half_texel, 0.0).rgb);
    let m = luma(centre.rgb);
    let lo = min(m, min(min(nw, ne), min(sw, se)));
    let hi = max(m, max(max(nw, ne), max(sw, se)));
    if hi - lo < max(0.0312, hi * 0.125) {
        return centre;
    }
    let nw_ne = nw + ne;
    let sw_se = sw + se;
    var dir = vec2(sw_se - nw_ne, (nw + sw) - (ne + se));
    let reduce = max((nw_ne + sw_se) * 0.03125, 0.0078125);
    let scale = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * scale, vec2(-8.0), vec2(8.0)) * texel;
    let dir_sixth = dir * (1.0 / 6.0);
    let dir_half = dir * 0.5;
    let a = 0.5 * (textureSampleLevel(world, world_sampler, in.uv - dir_sixth, 0.0).rgb
        + textureSampleLevel(world, world_sampler, in.uv + dir_sixth, 0.0).rgb);
    let b = a * 0.5 + 0.25 * (textureSampleLevel(world, world_sampler, in.uv - dir_half, 0.0).rgb
        + textureSampleLevel(world, world_sampler, in.uv + dir_half, 0.0).rgb);
    let lb = luma(b);
    if lb < lo || lb > hi {
        return vec4(a, centre.a);
    }
    return vec4(b, centre.a);
}

// TAA (`world_post.rs`): blend this frame into the history, reprojected from the
// depth buffer through the camera's motion and clamped to this frame's 3x3
// neighbourhood so that what moved or appeared does not ghost.
struct Taa {
    reproject: mat4x4<f32>,
    // xy: this frame's jitter in clip space; z: 1 when the history is unusable.
    jitter: vec4<f32>,
};
@group(0) @binding(2) var history: texture_2d<f32>;
// The world's depth as an unfilterable float texture: naga's GLSL backend
// cannot emit `textureLoad` from a depth texture, and a depth view bound as
// `TextureSampleType::Float { filterable: false }` gives the same texel on
// every backend.
@group(0) @binding(3) var depth: texture_2d<f32>;
@group(0) @binding(4) var<uniform> taa: Taa;

// Catmull-Rom over the history in 5 bilinear taps: sharper than one under motion.
fn sample_history(uv: vec2<f32>, size: vec2<f32>) -> vec3<f32> {
    let inv_size = 1.0 / size;
    let pos = uv * size;
    let centre = floor(pos - 0.5) + 0.5;
    let f = pos - centre;
    let f2 = f * f;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f2 * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f2 * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = (centre - 1.0) * inv_size;
    let t3 = (centre + 2.0) * inv_size;
    let t12 = (centre + w2 / w12) * inv_size;
    let wt = w12.x * w0.y;
    let wl = w0.x * w12.y;
    let wc = w12.x * w12.y;
    let wr = w3.x * w12.y;
    let wb = w12.x * w3.y;
    let c = textureSampleLevel(history, world_sampler, vec2(t12.x, t0.y), 0.0).rgb * wt
        + textureSampleLevel(history, world_sampler, vec2(t0.x, t12.y), 0.0).rgb * wl
        + textureSampleLevel(history, world_sampler, t12, 0.0).rgb * wc
        + textureSampleLevel(history, world_sampler, vec2(t3.x, t12.y), 0.0).rgb * wr
        + textureSampleLevel(history, world_sampler, vec2(t12.x, t3.y), 0.0).rgb * wb;
    let weight = wt + wl + wc + wr + wb;
    return max(c / weight, vec3(0.0));
}

// It runs at the history's size, which upscaling makes larger than the world's.
// The history is unjittered: each output pixel takes the world pixel whose
// jittered sample lands nearest its centre, weighted by how near it lands.
@fragment fn fs_taa(in: PostOut) -> @location(0) vec4<f32> {
    let world_dims = textureDimensions(world);
    let size = vec2<f32>(world_dims);
    // The jitter moved the scene by `jitter` in clip space: where this pixel's
    // point was drawn, in world pixels.
    let drawn = (in.uv + taa.jitter.xy * vec2(0.5, -0.5)) * size;
    let last = vec2<i32>(world_dims) - vec2<i32>(1);
    let p = clamp(vec2<i32>(floor(drawn)), vec2<i32>(0), last);
    let centre = textureLoad(world, p, 0);
    if taa.jitter.z > 0.0 {
        return centre;
    }
    let x0 = max(p.x - 1, 0);
    let x2 = min(p.x + 1, last.x);
    let y0 = max(p.y - 1, 0);
    let y2 = min(p.y + 1, last.y);
    // Reversed depth: the nearest of the 3x3 is the largest, and its motion keeps
    // the edges of what is in front from trailing. Sample depth first so pixels
    // reprojecting off-screen skip the 8 world color loads as well as history.
    var near = textureLoad(depth, p, 0).r;
    near = max(near, textureLoad(depth, vec2(x0, y0), 0).r);
    near = max(near, textureLoad(depth, vec2(p.x, y0), 0).r);
    near = max(near, textureLoad(depth, vec2(x2, y0), 0).r);
    near = max(near, textureLoad(depth, vec2(x0, p.y), 0).r);
    near = max(near, textureLoad(depth, vec2(x2, p.y), 0).r);
    near = max(near, textureLoad(depth, vec2(x0, y2), 0).r);
    near = max(near, textureLoad(depth, vec2(p.x, y2), 0).r);
    near = max(near, textureLoad(depth, vec2(x2, y2), 0).r);
    let ndc = vec2(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let previous = taa.reproject * vec4(ndc, near, 1.0);
    let uv = vec2(0.5, -0.5) * previous.xy / previous.w + 0.5;
    if any(uv != clamp(uv, vec2(0.0), vec2(1.0))) {
        return centre;
    }
    var lo = centre.rgb;
    var hi = centre.rgb;
    let c0 = textureLoad(world, vec2(x0, y0), 0).rgb;
    lo = min(lo, c0); hi = max(hi, c0);
    let c1 = textureLoad(world, vec2(p.x, y0), 0).rgb;
    lo = min(lo, c1); hi = max(hi, c1);
    let c2 = textureLoad(world, vec2(x2, y0), 0).rgb;
    lo = min(lo, c2); hi = max(hi, c2);
    let c3 = textureLoad(world, vec2(x0, p.y), 0).rgb;
    lo = min(lo, c3); hi = max(hi, c3);
    let c4 = textureLoad(world, vec2(x2, p.y), 0).rgb;
    lo = min(lo, c4); hi = max(hi, c4);
    let c5 = textureLoad(world, vec2(x0, y2), 0).rgb;
    lo = min(lo, c5); hi = max(hi, c5);
    let c6 = textureLoad(world, vec2(p.x, y2), 0).rgb;
    lo = min(lo, c6); hi = max(hi, c6);
    let c7 = textureLoad(world, vec2(x2, y2), 0).rgb;
    lo = min(lo, c7); hi = max(hi, c7);
    let hist_size = vec2<f32>(textureDimensions(history));
    let past = clamp(sample_history(uv, hist_size), lo, hi);
    // How far the sample landed from this pixel's centre, in output pixels: a
    // Gaussian of it scales the new frame's share, so that frames whose sample
    // fell far away (most of them when upscaling) barely move the pixel.
    let off = (drawn - (vec2<f32>(p) + 0.5)) * hist_size / size;
    let share = 0.1 * exp(-2.0 * dot(off, off));
    // The alpha carries the emissive mark through to HDR output (hdr.wgsl).
    return vec4(mix(past, centre.rgb, share), centre.a);
}
