//! FBX (binary 7.x and ASCII) via the pure-Rust `fbxcel-dom` crate.
//!
//! Reads geometry with its node transforms (translation / rotation / scaling, pre/post rotation and
//! geometric offsets), normals, UVs, per-polygon materials (one part per material), material
//! colours and diffuse textures (embedded in the file, or found next to it).

use super::texture::TextureCache;
use crate::model::{Mesh, Model};
use fbxcel_dom::any::AnyDocument;
use fbxcel_dom::fbxcel::low::v7400::AttributeValue;
use fbxcel_dom::fbxcel::tree::v7400::NodeHandle;
use fbxcel_dom::v7400::object::{geometry::TypedGeometryHandle, model::TypedModelHandle, ObjectHandle, TypedObjectHandle};
use glam::{Mat4, Quat, Vec3};
use std::{collections::HashMap, fs::File, io::BufReader, path::Path};

fn num(v: &AttributeValue) -> Option<f64> {
    Some(match v {
        AttributeValue::I16(x) => *x as f64,
        AttributeValue::I32(x) => *x as f64,
        AttributeValue::I64(x) => *x as f64,
        AttributeValue::F32(x) => *x as f64,
        AttributeValue::F64(x) => *x,
        _ => return None,
    })
}

fn arr_f64(v: &AttributeValue) -> Option<Vec<f64>> {
    match v {
        AttributeValue::ArrF64(a) => Some(a.clone()),
        AttributeValue::ArrF32(a) => Some(a.iter().map(|&x| x as f64).collect()),
        _ => None,
    }
}

fn arr_i32(v: &AttributeValue) -> Option<Vec<i32>> {
    match v {
        AttributeValue::ArrI32(a) => Some(a.clone()),
        AttributeValue::ArrI64(a) => Some(a.iter().map(|&x| x as i32).collect()),
        _ => None,
    }
}

fn string(v: &AttributeValue) -> Option<&str> {
    match v {
        AttributeValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

fn child_attr<'a>(node: &NodeHandle<'a>, name: &str) -> Option<&'a AttributeValue> {
    node.children_by_name(name).next()?.attributes().first()
}

/// Values of a `P: "Name", ...` entry in the object's `Properties70`.
fn prop_values<'a>(node: &NodeHandle<'a>, name: &str) -> Option<&'a [AttributeValue]> {
    let props = node.children_by_name("Properties70").next()?;
    for p in props.children_by_name("P") {
        let a = p.attributes();
        if a.first().and_then(string) == Some(name) {
            return Some(a.get(4..).unwrap_or(&[]));
        }
    }
    None
}

fn prop_vec3(node: &NodeHandle, name: &str) -> Option<Vec3> {
    let v = prop_values(node, name)?;
    Some(Vec3::new(num(v.first()?)? as f32, num(v.get(1)?)? as f32, num(v.get(2)?)? as f32))
}

fn prop_num(node: &NodeHandle, name: &str) -> Option<f64> {
    num(prop_values(node, name)?.first()?)
}

/// FBX Euler rotation (degrees) for the given rotation order (0 = XYZ, the default).
fn euler(r: Vec3, order: i32) -> Quat {
    let (x, y, z) = (r.x.to_radians(), r.y.to_radians(), r.z.to_radians());
    let qx = Quat::from_rotation_x(x);
    let qy = Quat::from_rotation_y(y);
    let qz = Quat::from_rotation_z(z);
    // eEulerXYZ means X is applied first: R = Rz * Ry * Rx.
    match order {
        1 => qy * qz * qx, // XZY
        2 => qx * qz * qy, // YZX
        3 => qz * qx * qy, // YXZ
        4 => qy * qx * qz, // ZXY
        5 => qx * qy * qz, // ZYX
        _ => qz * qy * qx, // XYZ
    }
}

