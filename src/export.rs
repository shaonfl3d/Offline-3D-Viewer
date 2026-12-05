//! Export ("convert") a loaded model to common interchange formats that every big 3D package
//! opens: OBJ, FBX, GLB, STL and PLY.
//!
//! Normals are written only when the source file had them; otherwise the importing program
//! computes its own (that is what OBJ / FBX / glTF importers do anyway).

use crate::model::{Mesh, Texture};
use std::sync::Arc;
#[cfg(test)]
use crate::model::Model;
use glam::{Mat4, Vec3};
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Obj,
    Fbx,
    Glb,
    Stl,
    Ply,
}

pub const FORMATS: [Format; 5] = [Format::Obj, Format::Fbx, Format::Glb, Format::Stl, Format::Ply];

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Obj => "obj",
            Format::Fbx => "fbx",
            Format::Glb => "glb",
            Format::Stl => "stl",
            Format::Ply => "ply",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Format::Obj => "OBJ",
            Format::Fbx => "FBX",
            Format::Glb => "GLB (glTF)",
            Format::Stl => "STL",
            Format::Ply => "PLY",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Format::Obj => "Opens in 3ds Max, Maya, Cinema 4D, Blender, ZBrush. Parts + colours.",
            Format::Fbx => "Best for 3ds Max, Maya, Cinema 4D, Unity, Unreal. Parts + colours.",
            Format::Glb => "One compact file. Blender, web, Unity, Unreal, Windows 3D Viewer.",
            Format::Stl => "3D printing and slicers. One merged mesh, no colours.",
            Format::Ply => "Scanning and point tools (MeshLab). One merged mesh with vertex colours.",
        }
    }
}

/// Length unit of the numbers in the loaded model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Millimeter,
    Centimeter,
    Meter,
    Inch,
}

pub const UNITS: [Unit; 4] = [Unit::Millimeter, Unit::Centimeter, Unit::Meter, Unit::Inch];

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Unit::Millimeter => "Millimetres (mm)",
            Unit::Centimeter => "Centimetres (cm)",
            Unit::Meter => "Metres (m)",
            Unit::Inch => "Inches (in)",
        }
    }
    fn in_cm(self) -> f64 {
        match self {
            Unit::Millimeter => 0.1,
            Unit::Centimeter => 1.0,
            Unit::Meter => 100.0,
            Unit::Inch => 2.54,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// The loaded model stands with Z up (CAD files, or the viewer's "Z-up" switch).
    /// Each format gets its own convention: OBJ / FBX / GLB are written Y-up, STL / PLY Z-up,
    /// so the model stands upright after import everywhere.
    pub source_z_up: bool,
    /// Unit of the loaded model's numbers. FBX records it, GLB is converted to metres
    /// (glTF is always metres); OBJ, STL and PLY have no units and keep the numbers.
    pub unit: Unit,
    /// Extra uniform scale.
    pub scale: f32,
}

impl Default for Options {
    fn default() -> Self {
        Options { source_z_up: false, unit: Unit::Centimeter, scale: 1.0 }
    }
}

impl Format {
    /// Up axis the format's importers expect.
    fn z_up(self) -> bool {
        matches!(self, Format::Stl | Format::Ply)
    }
}

#[derive(Debug)]
pub struct Report {
    pub files: Vec<PathBuf>,
    pub meshes: usize,
    pub triangles: usize,
}

/// Applies the options to a copy of the meshes (positions, normals, winding).
fn prepare(meshes: &[Mesh], format: Format, opt: Options) -> Vec<Mesh> {
    let mut scale = opt.scale;
    if format == Format::Glb {
        scale *= (opt.unit.in_cm() / 100.0) as f32;
    }
    let mut m = Mat4::from_scale(Vec3::splat(scale));
    if opt.source_z_up && !format.z_up() {
        m = m * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2); // Z-up -> Y-up
    } else if !opt.source_z_up && format.z_up() {
        m = m * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2); // Y-up -> Z-up
    }
    meshes
        .iter()
        .filter(|x| x.is_valid())
        .map(|x| {
            let mut x = x.clone();
            if m != Mat4::IDENTITY {
                x.transform(m);
            }
            x
        })
        .collect()
}

fn has_normals(m: &Mesh) -> bool {
    !m.normals.is_empty() && m.normals.len() == m.positions.len()
}

/// A texture ready to be written: its file name (next to the exported model) and PNG bytes.
type TexOut = Option<(String, Vec<u8>)>;

fn has_uvs(m: &Mesh) -> bool {
    m.uvs.len() == m.positions.len() && !m.uvs.is_empty()
}

/// PNG-encodes the textures the meshes use, named `<model>_<texture>.png`.
fn encode_textures(meshes: &[Mesh], textures: &[Arc<Texture>], stem: &str) -> Vec<TexOut> {
    let mut out: Vec<TexOut> = vec![None; textures.len()];
    let mut taken = std::collections::HashSet::new();
    for m in meshes {
        let Some(i) = m.texture.filter(|_| has_uvs(m)) else { continue };
        if i >= textures.len() || out[i].is_some() {
            continue;
        }
        let t = &textures[i];
        let Some(img) = image::RgbaImage::from_raw(t.width, t.height, t.rgba.clone()) else { continue };
        let mut png = Vec::new();
        if img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).is_err() {
            continue;
        }
        let tex_stem = Path::new(&t.name).file_stem().and_then(|s| s.to_str()).unwrap_or("texture");
        let mut name = format!("{}_{}.png", clean_name(stem, "model"), clean_name(tex_stem, "texture"));
        let mut k = 1;
        while !taken.insert(name.clone()) {
            k += 1;
            name = format!("{}_{}_{k}.png", clean_name(stem, "model"), clean_name(tex_stem, "texture"));
        }
        out[i] = Some((name, png));
    }
    out
}

