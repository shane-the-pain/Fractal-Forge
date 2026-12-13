// SPDX-License-Identifier: GPL-3.0-or-later
//
// Drawn fractals: IFS, strange attractors, popcorn, the KAM torus and
// L-system lines. Every kernel plots points into `hits`, one u32 per pixel:
// in density mode the number of points that landed there, in index mode
// the largest of (order << 8 | color) written there, so the last line or
// orbit drawn wins as in Fractint, whatever order the GPU runs in. Then
// `reduce` finds the densest pixel and `resolve` turns hits into pixel
// records for the ordinary color pass.

struct GeoParams {
    // World offset from the centre to pixels from the image centre: x' =
    // a dx + b dy, y' (up) = c dx + d dy.
    to_px: vec4<f32>,
    // Pixel offsets from the image centre (y up) to world offsets: steps
    // for one pixel right (xy) and up (zw).
    from_px: vec4<f32>,
    params: vec4<f32>,
    center: vec2<f32>,
    size: vec2<u32>,
    // 0 density, 1 index.
    mode: u32,
    // 0 IFS, 1 Lorenz, 2 Rossler, 3 Henon, 4 Pickover, 5 KAM torus,
    // 6 popcorn, 7 lines.
    kind: u32,
    steps: u32,
    seed: u32,
    count: u32,
    warm: u32,
    first: u32,
    // Bailout for popcorn (squared modulus).
    limit: f32,
}

struct Map {
    // Rows of the affine map, translation in w.
    r0: vec4<f32>,
    r1: vec4<f32>,
    r2: vec4<f32>,
    // x: cumulative share.
    cum: vec4<f32>,
}

struct Segment {
    start: vec2<f32>,
    end: vec2<f32>,
    color: u32,
    pad: u32,
}

// 16 bytes, as `ff_core::PixelRecord` (a vec2 would be 8-aligned).
struct Record {
    iter: f32,
    data0: f32,
    data1: f32,
    flags: u32,
}

const ESCAPED: u32 = 1u;
const MAX_ITER: u32 = 2u;
const COUNT_SHIFT: u32 = 10u;

@group(0) @binding(0) var<uniform> P: GeoParams;
@group(0) @binding(1) var<storage, read_write> hits: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read_write> stats: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read> maps: array<Map>;
@group(0) @binding(4) var<storage, read> segments: array<Segment>;
@group(0) @binding(5) var<storage, read_write> states: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> records: array<Record>;

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn uniform01(state: ptr<function, u32>) -> f32 {
    *state = *state * 747796405u + 2891336453u;
    let s = *state;
    let word = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return f32(((word >> 22u) ^ word) >> 8u) / 16777216.0;
}

// Pixel position (x right, y down, continuous) of a world point.
fn to_pixel(w: vec2<f32>) -> vec2<f32> {
    let d = w - P.center;
    let x = P.to_px.x * d.x + P.to_px.y * d.y;
    let y = P.to_px.z * d.x + P.to_px.w * d.y;
    return vec2<f32>(x + f32(P.size.x) * 0.5, f32(P.size.y) * 0.5 - y);
}

fn plot_pixel(p: vec2<f32>, value: u32) {
    if (!(p.x >= 0.0 && p.y >= 0.0 && p.x < f32(P.size.x) && p.y < f32(P.size.y))) {
        return;
    }
    let idx = u32(p.y) * P.size.x + u32(p.x);
    if (P.mode == 0u) {
        atomicAdd(&hits[idx], 1u);
    } else {
        atomicMax(&hits[idx], value);
    }
}

fn plot(w: vec2<f32>, value: u32) {
    plot_pixel(to_pixel(w), value);
}

fn finite3(v: vec3<f32>) -> bool {
    let a = abs(v);
    return a.x < 1e18 && a.y < 1e18 && a.z < 1e18;
}

fn thread_id(gid: vec3<u32>, nwg: vec3<u32>) -> u32 {
    return gid.x + gid.y * nwg.x * 64u;
}

