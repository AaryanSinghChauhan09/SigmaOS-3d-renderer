#![forbid(unsafe_code)]
//! SigmaOS-3d-renderer — minimal software rasterizer.
//!
//! Parses Wavefront OBJ (v/vt/vn/f), rasterizes triangles with
//! a z-buffer into an RGB framebuffer, outputs binary PPM (P6).
//! Flat shading + simple directional light. No GPU deps.

/// Vertex position.
pub type V3 = [f32; 3];
/// UV coordinate.
pub type V2 = [f32; 2];

/// Parsed mesh.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub verts: Vec<V3>,
    pub uvs: Vec<V2>,
    pub normals: Vec<V3>,
    /// faces as (vi, ti, ni) 0-based triples
    pub faces: Vec<Vec<(usize, usize, usize)>>,
}

/// Parse OBJ text (v/vt/vn/f, supports v//n and v/vt/n forms).
pub fn parse_obj(text: &str) -> Mesh {
    let mut m = Mesh::default();
    for raw in text.lines() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let mut it = l.split_whitespace();
        match it.next() {
            Some("v") => {
                if let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next()) {
                    if let (Ok(x), Ok(y), Ok(z)) = (x.parse(), y.parse(), z.parse()) {
                        m.verts.push([x, y, z]);
                    }
                }
            }
            Some("vt") => {
                if let (Some(u), Some(v)) = (it.next(), it.next()) {
                    m.uvs
                        .push([u.parse().unwrap_or(0.0), v.parse().unwrap_or(0.0)]);
                }
            }
            Some("vn") => {
                if let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next()) {
                    if let (Ok(x), Ok(y), Ok(z)) = (x.parse(), y.parse(), z.parse()) {
                        m.normals.push([x, y, z]);
                    }
                }
            }
            Some("f") => {
                let face: Vec<(usize, usize, usize)> = it
                    .filter_map(|tok| {
                        let mut parts = tok.split('/');
                        let vi = parts.next()?.parse::<isize>().ok()?;
                        let ti = parts.next().and_then(|s| {
                            if s.is_empty() {
                                None
                            } else {
                                s.parse::<isize>().ok()
                            }
                        });
                        let ni = parts.next().and_then(|s| {
                            if s.is_empty() {
                                None
                            } else {
                                s.parse::<isize>().ok()
                            }
                        });
                        // OBJ indices are 1-based, negative = relative
                        let vi = resolve(vi, m.verts.len())?;
                        let ti = ti.and_then(|i| resolve(i, m.uvs.len())).unwrap_or(0);
                        let ni = ni.and_then(|i| resolve(i, m.normals.len())).unwrap_or(0);
                        Some((vi, ti, ni))
                    })
                    .collect();
                if face.len() >= 3 {
                    m.faces.push(face);
                }
            }
            _ => {}
        }
    }
    m
}

/// Resolve 1-based/negative OBJ index to 0-based; None if out of range.
fn resolve(idx: isize, len: usize) -> Option<usize> {
    let i = if idx > 0 { idx - 1 } else { len as isize + idx };
    if i >= 0 && (i as usize) < len {
        Some(i as usize)
    } else {
        None
    }
}

/// Bounding box of mesh.
pub fn bbox(m: &Mesh) -> Option<([f32; 3], [f32; 3])> {
    if m.verts.is_empty() {
        return None;
    }
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for v in &m.verts {
        for i in 0..3 {
            min[i] = min[i].min(v[i]);
            max[i] = max[i].max(v[i]);
        }
    }
    Some((min, max))
}

/// A rasterizer: width×height framebuffer + z-buffer.
pub struct Rasterizer {
    pub w: usize,
    pub h: usize,
    pub pixels: Vec<[u8; 3]>,
    pub zbuf: Vec<f32>,
}

impl Rasterizer {
    pub fn new(w: usize, h: usize, bg: [u8; 3]) -> Self {
        Self {
            w,
            h,
            pixels: vec![bg; w * h],
            zbuf: vec![f32::INFINITY; w * h],
        }
    }

