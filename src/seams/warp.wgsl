// Same maths as `band` in warp.rs (html `PXG_WARP` 4078), one invocation per pixel of a band.
// Pixels are packed r | g << 8 | b << 16; a grey scan uses r only.
struct Params {
    w: i32,
    h: i32,
    g: i32,
    nx: i32,
    // first row of the band and its rows
    y0: i32,
    n: i32,
    // first source row that was sent
    src_y0: i32,
    pad: i32,
}
@group(0) @binding(0) var<storage, read> P: Params;
@group(0) @binding(1) var<storage, read> FLD: array<vec2<f32>>;
@group(0) @binding(2) var<storage, read> SRC: array<u32>;
@group(0) @binding(3) var<storage, read_write> OUT: array<u32>;

fn cub(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2);
}

// edge clamped source pixel
fn px(x: i32, y: i32) -> vec3<f32> {
    let cx = clamp(x, 0, P.w - 1);
    let cy = clamp(y, 0, P.h - 1) - P.src_y0;
    let v = SRC[cy * P.w + cx];
    return vec3<f32>(f32(v & 255u), f32((v >> 8u) & 255u), f32((v >> 16u) & 255u));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = i32(id.x);
    let r = i32(id.y);
    if (x >= P.w || r >= P.n) {
        return;
    }
    let y = P.y0 + r;
    let gi = x / P.g;
    let gj = y / P.g;
    let tx = f32(x - gi * P.g) / f32(P.g);
    let ty = f32(y - gj * P.g) / f32(P.g);
    let k = gj * P.nx + gi;
    let d = (FLD[k] * (1.0 - tx) + FLD[k + 1] * tx) * (1.0 - ty) + (FLD[k + P.nx] * (1.0 - tx) + FLD[k + P.nx + 1] * tx) * ty;
    let at = r * P.w + x;
    if (abs(d.x) < 0.02 && abs(d.y) < 0.02) {
        OUT[at] = SRC[(y - P.src_y0) * P.w + x];
        return;
    }
    // x - d split into a whole and a fraction, so large coordinates keep the fraction exact
    let fl = floor(d);
    let q = fl - d;
    let qf = floor(q);
    let t = q - qf;
    let x0 = x - i32(fl.x) + i32(qf.x);
    let y0 = y - i32(fl.y) + i32(qf.y);
    let wx = cub(t.x);
    let wy = cub(t.y);
    var s = vec3<f32>(0.0);
    for (var n = 0; n < 4; n += 1) {
        let yy = y0 + n - 1;
        s += wy[n] * (wx.x * px(x0 - 1, yy) + wx.y * px(x0, yy) + wx.z * px(x0 + 1, yy) + wx.w * px(x0 + 2, yy));
    }
    let v = vec3<u32>(floor(clamp(s, vec3<f32>(0.0), vec3<f32>(255.0)) + 0.5));
    OUT[at] = v.x | (v.y << 8u) | (v.z << 16u);
}