/// Writes `meshes` (already filtered to what should be exported) to `path` in `format`.
/// `textures` are the model's images that `Mesh::texture` points into.
pub fn export(meshes: &[Mesh], textures: &[Arc<Texture>], path: &Path, format: Format, opt: Options) -> Result<Report, String> {
    let mut meshes = prepare(meshes, format, opt);
    if meshes.is_empty() {
        return Err("There is nothing to export (all parts are hidden).".into());
    }
    // Drop dangling texture references.
    for m in &mut meshes {
        if m.texture.is_some_and(|i| i >= textures.len()) || !has_uvs(m) {
            m.texture = None;
        }
    }
    let triangles = meshes.iter().map(|m| m.triangle_count()).sum();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
    let texs = if matches!(format, Format::Obj | Format::Fbx | Format::Glb) { encode_textures(&meshes, textures, &stem) } else { vec![] };
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut files = vec![path.to_path_buf()];
    // OBJ and FBX reference image files next to the model (FBX also embeds them).
    if matches!(format, Format::Obj | Format::Fbx) {
        for (name, png) in texs.iter().flatten() {
            let p = dir.join(name);
            std::fs::write(&p, png).map_err(|e| format!("Could not write {}: {e}", p.display()))?;
            files.push(p);
        }
    }
    let res = match format {
        Format::Obj => {
            let mtl = path.with_extension("mtl");
            files.insert(1, mtl.clone());
            write_obj(&meshes, &texs, path, &mtl)
        }
        Format::Fbx => write_fbx(&meshes, &texs, path, opt.unit.in_cm()),
        Format::Glb => write_glb(&meshes, &texs, path),
        Format::Stl => write_stl(&meshes, path),
        Format::Ply => write_ply(&meshes, path),
    };
    res.map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    Ok(Report { files, meshes: meshes.len(), triangles })
}

/// Convenience: export the visible meshes of a model.
#[cfg(test)]
pub fn export_model(model: &Model, visible: &[bool], path: &Path, format: Format, opt: Options) -> Result<Report, String> {
    let meshes: Vec<Mesh> = model
        .meshes
        .iter()
        .enumerate()
        .filter(|(i, _)| visible.get(*i).copied().unwrap_or(true))
        .map(|(_, m)| m.clone())
        .collect();
    export(&meshes, &model.textures, path, format, opt)
}

fn create(path: &Path) -> std::io::Result<BufWriter<File>> {
    Ok(BufWriter::with_capacity(1 << 20, File::create(path)?))
}

/// Names safe for formats that split on whitespace.
fn clean_name(s: &str, fallback: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_whitespace() || c.is_control() { '_' } else { c })
        .collect();
    if t.is_empty() { fallback.to_string() } else { t }
}

/// Unique names (some formats and programs require them). `no_spaces` for OBJ.
fn unique_names(meshes: &[Mesh], prefix: &str, no_spaces: bool) -> Vec<String> {
    let mut seen = std::collections::HashMap::<String, usize>::new();
    meshes
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let fallback = format!("{prefix}_{i}");
            let base = if no_spaces {
                clean_name(&m.name, &fallback)
            } else if m.name.trim().is_empty() {
                fallback
            } else {
                m.name.trim().to_string()
            };
            let n = seen.entry(base.clone()).or_insert(0);
            *n += 1;
            if *n == 1 { base } else { format!("{base}_{}", *n - 1) }
        })
        .collect()
}

/// One material per distinct (name, colour, texture).
/// Opacity of each material (taken from the first part that uses it).
fn mat_opacity(meshes: &[Mesh], mat_of: &[usize], count: usize) -> Vec<f32> {
    let mut o = vec![1.0; count];
    for (m, &k) in meshes.iter().zip(mat_of).rev() {
        o[k] = m.opacity.clamp(0.0, 1.0);
    }
    o
}

fn materials(meshes: &[Mesh]) -> (Vec<(String, [f32; 3], Option<usize>)>, Vec<usize>) {
    let mut mats: Vec<(String, [f32; 3], Option<usize>)> = Vec::new();
    let mut of = Vec::with_capacity(meshes.len());
    for m in meshes {
        let name = clean_name(m.material.as_deref().unwrap_or(""), "Default");
        let idx = match mats.iter().position(|(n, c, t)| (n == &name || n.starts_with(&format!("{name}_"))) && *c == m.color && *t == m.texture) {
            Some(i) => i,
            None => {
                let mut n = name.clone();
                if mats.iter().any(|(x, _, _)| *x == n) {
                    n = format!("{name}_{}", mats.len());
                }
                mats.push((n, m.color, m.texture));
                mats.len() - 1
            }
        };
        of.push(idx);
    }
    (mats, of)
}

fn face_normal(m: &Mesh, t: &[u32]) -> Vec3 {
    let a = Vec3::from(m.positions[t[0] as usize]);
    let b = Vec3::from(m.positions[t[1] as usize]);
    let c = Vec3::from(m.positions[t[2] as usize]);
    (b - a).cross(c - a).normalize_or_zero()
}

// ---------------------------------------------------------------- OBJ

