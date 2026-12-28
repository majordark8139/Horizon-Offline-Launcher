// Improved transparency (the options screen's order-independent transparency),
// appended to terrain.wgsl. Vanilla 26.3 draws its translucent layer three
// times: once to find each pixel's nearest and furthest see-through depth (the
// depth bounds), once to add each fragment's absorbance into a small wavelet
// transform over that range (the transmittance), and once to weight every
// fragment's colour by what the transform says lies in front of it (the
// accumulation). A last full-screen pass puts the sum over the opaque world.
//
// Eight coefficients in two RGBA16F targets: [0] is the mean absorbance, [1]
// the widest wavelet, [2..4] the next level, [4..8] the finest, one per depth
// bin pair.
struct OitParams {
    // x, y: the projection's [2][2] and [3][2], which turn a device depth into
    // a distance along the view axis: y / (depth + x).
    projection: vec4<f32>,
}
@group(2) @binding(0) var<uniform> oit: OitParams;
@group(2) @binding(1) var oit_bounds: texture_2d<f32>;
@group(2) @binding(2) var oit_coeff0: texture_2d<f32>;
@group(2) @binding(3) var oit_coeff1: texture_2d<f32>;
@group(2) @binding(4) var oit_accumulated: texture_2d<f32>;

const OIT_FULLY_OPAQUE_ALPHA: f32 = 0.99;
const OIT_FULLY_OPAQUE_TRANSMITTANCE: f32 = 0.02;
const OIT_BINS: i32 = 8;
const OIT_LOW_PRECISION_BINS: f32 = 2.0;
const OIT_HIGH_PRECISION_RANGE: f32 = 10.0;
const OIT_ALPHA_CUTOUT: f32 = 0.1;
const OIT_FINE_SHARE: f32 = (f32(OIT_BINS) - OIT_LOW_PRECISION_BINS) / f32(OIT_BINS);
const OIT_COARSE_SHARE: f32 = 1.0 - OIT_FINE_SHARE;
const OIT_FINE_SCALE: f32 = OIT_FINE_SHARE / OIT_HIGH_PRECISION_RANGE;
const OIT_INV_BINS: f32 = 1.0 / f32(OIT_BINS);
const OIT_SQRT2: f32 = 1.4142135623730951;

fn oit_linear_depth(device_depth: f32) -> f32 {
    return oit.projection.y / (device_depth + oit.projection.x);
}
fn oit_absorbance(transmittance: f32) -> f32 {
    if transmittance >= 1.0 {
        return 0.0;
    }
    return clamp(-log(max(transmittance, 0.0001)), 0.0, 4.0);
}
fn oit_transmittance(absorbance: f32) -> f32 {
    return clamp(exp(-absorbance), 0.0001, 1.0);
}

// Where a fragment sits in its pixel's depth range, 0 to 1. The last
// OIT_LOW_PRECISION_BINS bins stretch over whatever is past the first ten
// blocks, so a thin pane near the eye keeps its resolution in a deep range.
fn oit_normalize_depth(device_depth: f32, pixel: vec2<f32>) -> f32 {
    let bounds = textureLoad(oit_bounds, vec2<i32>(pixel), 0);
    let nearest = -bounds.r;
    let furthest = bounds.g;
    let linear = oit_linear_depth(device_depth);
    let range = max(furthest - nearest, 0.0001);
    let within = clamp(linear - nearest, 0.0, range);
    if OIT_FINE_SHARE * range <= OIT_HIGH_PRECISION_RANGE {
        return within / range;
    }
    if within <= OIT_HIGH_PRECISION_RANGE {
        return within * OIT_FINE_SCALE;
    }
    return OIT_FINE_SHARE + (within - OIT_HIGH_PRECISION_RANGE)
        / (range - OIT_HIGH_PRECISION_RANGE) * OIT_COARSE_SHARE;
}

