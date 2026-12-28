struct Hud {
    size: vec4<f32>,
    // Blend::EndPortal: atlas rects (u0, v0, width, height) of end_sky.png and
    // end_portal.png, then vanilla's GameTime in x and PvP & HUD's glint colour in yzw
    // (y below 0: vanilla's).
    end_portal: array<vec4<f32>, 3>,
}
@group(0) @binding(0) var<uniform> hud: Hud;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
// enchanted_glint_item on its own repeating texture (vanilla's GlintSampler).
@group(0) @binding(3) var glint_tex: texture_2d<f32>;
@group(0) @binding(4) var glint_sampler: sampler;
@group(0) @binding(5) var linear_sampler: sampler;
struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    // projection_from_position(gl_Position): the End portal's texProj0.
    @location(2) proj: vec4<f32>,
    @location(3) glint_uv: vec2<f32>,
}
@vertex fn vs_main(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32>, @location(3) depth: f32, @location(4) glint_uv: vec2<f32>) -> Out {
    let norm = pos * (hud.size.z / hud.size.xy);
    var out: Out;
    out.clip = vec4(norm.x * 2.0 - 1.0, 1.0 - norm.y * 2.0, depth, 1.0);
    out.uv = uv;
    out.color = color;
    out.proj = vec4(norm.x, 1.0 - norm.y, depth, 1.0);
    out.glint_uv = glint_uv;
    return out;
}
@fragment fn fs_main(in: Out) -> @location(0) vec4<f32> {
    if in.uv.x < 2.0 {
        let c = textureSample(atlas, atlas_sampler, in.uv) * in.color;
        if c.a < 0.004 { discard; }
        return c;
    }
    // u >= 2: the GLINT_TEXTURING sample over the item, masked by the item's
    // texture alpha (item.fsh's ALPHA_CUTOUT and GLINT path).
    let mask = textureSample(atlas, atlas_sampler, in.uv - vec2(2.0, 0.0)).a;
    if mask < 0.1 { discard; }
    if hud.size.w == 0.0 {
        return vec4(0.0, 0.0, 0.0, mask);
    }
    var glint = hud.size.w * textureSample(glint_tex, glint_sampler, in.glint_uv).rgb;
    let tint = hud.end_portal[2].yzw;
    if tint.x >= 0.0 {
        glint = max(glint.r, max(glint.g, glint.b)) * tint;
    }
    return vec4(glint * glint, mask);
}
// OptiFine CIT glint layers (hud/cit_glint.rs): every rule's texture in one array, the slot in
// the vertex colour's red and the layer's intensity in its alpha. Masked by the item's texture
// as the vanilla glint is, then blended by the pipeline the rule's `blend` asks for.
struct CitSlot {
    rgba: vec4<f32>,
    // x: linear filtering (`blur`).
    blur: vec4<f32>,
}
struct CitSlots {
    slots: array<CitSlot, 256>,
}
@group(1) @binding(0) var cit_tex: texture_2d_array<f32>;
@group(1) @binding(1) var cit_blur: sampler;
@group(1) @binding(2) var cit_nearest: sampler;
@group(1) @binding(3) var<uniform> cit: CitSlots;
@fragment fn fs_cit_glint(in: Out) -> @location(0) vec4<f32> {
    let mask = textureSample(atlas, atlas_sampler, in.uv).a;
    if mask < 0.1 { discard; }
    let index = u32(round(in.color.r * 255.0));
    let slot = cit.slots[index];
    if slot.rgba.a * in.color.a <= 0.0 { discard; }
    var sample_val: vec4<f32>;
    if slot.blur.x > 0.5 {
        sample_val = textureSampleLevel(cit_tex, cit_blur, in.glint_uv, index, 0.0);
    } else {
        sample_val = textureSampleLevel(cit_tex, cit_nearest, in.glint_uv, index, 0.0);
    }
    // The layer's colour times its intensity (the glint strength option included) in alpha,
    // cut where vanilla's glint shader cuts, which CIT Resewn draws through.
    let a = sample_val.a * slot.rgba.a * in.color.a;
    if a < 0.1 { discard; }
    return vec4(sample_val.rgb * slot.rgba.rgb, a);
}
@fragment fn fs_crosshair(in: Out) -> @location(0) vec4<f32> {
    let c = textureSample(atlas, atlas_sampler, in.uv) * in.color;
    if c.a == 0.0 { discard; }
    return c;
}
// RenderPipelines.VIGNETTE (WinScreen's credits vignette): bilinear sample of
// credits_vignette.png (which has blur: true in its .mcmeta and a wrapped border in the atlas).
@fragment fn fs_vignette(in: Out) -> @location(0) vec4<f32> {
    let rgb = textureSample(atlas, linear_sampler, in.uv).rgb * in.color.rgb;
    return vec4(rgb, 1.0);
}
// rendertype_end_portal.fsh (entity.wgsl has the same for portal blocks).
const PORTAL_COLORS = array<vec3<f32>, 16>(
    vec3(0.022087, 0.098399, 0.110818),
    vec3(0.011892, 0.095924, 0.089485),
    vec3(0.027636, 0.101689, 0.100326),
    vec3(0.046564, 0.109883, 0.114838),
    vec3(0.064901, 0.117696, 0.097189),
    vec3(0.063761, 0.086895, 0.123646),
    vec3(0.084817, 0.111994, 0.166380),
    vec3(0.097489, 0.154120, 0.091064),
    vec3(0.106152, 0.131144, 0.195191),
    vec3(0.097721, 0.110188, 0.187229),
    vec3(0.133516, 0.138278, 0.148582),
    vec3(0.070006, 0.243332, 0.235792),
    vec3(0.196766, 0.142899, 0.214696),
    vec3(0.047281, 0.315338, 0.321970),
    vec3(0.204675, 0.390010, 0.302066),
    vec3(0.080955, 0.314821, 0.661491),
);
// Precomputed End portal layer transforms for layer = 1..=15:
// x: (4.5 - 0.25*l) * cos(a), y: (4.5 - 0.25*l) * sin(a),
// z: 8.5/l + 0.25, w: 1.5 + 0.5*l, with a = radians(2 * (4321*l^2 + 9*l)).
const PORTAL_LAYERS = array<vec4<f32>, 15>(
    vec4(3.9936936, 1.4535856, 8.75, 2.0),
    vec4(2.8773592, 2.7786335, 4.5, 2.5),
    vec4(1.1588137, 3.5664619, 3.0833333, 3.0),
    vec4(-0.84672665, 3.3960351, 2.375, 3.5),
    vec4(-2.4896444, 2.0890597, 1.95, 4.0),
    vec4(-3.0, 0.0, 1.6666667, 4.5),
    vec4(-1.9781845, -1.9103105, 1.4642857, 5.0),
    vec4(0.08724874, -2.4984771, 1.3125, 5.5),
    vec4(1.8202882, -1.3225168, 1.1944444, 6.0),
    vec4(1.8793852, 0.6840403, 1.1, 6.5),
    vec4(0.3038843, 1.7234136, 1.0227273, 7.0),
    vec4(-1.2135255, 0.8816779, 0.9583333, 7.5),
    vec4(-1.0600601, -0.6623991, 0.9038462, 8.0),
    vec4(0.2419219, -0.97029573, 0.8571429, 8.5),
    vec4(0.75, 0.0, 0.8166667, 9.0),
);
// RenderPipelines.END_PORTAL (WinScreen's poem background): end_sky and 15
// layers of end_portal.png.
@fragment fn fs_end_portal(in: Out) -> @location(0) vec4<f32> {
    let base = in.proj.xy / in.proj.w;
    let sky_rect = hud.end_portal[0];
    let portal_rect = hud.end_portal[1];
    let time = hud.end_portal[2].x;
    var c = textureSampleLevel(atlas, atlas_sampler, sky_rect.xy + fract(base) * sky_rect.zw, 0.0).rgb
        * PORTAL_COLORS[0];
    for (var i = 0; i < 15; i++) {
        let l = PORTAL_LAYERS[i];
        let st = fract(vec2(
            l.x * base.x - l.y * base.y + l.z,
            l.y * base.x + l.x * base.y + l.w * time + 0.25,
        ));
        c += textureSampleLevel(atlas, atlas_sampler, portal_rect.xy + st * portal_rect.zw, 0.0).rgb
            * PORTAL_COLORS[i];
    }
    return vec4(c, 1.0);
}
