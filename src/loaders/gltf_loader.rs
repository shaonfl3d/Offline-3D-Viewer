use super::texture::TextureCache;
use crate::model::{Mesh, Model};
use glam::Mat4;
use std::path::Path;

/// Minimal base64 decoder for `data:` URIs.
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Decodes every image of the document (one failure does not stop the others).
fn load_images(doc: &gltf::Document, base: &Path, buffers: &[gltf::buffer::Data], out: &mut Model, cache: &mut TextureCache) -> Vec<Option<usize>> {
    doc.images()
        .map(|img| {
            let name = img.name().unwrap_or("image").to_string();
            match img.source() {
                gltf::image::Source::View { view, .. } => {
                    let data = buffers.get(view.buffer().index())?;
                    let bytes = data.0.get(view.offset()..view.offset() + view.length())?;
                    cache.from_bytes(out, &format!("view:{}", view.index()), &name, bytes)
                }
                gltf::image::Source::Uri { uri, .. } => {
                    if let Some(rest) = uri.strip_prefix("data:") {
                        let b64 = rest.split_once(";base64,").map(|x| x.1)?;
                        let bytes = base64(b64)?;
                        cache.from_bytes(out, &format!("data:{}", img.index()), &name, &bytes)
                    } else {
                        let decoded = uri.replace("%20", " ");
                        cache.from_paths(out, base, &[decoded.as_str()])
                    }
                }
            }
        })
        .collect()
}

pub fn load(path: &Path) -> Result<Model, String> {
    let gltf = gltf::Gltf::open(path).map_err(|e| format!("glTF error: {e}"))?;
    let buffers = gltf::import_buffers(&gltf.document, path.parent(), gltf.blob.clone())
        .map_err(|e| format!("glTF buffers error: {e}"))?;
    let mut out = Model::default();
    let mut cache = TextureCache::default();
    let base = path.parent().unwrap_or(Path::new("."));
    let images = load_images(&gltf.document, base, &buffers, &mut out, &mut cache);

    let scene = gltf
        .document
        .default_scene()
        .or_else(|| gltf.document.scenes().next())
        .ok_or("glTF has no scene")?;

    fn visit(node: gltf::Node, parent: Mat4, buffers: &[gltf::buffer::Data], images: &[Option<usize>], out: &mut Model) {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        if let Some(mesh) = node.mesh() {
            for (pi, prim) in mesh.primitives().enumerate() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let Some(pos) = reader.read_positions() else { continue };
                let mut m = Mesh::new(format!(
                    "{}{}",
                    node.name().or(mesh.name()).unwrap_or("mesh"),
                    if mesh.primitives().len() > 1 { format!("_{pi}") } else { String::new() }
                ));
                m.positions = pos.collect();
                if let Some(n) = reader.read_normals() {
                    m.normals = n.collect();
                }
                m.indices = match reader.read_indices() {
                    Some(i) => i.into_u32().collect(),
                    None => (0..m.positions.len() as u32).collect(),
                };
                let mat = prim.material();
                let pbr = mat.pbr_metallic_roughness();
                let c = pbr.base_color_factor();
                m.color = [c[0], c[1], c[2]];
                if mat.alpha_mode() == gltf::material::AlphaMode::Blend {
                    // Blended: the colour's alpha (and the texture's) shows through.
                    m.opacity = c[3].clamp(0.0, 1.0).min(0.999);
                }
                m.material = Some(mat.name().unwrap_or("material").to_string());
                if let Some(info) = pbr.base_color_texture() {
                    if let Some(tc) = reader.read_tex_coords(info.tex_coord()) {
                        m.uvs = tc.into_f32().collect();
                        let src = info.texture().source().index();
                        m.texture = images.get(src).copied().flatten();
                    }
                }
                m.transform(world);
                out.meshes.push(m);
            }
        }
        for child in node.children() {
            visit(child, world, buffers, images, out);
        }
    }

    for node in scene.nodes() {
        visit(node, Mat4::IDENTITY, &buffers, &images, &mut out);
    }
    out.missing_textures = cache.missing;
    Ok(out)
}