struct OitCoefficients {
    @location(0) first: vec4<f32>,
    @location(1) second: vec4<f32>,
}
// One fragment's contribution to the transform (summed by additive blending).
fn oit_add_transmittance(transmittance: f32, frag_depth: f32, pixel: vec2<f32>) -> OitCoefficients {
    let absorbance = oit_absorbance(transmittance);
    let original = oit_normalize_depth(frag_depth, pixel);
    let in_bins = original * f32(OIT_BINS - 1);
    let depth = in_bins * OIT_INV_BINS;
    let c0 = absorbance * (1.0 - depth);
    // Unrolled 3-level wavelet tree (power = 2, 1, 0): eliminates exp2() and
    // dynamic array indexing on Intel HD 4400 while matching bit-for-bit.
    let leaf = clamp(i32(floor(in_bins)), 0, OIT_BINS - 1);
    // Level 0 (power = 2): parent = 4 + idx2, width = 0.25, height = 2.0.
    let idx2 = leaf >> 1u;
    let right2 = leaf & 1;
    let side2 = select(1.0, -1.0, right2 != 0);
    let v2 = (f32(right2) * 0.25 + side2 * (depth - 0.25 * f32(idx2))) * 2.0 * absorbance;
    // Level 1 (power = 1): parent = 2 + idx1, width = 0.5, height = sqrt(2).
    let idx1 = idx2 >> 1u;
    let right1 = idx2 & 1;
    let side1 = select(1.0, -1.0, right1 != 0);
    let v1 = (f32(right1) * 0.5 + side1 * (depth - 0.5 * f32(idx1))) * OIT_SQRT2 * absorbance;
    // Level 2 (power = 0): parent = 1, width = 1.0, height = 1.0.
    let side0 = select(1.0, -1.0, idx1 != 0);
    let v0 = (f32(idx1) + side0 * depth) * absorbance;
    let first = vec4<f32>(c0, v0, select(0.0, v1, idx1 == 0), select(0.0, v1, idx1 != 0));
    let second = select(
        vec4<f32>(0.0),
        vec4<f32>(v2),
        vec4<bool>(idx2 == 0, idx2 == 1, idx2 == 2, idx2 == 3),
    );
    return OitCoefficients(first, second);
}

