//! Pixar USD: .usda (text), .usdc (binary "crate"), .usd (either) and .usdz (zip package),
//! read with the pure-Rust `openusd` crate.
//!
//! What is read: every visible `Mesh` prim (instances included) with its world transform,
//! normals, the `st` texture coordinates, `displayColor`, and the bound `UsdPreviewSurface`
//! material (diffuse colour or a `UsdUVTexture` image). `GeomSubset`s of the `materialBind`
//! family become separate parts. Z-up stages are turned Y-up like every other format here.

use super::texture::TextureCache;
use crate::model::{Mesh, Model};
use glam::{Mat4, Vec3};
use openusd::{gf, sdf, tf, usd};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

type R<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    format!("USD: {e}")
}

/// A value of an attribute, if it has one (errors count as "no value").
fn get<T>(prim: &usd::Prim, name: &str) -> Option<T>
where
    T: openusd::vt::FromValue,
    T::Error: Into<openusd::Error>,
{
    prim.attribute(name).get::<T>().ok().flatten()
}

fn token(prim: &usd::Prim, name: &str) -> Option<String> {
    get::<tf::Token>(prim, name).map(|t| t.as_str().to_string())
}

fn interpolation(prim: &usd::Prim, name: &str) -> String {
    prim.attribute(name)
        .metadata::<tf::Token>("interpolation")
        .ok()
        .flatten()
        .map(|t| t.as_str().to_string())
        .unwrap_or_else(|| "vertex".into())
}

/// The prim a property path belongs to ("/a/b.outputs:rgb" → "/a/b").
fn prim_of(stage: &usd::Stage, p: &sdf::Path) -> Option<usd::Prim> {
    let s = p.to_string();
    let prim_path = s.split('.').next()?.to_string();
    stage.prim(prim_path.as_str()).ok()
}

/// First connection source of an attribute (shader input/output wiring).
fn source(prim: &usd::Prim, name: &str) -> Option<usd::Prim> {
    let c = prim.attribute(name).connections().ok()?;
    prim_of(prim.stage(), c.first()?)
}

/// A primvar on a mesh (value, interpolation, optional indices).
struct Primvar<T> {
    values: Vec<T>,
    interp: String,
    indices: Option<Vec<i32>>,
}

fn primvar<T>(prim: &usd::Prim, name: &str) -> Option<Primvar<T>>
where
    Vec<T>: openusd::vt::FromValue,
    <Vec<T> as TryFrom<openusd::vt::Value>>::Error: Into<openusd::Error>,
{
    let values = get::<Vec<T>>(prim, name)?;
    if values.is_empty() {
        return None;
    }
    Some(Primvar { values, interp: interpolation(prim, name), indices: get::<Vec<i32>>(prim, &format!("{name}:indices")) })
}

impl<T: Copy> Primvar<T> {
    /// Value for a face corner: `face` index, `corner` = running face-vertex index, `point` index.
    fn at(&self, face: usize, corner: usize, point: usize) -> Option<T> {
        let k = match self.interp.as_str() {
            "faceVarying" => corner,
            "uniform" => face,
            "constant" => 0,
            _ => point, // vertex / varying
        };
        let k = match &self.indices {
            Some(ix) => *ix.get(k)? as usize,
            None => k,
        };
        self.values.get(k).copied()
    }
}

/// What a material contributes: diffuse colour and an optional texture.
#[derive(Clone, Default)]
struct Look {
    name: Option<String>,
    color: Option<[f32; 3]>,
    texture: Option<usize>,
    /// Name of the primvar the texture reads its coordinates from.
    st: Option<String>,
    opacity: Option<f32>,
}

struct Ctx<'a> {
    path: &'a Path,
    /// Files inside a .usdz package, by lower-case path.
    package: HashMap<String, Vec<u8>>,
    cache: TextureCache,
    looks: HashMap<String, Look>,
}

