// Whole-workgroup tile counting for large Gaussians (after common.wgsl): shared by viewers (`big tiles`) and
// training (`big tiles` / `big tiles 8`), requiring no subgroup operations.

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(2) var<storage, read_write> proj4: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> counts: array<u32>;
@group(0) @binding(6) var<storage, read_write> big: array<atomic<u32>>;

const BIG_CAP: u32 = 65535u;

var<workgroup> big_listed: u32;
var<workgroup> big_hits: atomic<u32>;

// One workgroup a listed Gaussian (a grid of workgroups going through the list): its tiles counted by all 256 threads.
// One with no tile left after all is not shown (slot 15 back to 0), as project.wgsl leaves it.
@compute @workgroup_size(256)
fn project_big(@builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (li == 0u) {
        big_listed = min(atomicLoad(&big[0]), BIG_CAP);
    }
    let listed = workgroupUniformLoad(&big_listed);
    for (var k = wid.x; k < listed; k += nwg.x) {
        let i = atomicLoad(&big[1u + k]);
        let o4 = 4u * i;
        let q0 = proj4[o4];
        let q1 = proj4[o4 + 1u];
        let q2 = proj4[o4 + 2u];
        let q3 = proj4[o4 + 3u];
        let m = q0.xy;
        let conic = vec3<f32>(q0.z, q0.w, q1.x);
        // A shaped splat (a lens of a shape, project.wgsl) reaches its soft edge.
        let tau = stored_reach(q1.z, conic.x);
        let x0 = bitcast<u32>(q2.w);
        let y0 = bitcast<u32>(q3.x);
        let bw = bitcast<u32>(q3.y) - x0;
        let tiles = bw * (bitcast<u32>(q3.z) - y0);
        if (li == 0u) {
            atomicStore(&big_hits, 0u);
        }
        workgroupBarrier();
        var mine = 0u;
        for (var t = li; t < tiles; t += 256u) {
            if (tile_hit(m, conic, tau, x0 + t % bw, y0 + t / bw)) {
                mine++;
            }
        }
        atomicAdd(&big_hits, mine);
        workgroupBarrier();
        if (li == 0u) {
            let h = atomicLoad(&big_hits);
            counts[i] = h;
            if (h == 0u) {
                proj4[o4 + 3u] = vec4<f32>(q3.xyz, 0.0);
            }
        }
        workgroupBarrier();
    }
}