    /// Project a 3D point to screen using a pinhole camera.
    /// eye at origin looking +Z? We use simple perspective:
    /// screen_x = cx + fx * x/z, screen_y = cy - fy * y/z.
    pub fn project(p: V3, fov: f32) -> Option<(f32, f32, f32)> {
        if p[2] <= 0.01 {
            return None;
        }
        let s = 1.0 / p[2].tan(); // placeholder; caller scales
        let _ = s;
        // simple: focal = 1/tan(fov/2)
        let focal = 1.0 / (fov / 2.0).tan();
        Some((focal * p[0] / p[2], focal * p[1] / p[2], p[2]))
    }

    /// Rasterize one triangle (screen-space coords + view z).
    /// color shaded by face normal · light.
    pub fn tri(
        &mut self,
        p0: (f32, f32, f32),
        p1: (f32, f32, f32),
        p2: (f32, f32, f32),
        color: [u8; 3],
    ) {
        // bounding box
        let minx = p0.0.min(p1.0).min(p2.0).max(0.0) as usize;
        let maxx = p0.0.max(p1.0).max(p2.0).min(self.w as f32 - 1.0) as usize;
        let miny = p0.1.min(p1.1).min(p2.1).max(0.0) as usize;
        let maxy = p0.1.max(p1.1).max(p2.1).min(self.h as f32 - 1.0) as usize;
        if minx > maxx || miny > maxy {
            return;
        }
        let area = edge(p0, p1, p2);
        if area.abs() < 1e-6 {
            return;
        }
        for y in miny..=maxy {
            for x in minx..=maxx {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = edge(p1, p2, (px, py, 0.0)) / area;
                let w1 = edge(p2, p0, (px, py, 0.0)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * p0.2 + w1 * p1.2 + w2 * p2.2;
                let idx = y * self.w + x;
                if z < self.zbuf[idx] {
                    self.zbuf[idx] = z;
                    self.pixels[idx] = color;
                }
            }
        }
    }

    /// Lambert shading: color * max(0, n·l).
    pub fn shade(base: [u8; 3], normal: V3, light: V3) -> [u8; 3] {
        let nl = dot(normal, light);
        let f = nl.max(0.0);
        [
            (base[0] as f32 * f) as u8,
            (base[1] as f32 * f) as u8,
            (base[2] as f32 * f) as u8,
        ]
    }

    /// Encode framebuffer as binary PPM (P6).
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for p in &self.pixels {
            out.extend_from_slice(p);
        }
        out
    }
}

fn edge(a: (f32, f32, f32), b: (f32, f32, f32), p: (f32, f32, f32)) -> f32 {
    (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Normalize a vector.
pub fn normalize(v: V3) -> V3 {
    let l = dot(v, v).sqrt();
    if l > 0.0 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        v
    }
}

/// Face normal via Newell's method (robust for n-gons).
pub fn face_normal(verts: &[V3]) -> V3 {
    let mut n = [0.0f32; 3];
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    normalize(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_parse() {
        let t = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 0 1\nf 1//1 2//1 3//1\n";
        let m = parse_obj(t);
        assert_eq!(m.verts.len(), 3);
        assert_eq!(m.faces.len(), 1);
        assert_eq!(m.faces[0][0], (0, 0, 0));
    }

    #[test]
    fn negative_index() {
        let t = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\n";
        let m = parse_obj(t);
        assert_eq!(m.faces[0].len(), 3);
    }

    #[test]
    fn raster_tri() {
        let mut r = Rasterizer::new(10, 10, [0, 0, 0]);
        r.tri(
            (1.0, 1.0, 1.0),
            (8.0, 1.0, 1.0),
            (1.0, 8.0, 1.0),
            [255, 0, 0],
        );
        assert_eq!(r.pixels[3 * 10 + 3], [255, 0, 0]);
        assert!(r.to_ppm().starts_with(b"P6\n10 10\n255\n"));
    }

    #[test]
    fn newell_normal() {
        let n = face_normal(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        assert!((n[2] - 1.0).abs() < 1e-5 || (n[2] + 1.0).abs() < 1e-5);
    }

    #[test]
    fn shade_lambert() {
        let c = Rasterizer::shade([200, 200, 200], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]);
        assert_eq!(c, [200, 200, 200]);
        let dark = Rasterizer::shade([200, 200, 200], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]);
        assert_eq!(dark, [0, 0, 0]);
    }
}