fn write_obj(meshes: &[Mesh], texs: &[TexOut], path: &Path, mtl_path: &Path) -> std::io::Result<()> {
    let names = unique_names(meshes, "part", true);
    let (mats_t, mat_of) = materials(meshes);
    let mats: Vec<(String, [f32; 3])> = mats_t.iter().map(|(n, c, _)| (n.clone(), *c)).collect();
    let mtl_name = mtl_path.file_name().and_then(|n| n.to_str()).unwrap_or("model.mtl");

    let mut w = create(mtl_path)?;
    writeln!(w, "# 3D Viewer export")?;
    let alpha = mat_opacity(meshes, &mat_of, mats_t.len());
    for (k, (n, c, t)) in mats_t.iter().enumerate() {
        let d = alpha[k];
        let illum = if d < 1.0 { 4 } else { 2 };
        writeln!(w, "\nnewmtl {n}\nKa 0 0 0\nKd {:.6} {:.6} {:.6}\nKs 0.1 0.1 0.1\nNs 50\nd {d:.4}\nillum {illum}", c[0], c[1], c[2])?;
        if let Some((file, _)) = t.and_then(|i| texs.get(i)).and_then(|x| x.as_ref()) {
            writeln!(w, "map_Kd {file}")?;
        }
    }
    w.flush()?;

    let mut w = create(path)?;
    writeln!(w, "# 3D Viewer export\nmtllib {mtl_name}")?;
    let (mut vbase, mut nbase, mut tbase) = (1u64, 1u64, 1u64);
    for (i, m) in meshes.iter().enumerate() {
        writeln!(w, "o {}", names[i])?;
        for p in &m.positions {
            writeln!(w, "v {} {} {}", p[0], p[1], p[2])?;
        }
        let uv = has_uvs(m);
        if uv {
            for t in &m.uvs {
                writeln!(w, "vt {:.6} {:.6}", t[0], 1.0 - t[1])?;
            }
        }
        let normals = has_normals(m);
        if normals {
            for n in &m.normals {
                writeln!(w, "vn {:.6} {:.6} {:.6}", n[0], n[1], n[2])?;
            }
        }
        writeln!(w, "usemtl {}", mats[mat_of[i]].0)?;
        for t in m.indices.chunks_exact(3) {
            let (a, b, c) = (t[0] as u64 + vbase, t[1] as u64 + vbase, t[2] as u64 + vbase);
            let (ta, tb, tc) = (t[0] as u64 + tbase, t[1] as u64 + tbase, t[2] as u64 + tbase);
            let (na, nb, nc) = (t[0] as u64 + nbase, t[1] as u64 + nbase, t[2] as u64 + nbase);
            match (uv, normals) {
                (true, true) => writeln!(w, "f {a}/{ta}/{na} {b}/{tb}/{nb} {c}/{tc}/{nc}")?,
                (true, false) => writeln!(w, "f {a}/{ta} {b}/{tb} {c}/{tc}")?,
                (false, true) => writeln!(w, "f {a}//{na} {b}//{nb} {c}//{nc}")?,
                (false, false) => writeln!(w, "f {a} {b} {c}")?,
            }
        }
        if uv {
            tbase += m.uvs.len() as u64;
        }
        vbase += m.positions.len() as u64;
        if normals {
            nbase += m.normals.len() as u64;
        }
    }
    w.flush()
}

// ---------------------------------------------------------------- STL (binary)

fn write_stl(meshes: &[Mesh], path: &Path) -> std::io::Result<()> {
    let count: usize = meshes.iter().map(|m| m.triangle_count()).sum();
    let mut w = create(path)?;
    let mut header = [0u8; 80];
    let label = b"3D Viewer export (binary STL)";
    header[..label.len()].copy_from_slice(label);
    w.write_all(&header)?;
    w.write_all(&(count as u32).to_le_bytes())?;
    for m in meshes {
        for t in m.indices.chunks_exact(3) {
            for c in face_normal(m, t).to_array() {
                w.write_all(&c.to_le_bytes())?;
            }
            for &i in t {
                for c in m.positions[i as usize] {
                    w.write_all(&c.to_le_bytes())?;
                }
            }
            w.write_all(&[0, 0])?;
        }
    }
    w.flush()
}

// ---------------------------------------------------------------- PLY (binary)

fn write_ply(meshes: &[Mesh], path: &Path) -> std::io::Result<()> {
    let nv: usize = meshes.iter().map(|m| m.positions.len()).sum();
    let nf: usize = meshes.iter().map(|m| m.triangle_count()).sum();
    let normals = meshes.iter().all(has_normals);
    let mut w = create(path)?;
    write!(w, "ply\nformat binary_little_endian 1.0\ncomment 3D Viewer export\nelement vertex {nv}\nproperty float x\nproperty float y\nproperty float z\n")?;
    if normals {
        write!(w, "property float nx\nproperty float ny\nproperty float nz\n")?;
    }
    write!(w, "property uchar red\nproperty uchar green\nproperty uchar blue\nelement face {nf}\nproperty list uchar int vertex_indices\nend_header\n")?;
    for m in meshes {
        let rgb = m.color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        for (i, p) in m.positions.iter().enumerate() {
            for c in p {
                w.write_all(&c.to_le_bytes())?;
            }
            if normals {
                for c in m.normals[i] {
                    w.write_all(&c.to_le_bytes())?;
                }
            }
            w.write_all(&rgb)?;
        }
    }
    let mut base = 0i32;
    for m in meshes {
        for t in m.indices.chunks_exact(3) {
            w.write_all(&[3u8])?;
            for &i in t {
                w.write_all(&(base + i as i32).to_le_bytes())?;
            }
        }
        base += m.positions.len() as i32;
    }
    w.flush()
}

// ---------------------------------------------------------------- GLB (glTF 2.0 binary)