/// Local transform of a model node (pivots and offsets are ignored; they are rare in exports).
fn local_matrix(node: &NodeHandle) -> Mat4 {
    let t = prop_vec3(node, "Lcl Translation").unwrap_or(Vec3::ZERO);
    let r = prop_vec3(node, "Lcl Rotation").unwrap_or(Vec3::ZERO);
    let s = prop_vec3(node, "Lcl Scaling").unwrap_or(Vec3::ONE);
    let order = prop_num(node, "RotationOrder").unwrap_or(0.0) as i32;
    let active = prop_num(node, "RotationActive").map(|v| v != 0.0).unwrap_or(true);
    let pre = if active { prop_vec3(node, "PreRotation").unwrap_or(Vec3::ZERO) } else { Vec3::ZERO };
    let post = if active { prop_vec3(node, "PostRotation").unwrap_or(Vec3::ZERO) } else { Vec3::ZERO };
    let q = euler(pre, 0) * euler(r, order) * euler(post, 0).inverse();
    Mat4::from_translation(t) * Mat4::from_quat(q) * Mat4::from_scale(s)
}

/// Geometric (object-offset) transform: applies to the geometry only, not to children (3ds Max pivots).
fn geometric_matrix(node: &NodeHandle) -> Mat4 {
    let t = prop_vec3(node, "GeometricTranslation").unwrap_or(Vec3::ZERO);
    let r = prop_vec3(node, "GeometricRotation").unwrap_or(Vec3::ZERO);
    let s = prop_vec3(node, "GeometricScaling").unwrap_or(Vec3::ONE);
    Mat4::from_translation(t) * Mat4::from_quat(euler(r, 0)) * Mat4::from_scale(s)
}

fn world_matrix(model: &TypedModelHandle) -> Mat4 {
    let mut m = local_matrix(&model.node());
    let mut cur = model.parent_model();
    let mut depth = 0;
    while let Some(p) = cur {
        m = local_matrix(&p.node()) * m;
        cur = p.parent_model();
        depth += 1;
        if depth > 64 {
            break;
        }
    }
    m
}

