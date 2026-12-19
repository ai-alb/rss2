// Same maths as `match_block` in block.rs, one workgroup per block (html `matchWgsl` 3794, `matchb`).
// Block and window values arrive minus 128. Writes (dx, dy, score, ok) for each block.
@group(0) @binding(0) var<storage, read> P: array<u32>;
@group(0) @binding(1) var<storage, read> TIL: array<f32>;
@group(0) @binding(2) var<storage, read> WIN: array<f32>;
@group(0) @binding(3) var<storage, read_write> RES: array<vec4<f32>>;
var<workgroup> RS: array<f32, 1280>;
var<workgroup> BSC: array<f32, 256>;
var<workgroup> BID: array<u32, 256>;

fn corr(n: f32, sa: f32, sb: f32, saa: f32, sbb: f32, sab: f32) -> f32 {
    let va = saa - sa * sa / n;
    let vb = sbb - sb * sb / n;
    if (va < 1.0 || vb < n * 25.0) {
        return -1.0;
    }
    return (sab - sa * sb / n) / sqrt(va * vb);
}

// parabola top through three scores, at most half a pixel away
fn vtx(a: f32, b: f32, c: f32) -> f32 {
    let q = a - 2.0 * b + c;
    if (q < -1e-9) {
        return clamp(0.5 * (a - c) / q, -0.5, 0.5);
    }
    return 0.0;
}

@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let t = P[0];
    let r = P[1];
    let s = t + 2u * r;
    let w = 2u * r + 1u;
    let tt = t * t;
    let blk = wid.x;
    let til = blk * tt;
    let win = blk * s * s;

    // quick pass: every second pixel, every offset
    var ta = 0.0;
    var taa = 0.0;
    for (var j = 0u; j < t; j += 2u) {
        for (var x = 0u; x < t; x += 2u) {
            let u = TIL[til + j * t + x];
            ta += u;
            taa += u * u;
        }
    }
    let n2 = f32((t / 2u) * (t / 2u));
    var bs = -2.0;
    var bi = 0u;
    for (var o = li; o < w * w; o += 256u) {
        let ox = o % w;
        let oy = o / w;
        var sb = 0.0;
        var sbb = 0.0;
        var sab = 0.0;
        for (var j = 0u; j < t; j += 2u) {
            for (var x = 0u; x < t; x += 2u) {
                let u = TIL[til + j * t + x];
                let v = WIN[win + (j + oy) * s + ox + x];
                sb += v;
                sbb += v * v;
                sab += u * v;
            }
        }
        let c = corr(n2, ta, sb, taa, sbb, sab);
        if (c > bs) {
            bs = c;
            bi = o;
        }
    }
    // every element is written before it is read, so the memory needs no zeroing first
    BSC[li] = bs;
    BID[li] = bi;
    workgroupBarrier();
    for (var h = 128u; h > 0u; h = h / 2u) {
        if (li < h && (BSC[li + h] > BSC[li] || (BSC[li + h] == BSC[li] && BID[li + h] < BID[li]))) {
            BSC[li] = BSC[li + h];
            BID[li] = BID[li + h];
        }
        workgroupBarrier();
    }

    // full resolution: the 3 x 3 round the quick winner (k < 9), then the four neighbours of the best
    let cx = i32(BID[0] % w);
    let cy = i32(BID[0] / w);
    let wi = i32(w) - 1;
    var best = -2.0;
    var bx = 0;
    var by = 0;
    var left = 0.0;
    var right = 0.0;
    var up = 0.0;
    var down = 0.0;
    for (var k = 0u; k < 13u; k += 1u) {
        var ox = bx;
        var oy = by;
        if (k < 9u) {
            ox = clamp(cx + i32(k % 3u) - 1, 0, wi);
            oy = clamp(cy + i32(k / 3u) - 1, 0, wi);
        } else if (k == 9u) {
            ox = max(bx - 1, 0);
        } else if (k == 10u) {
            ox = min(bx + 1, wi);
        } else if (k == 11u) {
            oy = max(by - 1, 0);
        } else {
            oy = min(by + 1, wi);
        }
        var sa = 0.0;
        var sb = 0.0;
        var saa = 0.0;
        var sbb = 0.0;
        var sab = 0.0;
        for (var i = li; i < tt; i += 256u) {
            let u = TIL[til + i];
            let v = WIN[win + (i / t + u32(oy)) * s + u32(ox) + i % t];
            sa += u;
            sb += v;
            saa += u * u;
            sbb += v * v;
            sab += u * v;
        }
        RS[li] = sa;
        RS[256u + li] = sb;
        RS[512u + li] = saa;
        RS[768u + li] = sbb;
        RS[1024u + li] = sab;
        workgroupBarrier();
        for (var h = 128u; h > 0u; h = h / 2u) {
            if (li < h) {
                for (var q = 0u; q < 5u; q += 1u) {
                    RS[q * 256u + li] += RS[q * 256u + li + h];
                }
            }
            workgroupBarrier();
        }
        let score = corr(f32(tt), RS[0], RS[256], RS[512], RS[768], RS[1024]);
        workgroupBarrier();
        if (k < 9u) {
            if (score > best) {
                best = score;
                bx = ox;
                by = oy;
            }
        } else if (k == 9u) {
            left = score;
        } else if (k == 10u) {
            right = score;
        } else if (k == 11u) {
            up = score;
        } else {
            down = score;
        }
    }
    // the score floor comes from the processor side (`PX.min_score`, params slot 2) so both accept the same blocks
    let ok = best >= bitcast<f32>(P[2]) && bx > 0 && by > 0 && bx < wi && by < wi
        && (2.0 * best - left - right > 0.02) && (2.0 * best - up - down > 0.02);
    if (li == 0u) {
        RES[blk] = vec4<f32>(
            f32(bx) - f32(r) + vtx(left, best, right),
            f32(by) - f32(r) + vtx(up, best, down),
            best,
            select(0.0, 1.0, ok),
        );
    }
}