fn write_glb(meshes: &[Mesh], texs: &[TexOut], path: &Path) -> std::io::Result<()> {
    use serde_json::{json, Value};
    let names = unique_names(meshes, "part", false);
    let (mats, mat_of) = materials(meshes);

    let mut bin: Vec<u8> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut gl_meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();

    let mut push_view = |bin: &mut Vec<u8>, data: &[u8], target: u32| -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(data);
        views.push(json!({"buffer": 0, "byteOffset": off, "byteLength": data.len(), "target": target}));
        views.len() - 1
    };

    for (i, m) in meshes.iter().enumerate() {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        let mut pos = Vec::with_capacity(m.positions.len() * 12);
        for p in &m.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
                pos.extend_from_slice(&p[k].to_le_bytes());
            }
        }
        let pv = push_view(&mut bin, &pos, 34962);
        accessors.push(json!({"bufferView": pv, "componentType": 5126, "count": m.positions.len(),
                              "type": "VEC3", "min": lo, "max": hi}));
        let pa = accessors.len() - 1;
        let mut attrs = json!({"POSITION": pa});
        if has_normals(m) {
            let mut nb = Vec::with_capacity(m.normals.len() * 12);
            for n in &m.normals {
                let v = Vec3::from(*n).normalize_or_zero();
                let v = if v == Vec3::ZERO { Vec3::Y } else { v };
                for c in v.to_array() {
                    nb.extend_from_slice(&c.to_le_bytes());
                }
            }
            let nv = push_view(&mut bin, &nb, 34962);
            accessors.push(json!({"bufferView": nv, "componentType": 5126, "count": m.normals.len(), "type": "VEC3"}));
            attrs["NORMAL"] = json!(accessors.len() - 1);
        }
        if m.texture.is_some() && has_uvs(m) {
            let mut tb = Vec::with_capacity(m.uvs.len() * 8);
            for t in &m.uvs {
                tb.extend_from_slice(&t[0].to_le_bytes());
                tb.extend_from_slice(&t[1].to_le_bytes());
            }
            let tv = push_view(&mut bin, &tb, 34962);
            accessors.push(json!({"bufferView": tv, "componentType": 5126, "count": m.uvs.len(), "type": "VEC2"}));
            attrs["TEXCOORD_0"] = json!(accessors.len() - 1);
        }
        let mut ib = Vec::with_capacity(m.indices.len() * 4);
        for &x in &m.indices {
            ib.extend_from_slice(&x.to_le_bytes());
        }
        let iv = push_view(&mut bin, &ib, 34963);
        accessors.push(json!({"bufferView": iv, "componentType": 5125, "count": m.indices.len(), "type": "SCALAR"}));
        let ia = accessors.len() - 1;
        gl_meshes.push(json!({"name": names[i], "primitives": [{"attributes": attrs, "indices": ia, "material": mat_of[i], "mode": 4}]}));
        nodes.push(json!({"name": names[i], "mesh": i}));
    }
    // Images: one per texture used, embedded as PNG buffer views.
    let mut images: Vec<Value> = Vec::new();
    let mut gl_tex: Vec<Value> = Vec::new();
    let mut tex_index: Vec<Option<usize>> = vec![None; texs.len()];
    for (i, t) in texs.iter().enumerate() {
        let Some((name, png)) = t else { continue };
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(png);
        views.push(json!({"buffer": 0, "byteOffset": off, "byteLength": png.len()}));
        images.push(json!({"name": name, "mimeType": "image/png", "bufferView": views.len() - 1}));
        gl_tex.push(json!({"sampler": 0, "source": images.len() - 1}));
        tex_index[i] = Some(gl_tex.len() - 1);
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let alpha = mat_opacity(meshes, &mat_of, mats.len());
    let materials: Vec<Value> = mats
        .iter()
        .enumerate()
        .map(|(k, (n, c, t))| {
            let a = alpha[k];
            let mut pbr = json!({"baseColorFactor": [c[0], c[1], c[2], a], "metallicFactor": 0.0, "roughnessFactor": 0.6});
            if let Some(ti) = t.and_then(|i| tex_index.get(i).copied().flatten()) {
                pbr["baseColorTexture"] = json!({"index": ti});
            }
            let mut m = json!({"name": n, "doubleSided": true, "pbrMetallicRoughness": pbr});
            if a < 1.0 {
                m["alphaMode"] = json!("BLEND");
            }
            m
        })
        .collect();
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "3D Viewer by Azizul Haque Shaon"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": gl_meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}],
    });
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(gl_tex);
        doc["samplers"] = json!([{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}]);
    }
    let mut js = serde_json::to_vec(&doc).map_err(std::io::Error::other)?;
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut w = create(path)?;
    w.write_all(b"glTF")?;
    w.write_all(&2u32.to_le_bytes())?;
    w.write_all(&(total as u32).to_le_bytes())?;
    w.write_all(&(js.len() as u32).to_le_bytes())?;
    w.write_all(b"JSON")?;
    w.write_all(&js)?;
    w.write_all(&(bin.len() as u32).to_le_bytes())?;
    w.write_all(b"BIN\0")?;
    w.write_all(&bin)?;
    w.flush()
}

// ---------------------------------------------------------------- FBX (binary 7.4)

/// A minimal FBX node tree, written in the binary layout used by FBX 7.4 (32-bit offsets).
mod fbx {
    use std::io::Write;

    pub enum P {
        Bool(bool),
        I32(i32),
        I64(i64),
        F64(f64),
        Str(String),
        Raw(Vec<u8>),
        ArrF64(Vec<f64>),
        ArrI32(Vec<i32>),
    }

    pub struct Node {
        pub name: &'static str,
        pub props: Vec<P>,
        pub children: Vec<Node>,
    }

    pub fn n(name: &'static str, props: Vec<P>) -> Node {
        Node { name, props, children: Vec::new() }
    }
    pub fn nc(name: &'static str, props: Vec<P>, children: Vec<Node>) -> Node {
        Node { name, props, children }
    }
    pub fn s(v: &str) -> P {
        P::Str(v.to_string())
    }

    /// `P: "Name", "type", "type2", "flags", values...` entry of a Properties70 block.
    pub fn prop(name: &str, ty: &str, ty2: &str, flags: &str, values: Vec<P>) -> Node {
        let mut p = vec![s(name), s(ty), s(ty2), s(flags)];
        p.extend(values);
        n("P", p)
    }

