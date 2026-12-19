// Same scoring as `Buffer::score` in search.rs, one workgroup per (tilt, x, y) candidate
// (html `GPU_WGSL` 2384). Writes six sums per candidate; the score is made on the processor.
@group(0) @binding(0) var<storage, read> SUV: array<vec2<f32>>;
@group(0) @binding(1) var<storage, read> SG: array<u32>;
@group(0) @binding(2) var<storage, read> AT: array<f32>;
@group(0) @binding(3) var<storage, read> AP: array<u32>;
@group(0) @binding(4) var<storage, read> P: array<f32>;
@group(0) @binding(5) var<storage, read_write> OUT: array<f32>;
var<workgroup> R: array<f32, 1536>;

@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let count = u32(P[0]);
    let anchors = u32(P[1]);
    let m = i32(P[2]);
    let stp = P[3];
    let side = u32(2 * m + 1);
    let tilt = wid.z + u32(P[6]);
    let th = P[40u + tilt];
    let c = cos(th);
    let sn = sin(th);
    let dx = f32(i32(wid.x) - m) * stp;
    let row = wid.y + u32(P[7]);
    let dy = f32(i32(row) - m) * stp;
    var n = 0i;
    var sa = 0i;
    var sb = 0i;
    var saa = 0i;
    var sbb = 0i;
    var sab = 0i;
    for (var k = li; k < count; k += 256u) {
        let uv = SUV[k];
        let wx = c * uv.x - sn * uv.y + dx;
        let wy = sn * uv.x + c * uv.y + dy;
        for (var a = 0u; a < anchors; a += 1u) {
            let b = a * 16u;
            let rx = P[8u + 2u * a] + wx;
            let ry = P[9u + 2u * a] + wy;
            let ac = AT[b];
            let asn = AT[b + 1u];
            let qu = ac * rx + asn * ry + AT[b + 2u];
            let qv = -asn * rx + ac * ry + AT[b + 3u];
            if (qu < 0.0 || qu >= AT[b + 4u] || qv < 0.0 || qv >= AT[b + 5u]) {
                continue;
            }
            let gw = bitcast<u32>(AT[b + 8u]);
            let gh = bitcast<u32>(AT[b + 9u]);
            let i = min(u32(qu * AT[b + 6u]), gw - 1u);
            let j = min(u32(qv * AT[b + 7u]), gh - 1u);
            let at = bitcast<u32>(AT[b + 10u]) * 4u + j * gw + i;
            let va = i32((AP[at >> 2u] >> ((at & 3u) * 8u)) & 255u) - 128;
            let vb = i32((SG[k >> 2u] >> ((k & 3u) * 8u)) & 255u) - 128;
            n += 1;
            sa += va;
            sb += vb;
            saa += va * va;
            sbb += vb * vb;
            sab += va * vb;
            break;
        }
    }
    // every element is written here, so the memory needs no zeroing first
    R[li] = f32(n);
    R[256u + li] = f32(sa);
    R[512u + li] = f32(sb);
    R[768u + li] = f32(saa);
    R[1024u + li] = f32(sbb);
    R[1280u + li] = f32(sab);
    workgroupBarrier();
    for (var h = 128u; h > 0u; h = h / 2u) {
        if (li < h) {
            for (var j = 0u; j < 6u; j += 1u) {
                R[j * 256u + li] += R[j * 256u + li + h];
            }
        }
        workgroupBarrier();
    }
    if (li == 0u) {
        let o = ((tilt * side + row) * side + wid.x) * 6u;
        for (var j = 0u; j < 6u; j += 1u) {
            OUT[o + j] = R[j * 256u];
        }
    }
}