impl Ctx<'_> {
    fn image(&mut self, model: &mut Model, asset: &str) -> Option<usize> {
        // "pkg.usdz[textures/a.png]" style paths: keep the inner part.
        let inner = asset.rsplit_once('[').map(|(_, b)| b.trim_end_matches(']')).unwrap_or(asset);
        let norm = inner.trim_start_matches("./").replace('\\', "/").to_ascii_lowercase();
        if !self.package.is_empty() {
            let hit = self.package.get(&norm).map(|b| (norm.clone(), b)).or_else(|| {
                let file = norm.rsplit('/').next().unwrap_or(&norm).to_string();
                self.package.iter().find(|(k, _)| k.rsplit('/').next() == Some(file.as_str())).map(|(k, b)| (k.clone(), b))
            });
            if let Some((key, bytes)) = hit {
                let bytes = bytes.clone();
                return self.cache.from_bytes(model, &key, inner, &bytes);
            }
        }
        let base = self.path.parent().unwrap_or(Path::new("."));
        self.cache.from_paths(model, base, &[inner])
    }

    fn look(&mut self, model: &mut Model, material: &usd::Prim) -> Look {
        let key = material.path().to_string();
        if let Some(l) = self.looks.get(&key) {
            return l.clone();
        }
        let mut look = Look { name: material.path().name().map(|n| n.to_string()), ..Default::default() };
        // outputs:surface → UsdPreviewSurface (also try the "universal" render context outputs).
        let surface = ["outputs:surface", "outputs:ri:surface", "outputs:mdl:surface"]
            .iter()
            .find_map(|o| source(material, o));
        if let Some(shader) = surface {
            look.opacity = get::<f32>(&shader, "inputs:opacity").filter(|o| *o < 1.0);
            let input = "inputs:diffuseColor";
            if let Some(tex) = source(&shader, input) {
                if let Some(file) = get::<sdf::AssetPath>(&tex, "inputs:file") {
                    let raw = file.authored_path.to_string();
                    if !raw.is_empty() {
                        look.texture = self.image(model, &raw);
                    }
                }
                if let Some(reader) = source(&tex, "inputs:st") {
                    look.st = get::<String>(&reader, "inputs:varname")
                        .or_else(|| token(&reader, "inputs:varname"))
                        .filter(|s| !s.is_empty());
                }
                // UsdUVTexture "fallback" / scale tint the image.
                if let Some(s) = get::<gf::Vec4f>(&tex, "inputs:scale") {
                    if (s.x, s.y, s.z) != (1.0, 1.0, 1.0) && look.texture.is_some() {
                        look.color = Some([s.x, s.y, s.z]);
                    }
                }
            } else if let Some(c) = get::<gf::Vec3f>(&shader, input) {
                look.color = Some([c.x, c.y, c.z]);
            }
        }
        self.looks.insert(key, look.clone());
        look
    }
}

/// Material bound to `prim` (its own binding first, then its ancestors').
fn bound_material(prim: &usd::Prim) -> Option<usd::Prim> {
    let mut cur = Some(prim.clone());
    while let Some(p) = cur {
        for rel in ["material:binding", "material:binding:preview", "material:binding:full"] {
            if let Ok(t) = p.relationship(rel).targets() {
                if let Some(path) = t.first() {
                    if let Ok(m) = prim.stage().prim(path.clone()) {
                        return Some(m);
                    }
                }
            }
        }
        cur = p.parent();
    }
    None
}

fn hidden(prim: &usd::Prim) -> bool {
    let mut cur = Some(prim.clone());
    while let Some(p) = cur {
        if token(&p, "visibility").as_deref() == Some("invisible") {
            return true;
        }
        if matches!(token(&p, "purpose").as_deref(), Some("guide") | Some("proxy")) {
            return true;
        }
        cur = p.parent();
    }
    false
}

fn read_package(path: &Path) -> R<HashMap<String, Vec<u8>>> {
    let f = std::fs::File::open(path).map_err(err)?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("USDZ: not a valid package ({e})"))?;
    let mut out = HashMap::new();
    for i in 0..zip.len() {
        let Ok(mut e) = zip.by_index(i) else { continue };
        if e.is_dir() {
            continue;
        }
        let name = e.name().replace('\\', "/").to_ascii_lowercase();
        let is_image = [".png", ".jpg", ".jpeg", ".tga", ".bmp", ".tif", ".tiff"].iter().any(|x| name.ends_with(x));
        if is_image {
            let mut b = Vec::new();
            if e.read_to_end(&mut b).is_ok() {
                out.insert(name, b);
            }
        }
    }
    Ok(out)
}