    fn prop_bytes(p: &P, out: &mut Vec<u8>) {
        fn arr<T: Copy>(out: &mut Vec<u8>, code: u8, v: &[T], to: impl Fn(T) -> Vec<u8>, size: usize) {
            out.push(code);
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // not compressed
            out.extend_from_slice(&((v.len() * size) as u32).to_le_bytes());
            for &x in v {
                out.extend_from_slice(&to(x));
            }
        }
        match p {
            P::Bool(v) => {
                out.push(b'C');
                out.push(*v as u8);
            }
            P::I32(v) => {
                out.push(b'I');
                out.extend_from_slice(&v.to_le_bytes());
            }
            P::I64(v) => {
                out.push(b'L');
                out.extend_from_slice(&v.to_le_bytes());
            }
            P::F64(v) => {
                out.push(b'D');
                out.extend_from_slice(&v.to_le_bytes());
            }
            P::Str(v) => {
                out.push(b'S');
                out.extend_from_slice(&(v.len() as u32).to_le_bytes());
                out.extend_from_slice(v.as_bytes());
            }
            P::Raw(v) => {
                out.push(b'R');
                out.extend_from_slice(&(v.len() as u32).to_le_bytes());
                out.extend_from_slice(v);
            }
            P::ArrF64(v) => arr(out, b'd', v, |x| x.to_le_bytes().to_vec(), 8),
            P::ArrI32(v) => arr(out, b'i', v, |x| x.to_le_bytes().to_vec(), 4),
        }
    }

    const SENTINEL: [u8; 13] = [0; 13];

    fn write_node(node: &Node, buf: &mut Vec<u8>) {
        let start = buf.len();
        let mut props = Vec::new();
        for p in &node.props {
            prop_bytes(p, &mut props);
        }
        buf.extend_from_slice(&0u32.to_le_bytes()); // end offset, patched below
        buf.extend_from_slice(&(node.props.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(props.len() as u32).to_le_bytes());
        buf.push(node.name.len() as u8);
        buf.extend_from_slice(node.name.as_bytes());
        buf.extend_from_slice(&props);
        if !node.children.is_empty() || node.props.is_empty() {
            for c in &node.children {
                write_node(c, buf);
            }
            buf.extend_from_slice(&SENTINEL);
        }
        let end = buf.len() as u32;
        buf[start..start + 4].copy_from_slice(&end.to_le_bytes());
    }

    pub const FILE_ID: [u8; 16] = [0x28, 0xb3, 0x2a, 0xeb, 0xb6, 0x24, 0xcc, 0xc2, 0xbf, 0xc8, 0xb0, 0x2a, 0xa9, 0x2b, 0xfc, 0xf1];
    pub const CREATION_TIME: &str = "1970-01-01 10:00:00:000";
    const FOOT_ID: [u8; 16] = [0xfa, 0xbc, 0xab, 0x09, 0xd0, 0xc8, 0xd4, 0x66, 0xb1, 0x76, 0xfb, 0x83, 0x1c, 0xf7, 0x26, 0x7e];
    const FOOT_MAGIC: [u8; 16] = [0xf8, 0x5a, 0x8c, 0x6a, 0xde, 0xf5, 0xd9, 0x7e, 0xec, 0xe9, 0x0c, 0xe3, 0x75, 0x8f, 0x29, 0x0b];

    pub fn write_file(root: &[Node], w: &mut impl Write) -> std::io::Result<()> {
        let mut buf: Vec<u8> = Vec::with_capacity(1 << 20);
        buf.extend_from_slice(b"Kaydara FBX Binary  \x00\x1a\x00");
        buf.extend_from_slice(&7400u32.to_le_bytes());
        for nd in root {
            write_node(nd, &mut buf);
        }
        buf.extend_from_slice(&SENTINEL);
        // Footer, laid out the way Autodesk's own files are.
        buf.extend_from_slice(&FOOT_ID);
        buf.extend_from_slice(&[0u8; 4]);
        let ofs = buf.len() & 0x0f;
        let pad = if ofs == 0 { 16 } else { 16 - ofs };
        buf.extend(std::iter::repeat(0u8).take(pad));
        buf.extend_from_slice(&7400u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 120]);
        buf.extend_from_slice(&FOOT_MAGIC);
        w.write_all(&buf)
    }
}

