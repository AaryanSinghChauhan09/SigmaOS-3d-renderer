#![forbid(unsafe_code)]
use sigmaos_3d_renderer::*;
use std::io::Read;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| {
        eprintln!("usage: SigmaOS-3d-renderer <model.obj> [out.ppm] [size]");
        std::process::exit(2);
    });
    let size: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(320);
    let mut text = String::new();
    match std::fs::File::open(&path) {
        Ok(mut f) => {
            let _ = f.read_to_string(&mut text);
        }
        Err(e) => {
            eprintln!("open {path}: {e}");
            std::process::exit(1);
        }
    }
    let mesh = parse_obj(&text);
    println!(
        "mesh: {} verts {} faces",
        mesh.verts.len(),
        mesh.faces.len()
    );
    if let Some((mn, mx)) = bbox(&mesh) {
        println!("bbox: {:?} .. {:?}", mn, mx);
    }
    // simple orthographic-ish render: scale mesh to fit, z = depth
    let mut r = Rasterizer::new(size, size, [20, 20, 28]);
    let light = normalize([0.4, 0.6, 0.8]);
    let cx = size as f32 / 2.0;
    let scale = (size as f32 * 0.45)
        / bbox(&mesh)
            .map(|(mn, mx)| {
                let mut d = 0.0f32;
                for i in 0..3 {
                    d = d.max(mx[i] - mn[i]);
                }
                d.max(0.001)
            })
            .unwrap_or(1.0);
    let center: V3 = bbox(&mesh)
        .map(|(mn, mx)| {
            [
                (mn[0] + mx[0]) / 2.0,
                (mn[1] + mx[1]) / 2.0,
                (mn[2] + mx[2]) / 2.0,
            ]
        })
        .unwrap_or([0.0; 3]);
    for face in &mesh.faces {
        let pts: Vec<V3> = face.iter().map(|(vi, _, _)| mesh.verts[*vi]).collect();
        let n = face_normal(&pts);
        if n[2] <= 0.0 {
            continue;
        } // backface cull (camera looks -z? we keep +z toward viewer)
        let base = [180u8, 120, 80];
        let col = Rasterizer::shade(base, n, light);
        // project: x,y scaled, z used for depth ordering via zbuf offset
        let proj: Vec<(f32, f32, f32)> = pts
            .iter()
            .map(|p| {
                let dx = (p[0] - center[0]) * scale;
                let dy = -(p[1] - center[1]) * scale; // flip y
                let dz = 1000.0 - (p[2] - center[2]) * scale; // nearer = smaller z
                (cx + dx, cx + dy, dz)
            })
            .collect();
        // fan-triangulate
        for i in 1..proj.len() - 1 {
            r.tri(proj[0], proj[i], proj[i + 1], col);
        }
    }
    let out = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "/tmp/render.ppm".into());
    std::fs::write(&out, r.to_ppm()).unwrap();
    println!("wrote {out}");
}
