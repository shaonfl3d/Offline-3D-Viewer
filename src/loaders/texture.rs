//! Loading texture images for the loaders: decoding, resizing and finding files on disk.

use crate::model::{Model, Texture};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Largest side kept in memory / on the GPU (bigger images are scaled down).
const MAX_SIDE: u32 = 4096;

/// Decodes PNG / JPEG / TGA / BMP / TIFF bytes into RGBA8.
pub fn decode(name: &str, bytes: &[u8]) -> Option<Texture> {
    let img = image::load_from_memory(bytes).ok()?;
    let mut rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w.max(h) > MAX_SIDE {
        let k = MAX_SIDE as f32 / w.max(h) as f32;
        rgba = image::imageops::resize(&rgba, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), image::imageops::FilterType::Triangle);
    }
    let (width, height) = rgba.dimensions();
    let has_alpha = rgba.pixels().any(|p| p.0[3] < 250);
    Some(Texture { name: name.to_string(), width, height, rgba: rgba.into_raw(), has_alpha })
}

fn file_name(raw: &str) -> &str {
    raw.rsplit(['/', '\\']).next().unwrap_or(raw)
}

/// Finds a texture file the way artists' files usually reference them: the stored path as is,
/// relative to the model, or just the file name in the model's folder and common sub-folders
/// (letter case ignored, and the same name with another image extension).
pub fn find_file(base: &Path, raw: &str) -> Option<PathBuf> {
    let raw = raw.trim().trim_start_matches("file://");
    if raw.is_empty() {
        return None;
    }
    let as_is = PathBuf::from(raw);
    if as_is.is_absolute() && as_is.is_file() {
        return Some(as_is);
    }
    let rel = base.join(raw.replace('\\', "/"));
    if rel.is_file() {
        return Some(rel);
    }
    let name = file_name(raw);
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name).to_lowercase();
    let wanted = name.to_lowercase();
    let mut dirs = vec![base.to_path_buf()];
    for sub in ["textures", "Textures", "texture", "tex", "maps", "Maps", "images", "materials", "Materials"] {
        dirs.push(base.join(sub));
    }
    if let Some(parent) = base.parent() {
        dirs.push(parent.join("textures"));
        dirs.push(parent.join("Textures"));
        dirs.push(parent.to_path_buf());
    }
    // Any other immediate sub-folder too.
    if let Ok(rd) = std::fs::read_dir(base) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                dirs.push(e.path());
            }
        }
    }
    let exts = ["png", "jpg", "jpeg", "tga", "bmp", "tif", "tiff"];
    let mut fallback: Option<PathBuf> = None;
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Some(n) = p.file_name().and_then(|n| n.to_str()) else { continue };
            let n = n.to_lowercase();
            if n == wanted {
                return Some(p);
            }
            if fallback.is_none() {
                let ps = Path::new(&n).file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let pe = Path::new(&n).extension().and_then(|s| s.to_str()).unwrap_or("");
                if ps == stem && exts.contains(&pe) {
                    fallback = Some(p.clone());
                }
            }
        }
    }
    fallback
}

/// Shares decoded images between meshes and remembers which files could not be found.
#[derive(Default)]
pub struct TextureCache {
    by_key: HashMap<String, Option<usize>>,
    pub missing: Vec<String>,
}

impl TextureCache {
    fn add(model: &mut Model, tex: Texture) -> usize {
        model.textures.push(Arc::new(tex));
        model.textures.len() - 1
    }

    pub fn from_bytes(&mut self, model: &mut Model, key: &str, name: &str, bytes: &[u8]) -> Option<usize> {
        if let Some(v) = self.by_key.get(key) {
            return *v;
        }
        let v = decode(file_name(name), bytes).map(|t| Self::add(model, t));
        if v.is_none() {
            self.missing.push(format!("{} (unsupported image)", file_name(name)));
        }
        self.by_key.insert(key.to_string(), v);
        v
    }

    /// Tries each candidate path in turn (relative path first, then the absolute one).
    pub fn from_paths(&mut self, model: &mut Model, base: &Path, candidates: &[&str]) -> Option<usize> {
        let candidates: Vec<&str> = candidates.iter().copied().filter(|c| !c.trim().is_empty()).collect();
        let key = candidates.first()?.to_string();
        if let Some(v) = self.by_key.get(&key) {
            return *v;
        }
        let found = candidates.iter().find_map(|c| find_file(base, c));
        let v = match &found {
            Some(p) => match std::fs::read(p).ok().and_then(|b| decode(file_name(&p.to_string_lossy()), &b)) {
                Some(t) => Some(Self::add(model, t)),
                None => {
                    self.missing.push(format!("{} (unsupported image)", file_name(&key)));
                    None
                }
            },
            None => {
                self.missing.push(file_name(&key).to_string());
                None
            }
        };
        self.by_key.insert(key, v);
        v
    }
}