@compute @workgroup_size(64, 1, 1)
fn clear_hits(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = thread_id(gid, nwg);
    if (i < P.size.x * P.size.y) {
        atomicStore(&hits[i], 0u);
    }
    if (i == 0u) {
        atomicStore(&stats[0], 0u);
    }
}

// The chaos game: each thread continues its own point for `steps` maps.
@compute @workgroup_size(64, 1, 1)
fn ifs(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let id = thread_id(gid, nwg);
    if (id >= P.count) {
        return;
    }
    let n = arrayLength(&maps);
    var rng = pcg(P.seed ^ pcg(id));
    var v = states[id].xyz;
    for (var i = 0u; i < P.steps; i++) {
        let r = uniform01(&rng);
        var k = 0u;
        loop {
            if (k + 1u >= n || r < maps[k].cum.x) {
                break;
            }
            k++;
        }
        let m = maps[k];
        let v4 = vec4<f32>(v, 1.0);
        v = vec3<f32>(dot(m.r0, v4), dot(m.r1, v4), dot(m.r2, v4));
        if (!finite3(v)) {
            v = vec3<f32>(0.0);
        }
        plot(v.xy, k + 1u);
    }
    states[id] = vec4<f32>(v, 0.0);
}

fn attractor_step(kind: u32, v: vec3<f32>) -> vec3<f32> {
    let p = P.params;
    switch kind {
        case 1u: {
            return v + p.x * vec3<f32>(p.y * (v.y - v.x), p.z * v.x - v.y - v.z * v.x, v.x * v.y - p.w * v.z);
        }
        case 2u: {
            return v + p.x * vec3<f32>(-v.y - v.z, v.x + p.y * v.y, p.z + v.z * v.x - v.z * p.w);
        }
        case 3u: {
            return vec3<f32>(1.0 + v.y - p.x * v.x * v.x, p.y * v.x, 0.0);
        }
        default: {
            return vec3<f32>(
                sin(p.x * v.y) - v.z * cos(p.y * v.x),
                v.z * sin(p.z * v.x) - cos(p.w * v.y),
                sin(v.x));
        }
    }
}

// Flows and maps: each thread continues its own orbit for `steps` steps.
@compute @workgroup_size(64, 1, 1)
fn attractor(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let id = thread_id(gid, nwg);
    if (id >= P.count) {
        return;
    }
    var v = states[id].xyz;
    for (var i = 0u; i < P.steps; i++) {
        v = attractor_step(P.kind, v);
        if (!finite3(v)) {
            v = vec3<f32>(1.0, 1.0, 1.0);
        }
        if (P.kind == 1u) {
            plot(v.xz, 1u);
        } else {
            plot(v.xy, 1u);
        }
    }
    states[id] = vec4<f32>(v, 0.0);
}

// KAM torus: one thread per orbit, each in a color of its own.
@compute @workgroup_size(64, 1, 1)
fn kam(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = thread_id(gid, nwg);
    if (k >= P.count) {
        return;
    }
    let s = sin(P.params.x);
    let c = cos(P.params.x);
    let orbit = f32(k + 1u) * P.params.y;
    var r = orbit / 3.0;
    var q = orbit / 3.0;
    let value = ((k + 1u) << 8u) | (k % 255u + 1u);
    for (var i = 0u; i < P.steps; i++) {
        let srr = q - r * r;
        q = r * s + srr * c;
        r = r * c - srr * s;
        plot(vec2<f32>(r, q), value);
    }
}

