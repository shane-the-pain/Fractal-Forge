// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Color pass: per-pixel records -> display-ready sRGB-encoded RGBA.
// Never re-iterates; changing any setting here costs one cheap pass.

struct ColorParams {
    size: vec2<u32>,        // active image size (row stride = size.x)
    palette_len: u32,
    mapping: u32,           // 0 = log of smooth iteration, 1 = smooth iteration
    density: f32,           // palette cycles per unit of the mapped value
    offset: f32,            // palette cycles
    phase: f32,             // palette cycles, animated by color cycling (M2)
    _pad: f32,
    inside_color: vec4<f32>,  // sRGB-encoded
}

struct Record {
    iter: f32,
    angle_de: u32,
    inside_aux: u32,
    flags: u32,
}

const MAPPING_LOG: u32 = 0u;

@group(0) @binding(0) var<uniform> params: ColorParams;
@group(0) @binding(1) var<storage, read> records: array<Record>;
@group(0) @binding(2) var<storage, read> palette: array<vec4<f32>>;
@group(0) @binding(3) var output: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.size.x || gid.y >= params.size.y) {
        return;
    }
    let rec = records[gid.y * params.size.x + gid.x];
    var color = params.inside_color.rgb;
    if (rec.iter >= 0.0) {
        var v = rec.iter;
        if (params.mapping == MAPPING_LOG) {
            v = log(max(v, 1e-3));
        }
        let t = v * params.density + params.offset + params.phase;
        let pos = fract(t) * f32(params.palette_len);
        let base = floor(pos);
        let i0 = u32(base) % params.palette_len;
        let i1 = (i0 + 1u) % params.palette_len;
        color = mix(palette[i0].rgb, palette[i1].rgb, pos - base);
    }
    textureStore(output, vec2<i32>(gid.xy), vec4<f32>(color, 1.0));
}
