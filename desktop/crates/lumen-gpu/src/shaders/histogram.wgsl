// Histogramm der Ausgabetextur (RGBA8, sRGB-kodiert wie der Drawingbuffer).
//
// Layout von `bins` (je 256 u32): [0..256) R, [256..512) G, [512..768) B,
// [768..1024) Luminanz. Der Aufrufer leert den Puffer vor dem Dispatch.
// Workgroup-Speicher ist laut WGSL mit 0 initialisiert.

@group(0) @binding(0) var bild: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>, 1024>;

var<workgroup> lokal: array<atomic<u32>, 1024>;

// Rundung wie `js::round` (Math.round, halb nach oben). WGSL-`round`
// rundet halb auf gerade.
fn runde(x: f32) -> f32 {
    return floor(x + 0.5);
}

fn runde3(x: vec3<f32>) -> vec3<f32> {
    return floor(x + vec3<f32>(0.5));
}

@compute @workgroup_size(16, 16, 1)
fn cs_main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let groesse = textureDimensions(bild);
    // Kein fruehes return: workgroupBarrier verlangt einheitlichen Kontrollfluss.
    // Threads ausserhalb der Textur zaehlen nur nichts.
    if (gid.x < groesse.x && gid.y < groesse.y) {
        let v = textureLoad(bild, gid.xy, 0).rgb;
        let rgb8 = runde3(clamp(v, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0);
        let luma = min(255u, u32(runde(dot(rgb8, vec3<f32>(0.2126, 0.7152, 0.0722)))));
        atomicAdd(&lokal[u32(rgb8.r)], 1u);
        atomicAdd(&lokal[256u + u32(rgb8.g)], 1u);
        atomicAdd(&lokal[512u + u32(rgb8.b)], 1u);
        atomicAdd(&lokal[768u + luma], 1u);
    }
    workgroupBarrier();
    // 256 Threads, je 4 Eintraege in den globalen Puffer.
    for (var k = 0u; k < 4u; k++) {
        let i = li * 4u + k;
        let n = atomicLoad(&lokal[i]);
        if (n > 0u) {
            atomicAdd(&bins[i], n);
        }
    }
}