// Popcorn: one thread per start pixel (rows from `first`), plotting its
// orbit until it leaves the bailout circle.
@compute @workgroup_size(64, 1, 1)
fn popcorn(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let id = thread_id(gid, nwg);
    if (id >= P.count) {
        return;
    }
    let col = id % P.size.x;
    let row = P.first + id / P.size.x;
    let px = f32(col) + 0.5 - f32(P.size.x) * 0.5;
    let py = f32(P.size.y) * 0.5 - (f32(row) + 0.5);
    var v = P.center + px * P.from_px.xy + py * P.from_px.zw;
    let h = P.params.x;
    let k = P.params.z;
    for (var i = 0u; i < P.steps; i++) {
        let nx = v.x - h * sin(v.y + tan(k * v.y));
        let ny = v.y - h * sin(v.x + tan(k * v.x));
        v = vec2<f32>(nx, ny);
        if (!(dot(v, v) < P.limit)) {
            break;
        }
        plot(v, 1u);
    }
}

// L-system lines: one thread per segment, stepped pixel by pixel.
@compute @workgroup_size(64, 1, 1)
fn lines(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let id = P.first + thread_id(gid, nwg);
    if (id >= P.count) {
        return;
    }
    let s = segments[id];
    var a = to_pixel(s.start);
    var b = to_pixel(s.end);
    // Clip to the image (Liang-Barsky).
    let d = b - a;
    var t0 = 0.0;
    var t1 = 1.0;
    let lo = vec2<f32>(0.0);
    let hi = vec2<f32>(f32(P.size.x), f32(P.size.y)) - vec2<f32>(1e-3);
    for (var axis = 0u; axis < 2u; axis++) {
        let dd = d[axis];
        let aa = a[axis];
        if (abs(dd) < 1e-12) {
            if (aa < lo[axis] || aa > hi[axis]) {
                return;
            }
        } else {
            var ta = (lo[axis] - aa) / dd;
            var tb = (hi[axis] - aa) / dd;
            if (ta > tb) {
                let t = ta;
                ta = tb;
                tb = t;
            }
            t0 = max(t0, ta);
            t1 = min(t1, tb);
        }
    }
    if (t0 > t1) {
        return;
    }
    let p0 = a + d * t0;
    let p1 = a + d * t1;
    let span = p1 - p0;
    let n = min(u32(ceil(max(abs(span.x), abs(span.y)))), 4u * (P.size.x + P.size.y));
    let value = (min(id + 1u, 0xffffffu) << 8u) | (s.color & 255u);
    for (var i = 0u; i <= n; i++) {
        let t = select(f32(i) / f32(n), 0.0, n == 0u);
        plot_pixel(p0 + span * t, value);
    }
}

var<workgroup> wg_max: atomic<u32>;

@compute @workgroup_size(64, 1, 1)
fn reduce(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32, @builtin(num_workgroups) nwg: vec3<u32>) {
    if (li == 0u) {
        atomicStore(&wg_max, 0u);
    }
    workgroupBarrier();
    let i = thread_id(gid, nwg);
    if (i < P.size.x * P.size.y) {
        atomicMax(&wg_max, atomicLoad(&hits[i]));
    }
    workgroupBarrier();
    if (li == 0u) {
        atomicMax(&stats[0], atomicLoad(&wg_max));
    }
}

@compute @workgroup_size(64, 1, 1)
fn resolve(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = thread_id(gid, nwg);
    if (i >= P.size.x * P.size.y) {
        return;
    }
    let h = atomicLoad(&hits[i]);
    var rec: Record;
    rec.data0 = 0.0;
    rec.data1 = 0.0;
    if (h == 0u) {
        rec.iter = -1.0;
        rec.flags = MAX_ITER;
    } else if (P.mode == 0u) {
        let top = max(atomicLoad(&stats[0]), 1u);
        let t = log(1.0 + f32(h)) / log(1.0 + f32(top));
        let count = 1u + u32(clamp(t, 0.0, 1.0) * 254.0);
        rec.iter = t;
        rec.flags = ESCAPED | (count << COUNT_SHIFT);
    } else if ((h & 255u) == 0u) {
        // Color 0 is the background, as in Fractint.
        rec.iter = -1.0;
        rec.flags = MAX_ITER;
    } else {
        let color = h & 255u;
        rec.iter = f32(color) / 256.0;
        rec.flags = ESCAPED | (color << COUNT_SHIFT);
    }
    records[i] = rec;
}