// ---------------------------------------------------------------- implicit shapes

const SEG: usize = 48;
const RINGS: usize = 24;

/// Positions, normals, UVs (top-left origin) and triangles of a generated shape.
#[derive(Default)]
struct Shape {
    p: Vec<[f32; 3]>,
    n: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    i: Vec<u32>,
}

impl Shape {
    fn vert(&mut self, p: Vec3, n: Vec3, uv: [f32; 2]) -> u32 {
        self.p.push(p.to_array());
        self.n.push(n.normalize_or_zero().to_array());
        self.uv.push(uv);
        (self.p.len() - 1) as u32
    }

    /// A surface of revolution around +Z: `profile` gives (radius, z, normal radial part, normal z part)
    /// for t in 0..=1 (bottom to top).
    fn lathe(&mut self, rows: usize, profile: impl Fn(f32) -> (f32, f32, f32, f32)) {
        let start = self.p.len() as u32;
        for r in 0..=rows {
            let t = r as f32 / rows as f32;
            let (rad, z, nr, nz) = profile(t);
            for s in 0..=SEG {
                let a = s as f32 / SEG as f32 * std::f32::consts::TAU;
                let (c, sn) = (a.cos(), a.sin());
                self.vert(Vec3::new(rad * c, rad * sn, z), Vec3::new(nr * c, nr * sn, nz), [s as f32 / SEG as f32, 1.0 - t]);
            }
        }
        let w = (SEG + 1) as u32;
        for r in 0..rows as u32 {
            for s in 0..SEG as u32 {
                let a = start + r * w + s;
                let b = a + w;
                self.i.extend_from_slice(&[a, a + 1, b + 1, a, b + 1, b]);
            }
        }
    }

    /// A flat disc at height `z` facing up (`up`) or down.
    fn disc(&mut self, rad: f32, z: f32, up: bool) {
        let nz = if up { 1.0 } else { -1.0 };
        let c = self.vert(Vec3::new(0.0, 0.0, z), Vec3::Z * nz, [0.5, 0.5]);
        let start = self.p.len() as u32;
        for s in 0..=SEG {
            let a = s as f32 / SEG as f32 * std::f32::consts::TAU;
            self.vert(Vec3::new(rad * a.cos(), rad * a.sin(), z), Vec3::Z * nz, [0.5 + 0.5 * a.cos(), 0.5 - 0.5 * a.sin()]);
        }
        for s in 0..SEG as u32 {
            let (a, b) = (start + s, start + s + 1);
            if up {
                self.i.extend_from_slice(&[c, a, b]);
            } else {
                self.i.extend_from_slice(&[c, b, a]);
            }
        }
    }
}

fn num(prim: &usd::Prim, name: &str, default: f32) -> f32 {
    get::<f64>(prim, name).map(|v| v as f32).or_else(|| get::<f32>(prim, name)).unwrap_or(default)
}

/// Rotation that turns the shape's +Z axis into the prim's `axis`.
fn axis_rot(prim: &usd::Prim, default: &str) -> Mat4 {
    match token(prim, "axis").as_deref().unwrap_or(default) {
        "X" => Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2),
        "Y" => Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        _ => Mat4::IDENTITY,
    }
}