/// A per-vertex layer (normals, UVs) and how it is mapped onto the polygons.
struct Layer {
    data: Vec<f64>,
    index: Option<Vec<i32>>,
    mapping: Mapping,
    comps: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Mapping {
    PolygonVertex,
    ControlPoint,
    Polygon,
    AllSame,
}

fn mapping_of(node: &NodeHandle) -> Mapping {
    match child_attr(node, "MappingInformationType").and_then(string).unwrap_or("") {
        "ByPolygonVertex" => Mapping::PolygonVertex,
        "ByVertice" | "ByVertex" | "ByControlPoint" => Mapping::ControlPoint,
        "ByPolygon" => Mapping::Polygon,
        "AllSame" => Mapping::AllSame,
        _ => Mapping::PolygonVertex,
    }
}

fn read_layer(geom: &NodeHandle, element: &str, data: &str, index: &str, comps: usize) -> Option<Layer> {
    let node = geom.children_by_name(element).next()?;
    let values = arr_f64(child_attr(&node, data)?)?;
    let indexed = matches!(child_attr(&node, "ReferenceInformationType").and_then(string), Some("IndexToDirect") | Some("Index"));
    let index = if indexed { child_attr(&node, index).and_then(arr_i32) } else { None };
    Some(Layer { data: values, index, mapping: mapping_of(&node), comps })
}

impl Layer {
    /// Value for polygon-vertex `pv` (control point `cp`, polygon `poly`).
    fn get(&self, pv: usize, cp: usize, poly: usize) -> Option<&[f64]> {
        let mut i = match self.mapping {
            Mapping::PolygonVertex => pv,
            Mapping::ControlPoint => cp,
            Mapping::Polygon => poly,
            Mapping::AllSame => 0,
        };
        if let Some(idx) = &self.index {
            i = usize::try_from(*idx.get(i)?).ok()?;
        }
        self.data.get(i * self.comps..i * self.comps + self.comps)
    }
}

/// Diffuse colour and texture of a material.
/// Opacity of an FBX material: "Opacity" (3ds Max, Blender) or 1 - TransparencyFactor x TransparentColor.
fn material_opacity(node: &NodeHandle) -> f32 {
    if let Some(o) = prop_num(node, "Opacity") {
        return (o as f32).clamp(0.0, 1.0);
    }
    let f = prop_num(node, "TransparencyFactor").unwrap_or(0.0) as f32;
    let c = prop_vec3(node, "TransparentColor").map(|c| (c.x + c.y + c.z) / 3.0).unwrap_or(1.0);
    (1.0 - f * c).clamp(0.0, 1.0)
}

fn material_look(mat: &ObjectHandle, base: &Path, cache: &mut TextureCache, model: &mut Model) -> ([f32; 3], Option<usize>, f32) {
    let node = mat.node();
    let opacity = material_opacity(&node);
    let mut color = [0.8, 0.8, 0.8];
    if let Some(c) = prop_vec3(&node, "DiffuseColor").or_else(|| prop_vec3(&node, "Diffuse")) {
        let f = prop_num(&node, "DiffuseFactor").unwrap_or(1.0) as f32;
        let f = if f <= 0.0 { 1.0 } else { f };
        color = (c * f).clamp(Vec3::ZERO, Vec3::ONE).to_array();
    }
    // Texture connected to the diffuse colour (or, failing that, to any slot).
    let mut textures = mat.source_objects().filter_map(|c| {
        let label = c.label().unwrap_or("").to_string();
        let obj = c.object_handle()?;
        matches!(obj.get_typed(), TypedObjectHandle::Texture(_)).then_some((label, obj))
    });
    let all: Vec<(String, ObjectHandle)> = textures.by_ref().collect();
    let pick = all
        .iter()
        .find(|(l, _)| l == "DiffuseColor" || l == "Diffuse" || l == "BaseColor" || l == "base_color_map")
        .or_else(|| all.iter().find(|(l, _)| !l.to_lowercase().contains("normal") && !l.to_lowercase().contains("bump")));
    let Some((_, tex)) = pick else { return (color, None, opacity) };
    let tex_node = tex.node();
    let rel = child_attr(&tex_node, "RelativeFilename").and_then(string).unwrap_or("").to_string();
    let abs = child_attr(&tex_node, "FileName").and_then(string).unwrap_or("").to_string();
    // Embedded image data lives in the connected Video object.
    let mut embedded: Option<(String, Vec<u8>)> = None;
    for c in tex.source_objects() {
        if let Some(obj) = c.object_handle() {
            if obj.class() == "Video" || matches!(obj.get_typed(), TypedObjectHandle::Video(_)) {
                let vn = obj.node();
                if let Some(AttributeValue::Binary(b)) = child_attr(&vn, "Content") {
                    if !b.is_empty() {
                        let name = child_attr(&vn, "RelativeFilename").and_then(string).unwrap_or(&rel).to_string();
                        embedded = Some((name, b.clone()));
                    }
                }
            }
        }
    }
    let key = if !rel.is_empty() { rel.clone() } else { abs.clone() };
    let idx = match embedded {
        Some((name, bytes)) => cache.from_bytes(model, &format!("embedded:{key}:{name}"), &name, &bytes),
        None => cache.from_paths(model, base, &[rel.as_str(), abs.as_str()]),
    };
    if idx.is_some() {
        color = [1.0, 1.0, 1.0]; // the texture carries the colour
    }
    (color, idx, opacity)
}

pub fn load(path: &Path) -> Result<Model, String> {
    let reader = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let doc = match AnyDocument::from_seekable_reader(reader).map_err(|e| format!("FBX error: {e}"))? {
        AnyDocument::V7400(_ver, doc) => doc,
        _ => return Err("This FBX version is not supported (only 7.x is).".into()),
    };
    let base = path.parent().unwrap_or(Path::new("."));
    let mut out = Model::default();
    let mut cache = TextureCache::default();
    let mut mat_cache: HashMap<i64, ([f32; 3], Option<usize>, String, f32)> = HashMap::new();

    for (n, obj) in doc.objects().enumerate() {
        let TypedObjectHandle::Geometry(TypedGeometryHandle::Mesh(mesh)) = obj.get_typed() else {
            continue;
        };
        let geom = obj.node();
        let Some(points) = child_attr(&geom, "Vertices").and_then(arr_f64) else { continue };
        let Some(poly_idx) = child_attr(&geom, "PolygonVertexIndex").and_then(arr_i32) else { continue };
        let model_h = mesh.models().next();
        let name = model_h
            .as_ref()
            .and_then(|m| m.name().map(str::to_string))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("mesh_{n}"));

        let xform = match &model_h {
            Some(m) => {
                let typed = TypedModelHandle::Mesh(*m);
                world_matrix(&typed) * geometric_matrix(&m.node())
            }
            None => Mat4::IDENTITY,
        };

        // Materials in model order (polygon material indices refer to this list).
        let mats: Vec<([f32; 3], Option<usize>, String, f32)> = model_h
            .as_ref()
            .map(|m| {
                m.materials()
                    .map(|mat| {
                        let id = mat.object_id().raw();
                        if let Some(v) = mat_cache.get(&id) {
                            return v.clone();
                        }
                        let (c, t, o) = material_look(&mat, base, &mut cache, &mut out);
                        let v = (c, t, mat.name().unwrap_or("material").to_string(), o);
                        mat_cache.insert(id, v.clone());
                        v
                    })
                    .collect()
            })
            .unwrap_or_default();

        let normals = read_layer(&geom, "LayerElementNormal", "Normals", "NormalsIndex", 3);
        let uvs = read_layer(&geom, "LayerElementUV", "UV", "UVIndex", 2);
        let mat_layer = geom.children_by_name("LayerElementMaterial").next();
        let mat_map = mat_layer.as_ref().map(mapping_of).unwrap_or(Mapping::AllSame);
        let mat_ids: Vec<i32> = mat_layer.as_ref().and_then(|l| child_attr(l, "Materials")).and_then(arr_i32).unwrap_or_default();

        // One output mesh per material used.
        struct Part {
            mesh: Mesh,
            lookup: HashMap<(u32, [u32; 2], [u32; 3]), u32>,
        }
        let mut parts: Vec<(i32, Part)> = Vec::new();
        let mut poly: Vec<u32> = Vec::new();
        let mut start = 0usize;
        let mut poly_no = 0usize;
        for (k, &raw) in poly_idx.iter().enumerate() {
            if raw >= 0 {
                continue;
            }
            // polygon = poly_idx[start..=k]
            let mid = match mat_map {
                Mapping::AllSame => mat_ids.first().copied().unwrap_or(0),
                _ => mat_ids.get(poly_no).copied().unwrap_or(0),
            };
            let pi = match parts.iter().position(|(m, _)| *m == mid) {
                Some(i) => i,
                None => {
                    parts.push((mid, Part { mesh: Mesh::new(name.clone()), lookup: HashMap::new() }));
                    parts.len() - 1
                }
            };
            let part = &mut parts[pi].1;
            poly.clear();
            for (pv, &v) in poly_idx[start..=k].iter().enumerate() {
                let pv = start + pv;
                let cp = if v < 0 { !v } else { v } as usize;
                if cp * 3 + 2 >= points.len() {
                    continue;
                }
                let uv = uvs.as_ref().and_then(|l| l.get(pv, cp, poly_no)).map(|u| [u[0] as f32, 1.0 - u[1] as f32]);
                let nr = normals.as_ref().and_then(|l| l.get(pv, cp, poly_no)).map(|u| [u[0] as f32, u[1] as f32, u[2] as f32]);
                let key = (cp as u32, uv.map_or([0, 0], |u| u.map(f32::to_bits)), nr.map_or([0, 0, 0], |u| u.map(f32::to_bits)));
                let m = &mut part.mesh;
                let id = *part.lookup.entry(key).or_insert_with(|| {
                    m.positions.push([points[cp * 3] as f32, points[cp * 3 + 1] as f32, points[cp * 3 + 2] as f32]);
                    if let Some(n) = nr {
                        m.normals.push(n);
                    }
                    if let Some(u) = uv {
                        m.uvs.push(u);
                    }
                    (m.positions.len() - 1) as u32
                });
                poly.push(id);
            }
            crate::model::fan(&poly, &mut part.mesh.indices);
            start = k + 1;
            poly_no += 1;
        }

        let multi = parts.len() > 1;
        for (mid, part) in parts {
            let mut m = part.mesh;
            if let Some((color, tex, mname, opacity)) = usize::try_from(mid).ok().and_then(|i| mats.get(i)) {
                m.color = *color;
                m.texture = *tex;
                m.opacity = *opacity;
                m.material = Some(mname.clone());
                if multi {
                    m.name = format!("{} [{}]", name, mname);
                }
            }
            m.transform(xform);
            out.meshes.push(m);
        }
    }
    out.missing_textures = cache.missing;
    Ok(out)
}
