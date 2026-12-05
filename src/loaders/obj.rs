use super::texture::TextureCache;
use crate::model::{Mesh, Model};
use std::path::Path;

pub fn load(path: &Path) -> Result<Model, String> {
    let opts = tobj::LoadOptions {
        triangulate: true,
        single_index: true,
        ignore_lines: true,
        ignore_points: true,
    };
    let (models, mats) = tobj::load_obj(path, &opts).map_err(|e| format!("OBJ error: {e}"))?;
    let mats = mats.unwrap_or_default(); // a missing .mtl is not fatal
    let base = path.parent().unwrap_or(Path::new("."));
    let mut out = Model::default();
    let mut cache = TextureCache::default();
    for m in models {
        let src = &m.mesh;
        let mut mesh = Mesh::new(m.name);
        mesh.positions = src.positions.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect();
        if src.normals.len() == src.positions.len() {
            mesh.normals = src.normals.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect();
        }
        if src.texcoords.len() / 2 == src.positions.len() / 3 {
            // OBJ has V going up; the viewer stores images top row first.
            mesh.uvs = src.texcoords.chunks_exact(2).map(|t| [t[0], 1.0 - t[1]]).collect();
        }
        mesh.indices = src.indices.clone();
        if let Some(id) = src.material_id {
            if let Some(mat) = mats.get(id) {
                mesh.material = Some(mat.name.clone());
                if let Some(d) = mat.diffuse {
                    mesh.color = d;
                }
                // "d" = opacity, "Tr" = transparency (1 - d).
                if let Some(d) = mat.dissolve {
                    mesh.opacity = d.clamp(0.0, 1.0);
                } else if let Some(tr) = mat.unknown_param.get("Tr").and_then(|v| v.split_whitespace().next()?.parse::<f32>().ok()) {
                    mesh.opacity = (1.0 - tr).clamp(0.0, 1.0);
                }
                if let Some(tex) = mat.diffuse_texture.as_deref() {
                    // "map_Kd -s 1 1 1 file.png": the file name is the last word.
                    let file = tex.split_whitespace().last().unwrap_or(tex);
                    if !mesh.uvs.is_empty() {
                        mesh.texture = cache.from_paths(&mut out, base, &[file]);
                        if mesh.texture.is_some() {
                            mesh.color = [1.0, 1.0, 1.0];
                        }
                    }
                }
            }
        }
        out.meshes.push(mesh);
    }
    out.missing_textures = cache.missing;
    Ok(out)
}