/// Triangulates the implicit UsdGeom shapes (Sphere, Cube, Cylinder, Cone, Capsule, Plane).
fn shape(prim: &usd::Prim, ty: &str) -> Option<Shape> {
    use std::f32::consts::PI;
    let mut s = Shape::default();
    let rot = match ty {
        "Sphere" => {
            let r = num(prim, "radius", 1.0);
            s.lathe(RINGS, |t| {
                let a = -PI / 2.0 + t * PI;
                (r * a.cos(), r * a.sin(), a.cos(), a.sin())
            });
            Mat4::IDENTITY
        }
        "Cube" => {
            let h = num(prim, "size", 2.0) / 2.0;
            for (n, u, v) in [
                (Vec3::X, Vec3::Y, Vec3::Z),
                (-Vec3::X, -Vec3::Y, Vec3::Z),
                (Vec3::Y, -Vec3::X, Vec3::Z),
                (-Vec3::Y, Vec3::X, Vec3::Z),
                (Vec3::Z, Vec3::X, Vec3::Y),
                (-Vec3::Z, Vec3::X, -Vec3::Y),
            ] {
                let c = n * h;
                let q = [
                    s.vert(c - u * h - v * h, n, [0.0, 1.0]),
                    s.vert(c + u * h - v * h, n, [1.0, 1.0]),
                    s.vert(c + u * h + v * h, n, [1.0, 0.0]),
                    s.vert(c - u * h + v * h, n, [0.0, 0.0]),
                ];
                s.i.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
            }
            Mat4::IDENTITY
        }
        "Cylinder" | "Cylinder_1" => {
            let (r, h) = (num(prim, "radius", 1.0), num(prim, "height", 2.0));
            s.lathe(1, |t| (r, -h / 2.0 + t * h, 1.0, 0.0));
            s.disc(r, h / 2.0, true);
            s.disc(r, -h / 2.0, false);
            axis_rot(prim, "Z")
        }
        "Cone" => {
            let (r, h) = (num(prim, "radius", 1.0), num(prim, "height", 2.0));
            let len = (r * r + h * h).sqrt().max(1e-6);
            s.lathe(1, |t| (r * (1.0 - t), -h / 2.0 + t * h, h / len, r / len));
            s.disc(r, -h / 2.0, false);
            axis_rot(prim, "Z")
        }
        "Capsule" | "Capsule_1" => {
            let (r, h) = (num(prim, "radius", 0.5), num(prim, "height", 1.0));
            let half = h / 2.0;
            s.lathe(RINGS, |t| {
                // bottom hemisphere, side, top hemisphere
                if t < 0.4 {
                    let a = -PI / 2.0 + t / 0.4 * PI / 2.0;
                    (r * a.cos(), -half + r * a.sin(), a.cos(), a.sin())
                } else if t < 0.6 {
                    (r, -half + (t - 0.4) / 0.2 * h, 1.0, 0.0)
                } else {
                    let a = (t - 0.6) / 0.4 * PI / 2.0;
                    (r * a.cos(), half + r * a.sin(), a.cos(), a.sin())
                }
            });
            axis_rot(prim, "Z")
        }
        "Plane" => {
            let (w, l) = (num(prim, "width", 2.0) / 2.0, num(prim, "length", 2.0) / 2.0);
            let q = [
                s.vert(Vec3::new(-w, -l, 0.0), Vec3::Z, [0.0, 1.0]),
                s.vert(Vec3::new(w, -l, 0.0), Vec3::Z, [1.0, 1.0]),
                s.vert(Vec3::new(w, l, 0.0), Vec3::Z, [1.0, 0.0]),
                s.vert(Vec3::new(-w, l, 0.0), Vec3::Z, [0.0, 0.0]),
            ];
            s.i.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
            axis_rot(prim, "Z")
        }
        _ => return None,
    };
    if rot != Mat4::IDENTITY {
        for p in &mut s.p {
            *p = rot.transform_point3(Vec3::from(*p)).to_array();
        }
        for n in &mut s.n {
            *n = rot.transform_vector3(Vec3::from(*n)).to_array();
        }
    }
    Some(s)
}