// The absorbance in front of `original` (a normalized depth), without the
// fragment's own contribution `current` that the transform already holds.
fn oit_sample_absorbance(coefficients: array<f32, 8>, original: f32, current: f32) -> f32 {
    var average = coefficients[0];
    if average == 0.0 {
        return 0.0;
    }
    let in_bins = original * f32(OIT_BINS - 1);
    let depth = in_bins * OIT_INV_BINS;
    average -= current * (1.0 - depth);
    // B: the bin the fragment is in; A: the one before it.
    let bin_b = clamp(i32(floor(in_bins)), 0, OIT_BINS - 1);
    let sample_a_too = bin_b >= 1;
    let bin_a = select(bin_b, bin_b - 1, sample_a_too);
    var sample_b = average;
    var sample_a = select(0.0, average, sample_a_too);

    // Level 0 (power = 2): width = 0.25, height = 2.0, parents in 4..=7.
    let idx2_b = bin_b >> 1u;
    let right2_b = bin_b & 1;
    let side2_b = select(1.0, -1.0, right2_b != 0);
    let own2 = (f32(right2_b) * 0.25 + side2_b * (depth - 0.25 * f32(idx2_b))) * 2.0 * current;
    let c2_b = select(
        select(coefficients[4], coefficients[5], idx2_b == 1),
        select(coefficients[6], coefficients[7], idx2_b == 3),
        idx2_b >= 2,
    );
    let diff2_b = c2_b - own2;
    sample_b -= 2.0 * diff2_b * side2_b;
    let idx2_a = bin_a >> 1u;
    if sample_a_too {
        let c2_a = select(
            select(coefficients[4], coefficients[5], idx2_a == 1),
            select(coefficients[6], coefficients[7], idx2_a == 3),
            idx2_a >= 2,
        );
        let diff2_a = select(c2_a, diff2_b, idx2_a == idx2_b);
        let side2_a = select(1.0, -1.0, (bin_a & 1) != 0);
        sample_a -= 2.0 * diff2_a * side2_a;
    }

    // Level 1 (power = 1): width = 0.5, height = sqrt(2), parents in 2..=3.
    let idx1_b = idx2_b >> 1u;
    let right1_b = idx2_b & 1;
    let side1_b = select(1.0, -1.0, right1_b != 0);
    let own1 =
        (f32(right1_b) * 0.5 + side1_b * (depth - 0.5 * f32(idx1_b))) * OIT_SQRT2 * current;
    let c1_b = select(coefficients[2], coefficients[3], idx1_b != 0);
    let diff1_b = c1_b - own1;
    sample_b -= OIT_SQRT2 * diff1_b * side1_b;
    let idx1_a = idx2_a >> 1u;
    if sample_a_too {
        let c1_a = select(coefficients[2], coefficients[3], idx1_a != 0);
        let diff1_a = select(c1_a, diff1_b, idx1_a == idx1_b);
        let side1_a = select(1.0, -1.0, (idx2_a & 1) != 0);
        sample_a -= OIT_SQRT2 * diff1_a * side1_a;
    }

    // Level 2 (power = 0): width = 1.0, height = 1.0, parent = 1 for both A and B.
    let side0_b = select(1.0, -1.0, idx1_b != 0);
    let own0 = (f32(idx1_b) + side0_b * depth) * current;
    let diff0_b = coefficients[1] - own0;
    sample_b -= diff0_b * side0_b;
    if sample_a_too {
        let side0_a = select(1.0, -1.0, idx1_a != 0);
        sample_a -= diff0_b * side0_a;
    }

    let blend = select(fract(in_bins), 1.0, in_bins >= f32(OIT_BINS));
    return mix(sample_a, sample_b, blend);
}
fn oit_sample_transmittance(pixel: vec2<i32>, depth: f32, current: f32) -> f32 {
    let a = textureLoad(oit_coeff0, pixel, 0);
    if a.x == 0.0 {
        return 1.0;
    }
    let b = textureLoad(oit_coeff1, pixel, 0);
    let c = array<f32, 8>(a.x, a.y, a.z, a.w, b.x, b.y, b.z, b.w);
    return oit_transmittance(oit_sample_absorbance(c, depth, oit_absorbance(current)));
}

// The three stages' ends for a pipeline whose fragment colour is computed as
// it is without improved transparency (vanilla's `executeAlphaOnlyPhase` and
// `sampleColorForAccumulation`). `color` is the classic result, fogged:
// weighting a fogged colour equals fogging the weighted one, since the fog
// is a mix and vanilla premultiplies the fog colour by the same alpha.
fn oit_bounds_fragment(alpha: f32, clip: vec4<f32>) -> vec4<f32> {
    if alpha < 0.01 { discard; }
    let linear = oit_linear_depth(clip.z);
    let opaque = select(0.0, clip.z, alpha > OIT_FULLY_OPAQUE_ALPHA);
    return vec4(-linear, linear, clip.z, opaque);
}
fn oit_transmittance_fragment(alpha: f32, clip: vec4<f32>) -> OitCoefficients {
    return oit_add_transmittance(1.0 - alpha, clip.z, clip.xy);
}
fn oit_accumulate_fragment(color: vec4<f32>, clip: vec4<f32>) -> vec4<f32> {
    let seen = oit_sample_transmittance(vec2<i32>(clip.xy),
        oit_normalize_depth(clip.z, clip.xy), 1.0 - color.a);
    return vec4(color.rgb * color.a, color.a) * seen;
}
// `OIT_ADDITIVE`: no coverage and nothing in the transmittance. The colour
// is not fogged yet: the fog colour is premultiplied by the alpha, which is
// zero, so the fog fades it out instead of tinting it.
fn oit_accumulate_additive(color: vec4<f32>, fog: f32, clip: vec4<f32>) -> vec4<f32> {
    let seen = oit_sample_transmittance(vec2<i32>(clip.xy),
        oit_normalize_depth(clip.z, clip.xy), 1.0);
    return vec4(color.rgb * color.a * (1.0 - fog), 0.0) * seen;
}