fn write_fbx(meshes: &[Mesh], texs: &[TexOut], path: &Path, unit_cm: f64) -> std::io::Result<()> {
    use fbx::{n, nc, prop, s, P};
    let names = unique_names(meshes, "part", false);
    let (mats, mat_of) = materials(meshes);
    let tex_id = |i: usize| 20_000_000 + i as i64 * 2;
    let video_id = |i: usize| 20_000_001 + i as i64 * 2;

    // Object ids: any unique positive 64-bit numbers.
    let geom_id = |i: usize| 1_000_000 + i as i64 * 3;
    let model_id = |i: usize| 1_000_001 + i as i64 * 3;
    let mat_id = |i: usize| 9_000_000 + i as i64;

    let mut objects = Vec::new();
    let mut connections = Vec::new();
    for (i, m) in meshes.iter().enumerate() {
        let verts: Vec<f64> = m.positions.iter().flat_map(|p| p.iter().map(|&c| c as f64)).collect();
        let mut poly: Vec<i32> = Vec::with_capacity(m.indices.len());
        for t in m.indices.chunks_exact(3) {
            poly.push(t[0] as i32);
            poly.push(t[1] as i32);
            poly.push(!(t[2] as i32)); // last vertex of a polygon is stored as -(index + 1)
        }
        let mut geom = vec![
            n("Vertices", vec![P::ArrF64(verts)]),
            n("PolygonVertexIndex", vec![P::ArrI32(poly)]),
            n("GeometryVersion", vec![P::I32(124)]),
        ];
        let mut layer = vec![n("Version", vec![P::I32(100)])];
        if has_normals(m) {
            let normals: Vec<f64> = m
                .indices
                .iter()
                .flat_map(|&i| m.normals[i as usize].iter().map(|&c| c as f64).collect::<Vec<_>>())
                .collect();
            geom.push(nc(
                "LayerElementNormal",
                vec![P::I32(0)],
                vec![
                    n("Version", vec![P::I32(101)]),
                    n("Name", vec![s("")]),
                    n("MappingInformationType", vec![s("ByPolygonVertex")]),
                    n("ReferenceInformationType", vec![s("Direct")]),
                    n("Normals", vec![P::ArrF64(normals)]),
                ],
            ));
            layer.push(nc("LayerElement", vec![], vec![n("Type", vec![s("LayerElementNormal")]), n("TypedIndex", vec![P::I32(0)])]));
        }
        geom.push(nc(
            "LayerElementMaterial",
            vec![P::I32(0)],
            vec![
                n("Version", vec![P::I32(101)]),
                n("Name", vec![s("")]),
                n("MappingInformationType", vec![s("AllSame")]),
                n("ReferenceInformationType", vec![s("IndexToDirect")]),
                n("Materials", vec![P::ArrI32(vec![0])]),
            ],
        ));
        layer.push(nc("LayerElement", vec![], vec![n("Type", vec![s("LayerElementMaterial")]), n("TypedIndex", vec![P::I32(0)])]));
        if has_uvs(m) {
            let uv: Vec<f64> = m.uvs.iter().flat_map(|t| [t[0] as f64, 1.0 - t[1] as f64]).collect();
            let idx: Vec<i32> = m.indices.iter().map(|&i| i as i32).collect();
            geom.push(nc(
                "LayerElementUV",
                vec![P::I32(0)],
                vec![
                    n("Version", vec![P::I32(101)]),
                    n("Name", vec![s("UVMap")]),
                    n("MappingInformationType", vec![s("ByPolygonVertex")]),
                    n("ReferenceInformationType", vec![s("IndexToDirect")]),
                    n("UV", vec![P::ArrF64(uv)]),
                    n("UVIndex", vec![P::ArrI32(idx)]),
                ],
            ));
            layer.push(nc("LayerElement", vec![], vec![n("Type", vec![s("LayerElementUV")]), n("TypedIndex", vec![P::I32(0)])]));
        }
        geom.push(nc("Layer", vec![P::I32(0)], layer));

        objects.push(nc(
            "Geometry",
            vec![P::I64(geom_id(i)), s(&format!("{}\u{0}\u{1}Geometry", names[i].replace(['\0', '\u{1}'], "_"))), s("Mesh")],
            geom,
        ));
        objects.push(nc(
            "Model",
            vec![P::I64(model_id(i)), s(&format!("{}\u{0}\u{1}Model", names[i].replace(['\0', '\u{1}'], "_"))), s("Mesh")],
            vec![
                n("Version", vec![P::I32(232)]),
                nc("Properties70", vec![], vec![prop("DefaultAttributeIndex", "int", "Integer", "", vec![P::I32(0)])]),
                n("Shading", vec![P::Bool(true)]),
                n("Culling", vec![s("CullingOff")]),
            ],
        ));
        connections.push(n("C", vec![s("OO"), P::I64(model_id(i)), P::I64(0)]));
        connections.push(n("C", vec![s("OO"), P::I64(geom_id(i)), P::I64(model_id(i))]));
        connections.push(n("C", vec![s("OO"), P::I64(mat_id(mat_of[i])), P::I64(model_id(i))]));
    }
    let mut n_tex = 0;
    for (i, t) in texs.iter().enumerate() {
        let Some((file, png)) = t else { continue };
        n_tex += 1;
        let stem = Path::new(file).file_stem().and_then(|x| x.to_str()).unwrap_or("texture").to_string();
        objects.push(nc(
            "Video",
            vec![P::I64(video_id(i)), s(&format!("{stem}\u{0}\u{1}Video")), s("Clip")],
            vec![
                n("Type", vec![s("Clip")]),
                nc("Properties70", vec![], vec![prop("Path", "KString", "XRefUrl", "", vec![s(file)])]),
                n("UseMipMap", vec![P::I32(0)]),
                n("Filename", vec![s(file)]),
                n("RelativeFilename", vec![s(file)]),
                n("Content", vec![P::Raw(png.clone())]),
            ],
        ));
        objects.push(nc(
            "Texture",
            vec![P::I64(tex_id(i)), s(&format!("{stem}\u{0}\u{1}Texture")), s("")],
            vec![
                n("Type", vec![s("TextureVideoClip")]),
                n("Version", vec![P::I32(202)]),
                n("TextureName", vec![s(&format!("{stem}\u{0}\u{1}Texture"))]),
                nc("Properties70", vec![], vec![prop("UseMaterial", "bool", "", "", vec![P::I32(1)])]),
                n("Media", vec![s(&format!("{stem}\u{0}\u{1}Video"))]),
                n("FileName", vec![s(file)]),
                n("RelativeFilename", vec![s(file)]),
                n("ModelUVTranslation", vec![P::F64(0.0), P::F64(0.0)]),
                n("ModelUVScaling", vec![P::F64(1.0), P::F64(1.0)]),
                n("Texture_Alpha_Source", vec![s("None")]),
                n("Cropping", vec![P::I32(0), P::I32(0), P::I32(0), P::I32(0)]),
            ],
        ));
        connections.push(n("C", vec![s("OO"), P::I64(video_id(i)), P::I64(tex_id(i))]));
    }
    for (k, (_, _, t)) in mats.iter().enumerate() {
        if let Some(i) = t.filter(|&i| texs.get(i).is_some_and(|x| x.is_some())) {
            connections.push(n("C", vec![s("OP"), P::I64(tex_id(i)), P::I64(mat_id(k)), s("DiffuseColor")]));
        }
    }
    let alpha = mat_opacity(meshes, &mat_of, mats.len());
    for (k, (name, c, _)) in mats.iter().enumerate() {
        let col = || vec![P::F64(c[0] as f64), P::F64(c[1] as f64), P::F64(c[2] as f64)];
        let a = alpha[k] as f64;
        objects.push(nc(
            "Material",
            vec![P::I64(mat_id(k)), s(&format!("{name}\u{0}\u{1}Material")), s("")],
            vec![
                n("Version", vec![P::I32(102)]),
                n("ShadingModel", vec![s("phong")]),
                n("MultiLayer", vec![P::I32(0)]),
                nc(
                    "Properties70",
                    vec![],
                    vec![
                        prop("DiffuseColor", "Color", "", "A", col()),
                        prop("DiffuseFactor", "Number", "", "A", vec![P::F64(1.0)]),
                        prop("SpecularColor", "Color", "", "A", vec![P::F64(0.1), P::F64(0.1), P::F64(0.1)]),
                        prop("Shininess", "Number", "", "A", vec![P::F64(20.0)]),
                        prop("Diffuse", "Vector3D", "Vector", "", col()),
                        prop("TransparentColor", "Color", "", "A", vec![P::F64(1.0), P::F64(1.0), P::F64(1.0)]),
                        prop("TransparencyFactor", "Number", "", "A", vec![P::F64(1.0 - a)]),
                        prop("Opacity", "Number", "", "A", vec![P::F64(a)]),
                    ],
                ),
            ],
        ));
    }

    let int = |name: &str, v: i32| prop(name, "int", "Integer", "", vec![P::I32(v)]);
    let dbl = |name: &str, v: f64| prop(name, "double", "Number", "", vec![P::F64(v)]);
    let root = vec![
        nc(
            "FBXHeaderExtension",
            vec![],
            vec![
                n("FBXHeaderVersion", vec![P::I32(1003)]),
                n("FBXVersion", vec![P::I32(7400)]),
                n("EncryptionType", vec![P::I32(0)]),
                nc(
                    "CreationTimeStamp",
                    vec![],
                    vec![
                        n("Version", vec![P::I32(1000)]),
                        n("Year", vec![P::I32(1970)]),
                        n("Month", vec![P::I32(1)]),
                        n("Day", vec![P::I32(1)]),
                        n("Hour", vec![P::I32(10)]),
                        n("Minute", vec![P::I32(0)]),
                        n("Second", vec![P::I32(0)]),
                        n("Millisecond", vec![P::I32(0)]),
                    ],
                ),
                n("Creator", vec![s("3D Viewer by Azizul Haque Shaon")]),
            ],
        ),
        n("FileId", vec![P::Raw(fbx::FILE_ID.to_vec())]),
        n("CreationTime", vec![s(fbx::CREATION_TIME)]),
        n("Creator", vec![s("3D Viewer by Azizul Haque Shaon")]),
        nc(
            "GlobalSettings",
            vec![],
            vec![
                n("Version", vec![P::I32(1000)]),
                nc(
                    "Properties70",
                    vec![],
                    vec![
                        int("UpAxis", 1),
                        int("UpAxisSign", 1),
                        int("FrontAxis", 2),
                        int("FrontAxisSign", 1),
                        int("CoordAxis", 0),
                        int("CoordAxisSign", 1),
                        int("OriginalUpAxis", 1),
                        int("OriginalUpAxisSign", 1),
                        dbl("UnitScaleFactor", unit_cm),
                        dbl("OriginalUnitScaleFactor", unit_cm),
                    ],
                ),
            ],
        ),
        nc(
            "Documents",
            vec![],
            vec![
                n("Count", vec![P::I32(1)]),
                nc(
                    "Document",
                    vec![P::I64(1), s(""), s("Scene")],
                    vec![
                        nc("Properties70", vec![], vec![]),
                        n("RootNode", vec![P::I64(0)]),
                    ],
                ),
            ],
        ),
        n("References", vec![]),
        nc(
            "Definitions",
            vec![],
            vec![
                n("Version", vec![P::I32(100)]),
                n("Count", vec![P::I32((1 + meshes.len() * 2 + mats.len() + n_tex * 2) as i32)]),
                nc("ObjectType", vec![s("GlobalSettings")], vec![n("Count", vec![P::I32(1)])]),
                nc("ObjectType", vec![s("Model")], vec![n("Count", vec![P::I32(meshes.len() as i32)])]),
                nc("ObjectType", vec![s("Geometry")], vec![n("Count", vec![P::I32(meshes.len() as i32)])]),
                nc("ObjectType", vec![s("Material")], vec![n("Count", vec![P::I32(mats.len() as i32)])]),
                nc("ObjectType", vec![s("Texture")], vec![n("Count", vec![P::I32(n_tex as i32)])]),
                nc("ObjectType", vec![s("Video")], vec![n("Count", vec![P::I32(n_tex as i32)])]),
            ],
        ),
        nc("Objects", vec![], objects),
        nc("Connections", vec![], connections),
        nc("Takes", vec![], vec![n("Current", vec![s("")])]),
    ];
    let mut w = create(path)?;
    fbx::write_file(&root, &mut w)?;
    w.flush()
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::loaders;

    /// Two parts (a unit cube with normals and a moved cube without) with different colours.
    fn sample() -> Vec<Mesh> {
        let v: [[f32; 3]; 8] = [
            [0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.],
            [0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.],
        ];
        let quads: [[u32; 4]; 6] = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [3, 7, 6, 2], [0, 4, 7, 3], [1, 2, 6, 5]];
        let idx: Vec<u32> = quads.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]).collect();
        let mut a = Mesh::new("Box part");
        a.positions = v.to_vec();
        a.indices = idx.clone();
        a.normals = v.iter().map(|p| (Vec3::from(*p) - Vec3::splat(0.5)).normalize().to_array()).collect();
        a.color = [0.8, 0.1, 0.1];
        a.material = Some("Red paint".into());
        let mut b = Mesh::new("Lid");
        b.positions = v.iter().map(|p| [p[0] + 3.0, p[1], p[2]]).collect();
        b.indices = idx;
        b.color = [0.1, 0.3, 0.9];
        b.material = Some("Blue".into());
        vec![a, b]
    }

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("viewer3d_export_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn roundtrip(f: Format, parts: usize) -> crate::model::Model {
        let path = dir().join(format!("out.{}", f.ext()));
        // Metres: the one unit in which GLB keeps the numbers unchanged.
        let opt = Options { unit: Unit::Meter, ..Options::default() };
        let rep = export(&sample(), &[], &path, f, opt).unwrap();
        assert_eq!(rep.triangles, 24);
        let m = loaders::load(&path).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        let s = m.stats();
        assert_eq!(s.triangles, 24, "{f:?} triangles");
        assert!((s.volume.abs() - 2.0).abs() < 1e-4, "{f:?} volume {}", s.volume);
        assert!((s.surface - 12.0).abs() < 1e-4, "{f:?} surface {}", s.surface);
        assert!((s.size[0] - 4.0).abs() < 1e-5, "{f:?} size {:?}", s.size);
        assert_eq!(m.meshes.len(), parts, "{f:?} parts");
        m
    }

    #[test]
    fn obj_keeps_parts_and_colours() {
        let m = roundtrip(Format::Obj, 2);
        assert!(m.meshes.iter().any(|x| (x.color[2] - 0.9).abs() < 1e-3), "OBJ colour from .mtl");
    }

    #[test]
    fn glb_keeps_parts_and_colours() {
        let m = roundtrip(Format::Glb, 2);
        assert_eq!(m.meshes[0].name, "Box part");
        assert!((m.meshes[0].color[0] - 0.8).abs() < 1e-3);
    }

    #[test]
    fn fbx_keeps_parts() {
        let m = roundtrip(Format::Fbx, 2);
        assert!(m.meshes.iter().any(|x| x.name == "Lid"), "{:?}", m.meshes.iter().map(|x| &x.name).collect::<Vec<_>>());
    }

    #[test]
    fn stl_and_ply_merge_into_one_mesh() {
        roundtrip(Format::Stl, 1);
        roundtrip(Format::Ply, 1);
    }

    #[test]
    fn scale_and_y_up() {
        let path = dir().join("scaled.stl");
        let opt = Options { source_z_up: true, unit: Unit::Millimeter, scale: 10.0 };
        // STL is Z-up itself: a Z-up model is only scaled.
        export(&sample(), &[], &path, Format::Stl, opt).unwrap();
        let s = loaders::load(&path).unwrap().stats();
        assert!((s.size[0] - 40.0).abs() < 1e-3 && (s.size[2] - 10.0).abs() < 1e-3, "{:?}", s.size);
        // OBJ is Y-up: the same model is turned upright.
        let path = dir().join("scaled.obj");
        export(&sample(), &[], &path, Format::Obj, opt).unwrap();
        let s = loaders::load(&path).unwrap().stats();
        // Z-up -> Y-up (the viewer's own rotation): Z 0..1 becomes Y 0..10, Y 0..1 becomes Z -10..0.
        assert!((s.size[0] - 40.0).abs() < 1e-3 && (s.size[1] - 10.0).abs() < 1e-3, "{:?}", s.size);
        assert!((s.volume.abs() - 2000.0).abs() < 1e-2, "{}", s.volume);
        let (min, max) = s.bounds.unwrap();
        assert!(min.y.abs() < 1e-3 && (max.y - 10.0).abs() < 1e-3 && (min.z + 10.0).abs() < 1e-3, "{min:?} {max:?}");
    }

    #[test]
    fn glb_is_written_in_metres() {
        let path = dir().join("mm.glb");
        let opt = Options { source_z_up: false, unit: Unit::Millimeter, scale: 1.0 };
        export(&sample(), &[], &path, Format::Glb, opt).unwrap();
        let s = loaders::load(&path).unwrap().stats();
        assert!((s.size[0] - 0.004).abs() < 1e-6, "{:?}", s.size);
    }

    #[test]
    fn nothing_to_export_is_an_error() {
        assert!(export(&[], &[], &dir().join("x.obj"), Format::Obj, Options::default()).is_err());
    }

    /// Writes real conversions for checking in other programs:
    /// `VIEWER3D_EXPORT_DIR=/some/dir cargo test --features cad -- --ignored write_samples`
    #[test]
    #[ignore]
    fn write_samples() {
        let out = PathBuf::from(std::env::var("VIEWER3D_EXPORT_DIR").expect("set VIEWER3D_EXPORT_DIR"));
        std::fs::create_dir_all(&out).unwrap();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("cad-sys/tests/data/assembly.step");
        let model = loaders::load(&src).unwrap();
        let visible = vec![true; model.meshes.len()];
        for f in FORMATS {
            let opt = Options { source_z_up: true, unit: Unit::Millimeter, scale: 1.0 };
            let r = export_model(&model, &visible, &out.join(format!("assembly.{}", f.ext())), f, opt).unwrap();
            println!("{:?}: {} parts, {} triangles", f, r.meshes, r.triangles);
        }
        for f in [Format::Fbx, Format::Obj, Format::Glb] {
            export(&sample(), &[], &out.join(format!("colours.{}", f.ext())), f, Options::default()).unwrap();
        }
        let s = model.stats();
        println!("source: {} parts, {} triangles, size {:?}", model.meshes.len(), s.triangles, s.size);
    }
}