pub fn load(path: &Path) -> R<Model> {
    let stage = usd::Stage::builder()
        .schema_registry(openusd_schemas::schema_registry())
        .open(path.to_str().ok_or("USD: the file path is not valid Unicode")?)
        .map_err(err)?;
    let package = if super::ext_of(path) == "usdz" { read_package(path)? } else { HashMap::new() };
    let mut cx = Ctx { path, package, cache: TextureCache::default(), looks: HashMap::new() };
    let mut model = Model::default();

    // Y-up output: a Z-up stage is turned (x, y, z) → (x, z, -y).
    let up_z = matches!(openusd_schemas::geom::stage_up_axis(&stage), Ok(openusd_schemas::geom::UpAxis::Z));
    let fix = if up_z { Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2) } else { Mat4::IDENTITY };

    let mut paths = Vec::new();
    stage
        .traverse(usd::PrimPredicate::DEFAULT.with_instance_proxies(true), |p| paths.push(p.clone()))
        .map_err(err)?;
    let mut xf = openusd_schemas::geom::XformCache::new(None);
    let mut names: HashMap<String, usize> = HashMap::new();

    for p in paths {
        let Ok(prim) = stage.prim(p) else { continue };
        let ty = prim.type_name().ok().flatten().map(|t| t.as_str().to_string()).unwrap_or_default();
        if ty != "Mesh" {
            let Some(sh) = shape(&prim, &ty) else { continue };
            let world = fix * xf.local_to_world_transform(&prim).map(|m| Mat4::from_cols_array(&m.0.map(|x| x as f32))).unwrap_or(Mat4::IDENTITY);
            let look = bound_material(&prim).map(|m| cx.look(&mut model, &m)).unwrap_or_default();
            let mut out = Mesh::new(prim.path().name().unwrap_or(&ty).to_string());
            out.material = look.name.clone();
            out.opacity = look.opacity.unwrap_or(1.0);
            out.positions = sh.p;
            out.normals = sh.n;
            out.indices = sh.i;
            if look.texture.is_some() {
                out.uvs = sh.uv;
                out.texture = look.texture;
                out.color = look.color.unwrap_or([1.0; 3]);
            } else if let Some(c) = look.color {
                out.color = c;
            } else if let Some(c) = get::<Vec<gf::Vec3f>>(&prim, "primvars:displayColor").and_then(|v| v.first().copied()) {
                out.color = [c.x, c.y, c.z];
            }
            out.hidden = hidden(&prim);
            out.transform(world);
            let c = names.entry(out.name.clone()).or_insert(0);
            *c += 1;
            if *c > 1 {
                out.name = format!("{} {}", out.name, c);
            }
            model.meshes.push(out);
            continue;
        }
        let (Some(points), Some(counts), Some(idx)) = (
            get::<Vec<gf::Vec3f>>(&prim, "points"),
            get::<Vec<i32>>(&prim, "faceVertexCounts"),
            get::<Vec<i32>>(&prim, "faceVertexIndices"),
        ) else {
            continue;
        };
        if points.is_empty() || counts.is_empty() {
            continue;
        }
        let world = xf.local_to_world_transform(&prim).map(|m| Mat4::from_cols_array(&m.0.map(|x| x as f32))).unwrap_or(Mat4::IDENTITY);
        let world = fix * world;
        let left = token(&prim, "orientation").as_deref() == Some("leftHanded");
        let normals = primvar::<gf::Vec3f>(&prim, "normals").or_else(|| primvar::<gf::Vec3f>(&prim, "primvars:normals"));
        let colors = primvar::<gf::Vec3f>(&prim, "primvars:displayColor");

        // Name: the mesh prim, or its parent Xform when Blender-style "Obj/Mesh" nesting.
        let mesh_name = prim.path().name().unwrap_or("Mesh").to_string();
        let base_name = match prim.parent() {
            Some(par) if par.children().map(|c| c.len()).unwrap_or(0) == 1 && par.path().name().is_some() => {
                par.path().name().unwrap().to_string()
            }
            _ => mesh_name,
        };

        // Face → part. Material subsets split the mesh; the rest keeps the mesh's binding.
        let mut face_part = vec![0usize; counts.len()];
        let mut parts: Vec<(String, Option<usd::Prim>)> = vec![(String::new(), bound_material(&prim))];
        for child in prim.children().unwrap_or_default() {
            if child.type_name().ok().flatten().map(|t| t.as_str() == "GeomSubset") != Some(true) {
                continue;
            }
            if token(&child, "familyName").as_deref() != Some("materialBind") {
                continue;
            }
            let Some(ix) = get::<Vec<i32>>(&child, "indices") else { continue };
            let mat = bound_material(&child);
            parts.push((child.path().name().unwrap_or("subset").to_string(), mat));
            let k = parts.len() - 1;
            for f in ix {
                if let Some(slot) = face_part.get_mut(f as usize) {
                    *slot = k;
                }
            }
        }
        let looks: Vec<Look> = parts.iter().map(|(_, m)| m.as_ref().map(|m| cx.look(&mut model, m)).unwrap_or_default()).collect();
        let sts: Vec<Option<Primvar<gf::Vec2f>>> = looks
            .iter()
            .map(|l| {
                let name = l.st.clone().unwrap_or_else(|| "st".into());
                primvar::<gf::Vec2f>(&prim, &format!("primvars:{name}"))
                    .or_else(|| primvar::<gf::Vec2f>(&prim, "primvars:st"))
                    .or_else(|| primvar::<gf::Vec2f>(&prim, "primvars:UVMap"))
                    .or_else(|| primvar::<gf::Vec2f>(&prim, "primvars:st0"))
            })
            .collect();

        let used: Vec<usize> = {
            let mut u: Vec<usize> = face_part.clone();
            u.sort_unstable();
            u.dedup();
            u
        };
        for &k in &used {
            let look = &looks[k];
            let st = &sts[k];
            let textured = look.texture.is_some() && st.is_some();
            let label = if used.len() > 1 {
                let part = if parts[k].0.is_empty() { look.name.clone().unwrap_or_else(|| "rest".into()) } else { parts[k].0.clone() };
                format!("{base_name} [{part}]")
            } else {
                base_name.clone()
            };
            let mut out = Mesh::new(label);
            out.material = look.name.clone();
            out.opacity = look.opacity.unwrap_or(1.0);
            let mut verts: HashMap<(u32, [u32; 2], [u32; 3]), u32> = HashMap::new();
            let mut col_sum = [0.0f32; 3];
            let mut col_n = 0usize;
            let mut corner = 0usize;
            for (f, &n) in counts.iter().enumerate() {
                let n = n.max(0) as usize;
                if face_part[f] != k || n < 3 {
                    corner += n;
                    continue;
                }
                let mut poly = Vec::with_capacity(n);
                for c in 0..n {
                    let Some(&pi) = idx.get(corner + c) else { break };
                    let pi = pi as usize;
                    if pi >= points.len() {
                        break;
                    }
                    let uv = if textured { st.as_ref().unwrap().at(f, corner + c, pi).map(|t| [t.x, 1.0 - t.y]).unwrap_or([0.0, 0.0]) } else { [0.0, 0.0] };
                    let nr = normals.as_ref().and_then(|nv| nv.at(f, corner + c, pi)).map(|v| [v.x, v.y, v.z]);
                    if let Some(cv) = colors.as_ref().and_then(|cv| cv.at(f, corner + c, pi)) {
                        col_sum[0] += cv.x;
                        col_sum[1] += cv.y;
                        col_sum[2] += cv.z;
                        col_n += 1;
                    }
                    let key = (pi as u32, uv.map(f32::to_bits), nr.unwrap_or([0.0; 3]).map(f32::to_bits));
                    let v = *verts.entry(key).or_insert_with(|| {
                        let p = points[pi];
                        out.positions.push([p.x, p.y, p.z]);
                        if let Some(nr) = nr {
                            out.normals.push(nr);
                        }
                        if textured {
                            out.uvs.push(uv);
                        }
                        (out.positions.len() - 1) as u32
                    });
                    poly.push(v);
                }
                corner += n;
                for i in 1..poly.len().saturating_sub(1) {
                    if left {
                        out.indices.extend_from_slice(&[poly[0], poly[i + 1], poly[i]]);
                    } else {
                        out.indices.extend_from_slice(&[poly[0], poly[i], poly[i + 1]]);
                    }
                }
            }
            if out.normals.len() != out.positions.len() {
                out.normals.clear();
            }
            out.color = if textured {
                look.color.unwrap_or([1.0, 1.0, 1.0])
            } else if let Some(c) = look.color {
                c
            } else if col_n > 0 {
                col_sum.map(|x| x / col_n as f32)
            } else {
                out.color
            };
            if textured {
                out.texture = look.texture;
            }
            out.hidden = hidden(&prim);
            out.transform(world);
            // Unique part names (instances repeat the same prim names).
            let c = names.entry(out.name.clone()).or_insert(0);
            *c += 1;
            if *c > 1 {
                out.name = format!("{} {}", out.name, c);
            }
            model.meshes.push(out);
        }
    }
    model.missing_textures = std::mem::take(&mut cx.cache.missing);
    Ok(model)
}
