//! "Look" settings: shader, light, material override, background.

use crate::renderer::Style;
use eframe::egui;
use glam::{Mat4, Vec3};

pub const SHADERS: [&str; 6] = ["Standard", "Clay", "Toon", "Matcap", "Normals", "Unlit"];
pub const MATCAPS: [&str; 6] = ["Clay", "Chrome", "Gold", "Red ceramic", "Jade", "Pearl"];

/// A lighting theme: light colour and strength, ambient, light direction and a background.
pub struct Theme {
    pub name: &'static str,
    pub light: [f32; 3],
    pub intensity: f32,
    pub ambient: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// Background gradient (top, bottom); `None` = the app's own background.
    pub bg: Option<([u8; 3], [u8; 3])>,
}

pub const THEMES: [Theme; 9] = [
    Theme { name: "Studio", light: [1.0, 1.0, 1.0], intensity: 0.95, ambient: 0.30, yaw: 35.0, pitch: 40.0, bg: None },
    Theme { name: "Daylight", light: [1.0, 0.97, 0.90], intensity: 1.05, ambient: 0.42, yaw: 30.0, pitch: 58.0, bg: Some(([142, 184, 226], [226, 232, 240])) },
    Theme { name: "Sunset", light: [1.0, 0.70, 0.42], intensity: 1.15, ambient: 0.24, yaw: 75.0, pitch: 12.0, bg: Some(([58, 42, 78], [232, 142, 92])) },
    Theme { name: "Night", light: [0.62, 0.72, 1.0], intensity: 0.85, ambient: 0.16, yaw: 220.0, pitch: 35.0, bg: Some(([8, 12, 28], [28, 34, 62])) },
    Theme { name: "Soft box", light: [1.0, 1.0, 1.0], intensity: 0.62, ambient: 0.62, yaw: 0.0, pitch: 70.0, bg: Some(([238, 238, 241], [198, 200, 207])) },
    Theme { name: "Dramatic", light: [1.0, 1.0, 1.0], intensity: 1.45, ambient: 0.05, yaw: 120.0, pitch: 18.0, bg: Some(([22, 22, 24], [4, 4, 5])) },
    Theme { name: "Warm room", light: [1.0, 0.84, 0.68], intensity: 0.95, ambient: 0.34, yaw: 330.0, pitch: 45.0, bg: Some(([82, 64, 50], [30, 24, 20])) },
    Theme { name: "Cool steel", light: [0.82, 0.90, 1.0], intensity: 1.0, ambient: 0.34, yaw: 45.0, pitch: 45.0, bg: Some(([52, 70, 86], [16, 22, 30])) },
    Theme { name: "Neutral grey", light: [1.0, 1.0, 1.0], intensity: 0.9, ambient: 0.36, yaw: 40.0, pitch: 40.0, bg: Some(([132, 132, 136], [86, 86, 90])) },
];

fn rgb(c: [u8; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(c[0], c[1], c[2])
}

fn to_c32(c: [f32; 3]) -> egui::Color32 {
    let k = |x: f32| (x.clamp(0.0, 1.0) * 255.0) as u8;
    egui::Color32::from_rgb(k(c[0]), k(c[1]), k(c[2]))
}

/// Paints a little lit ball on a background: the preview of a theme or of the current light.
pub fn paint_preview(p: &egui::Painter, r: egui::Rect, top: egui::Color32, bottom: egui::Color32, light: [f32; 3], ambient: f32, yaw: f32, pitch: f32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.right_bottom(), bottom);
    m.colored_vertex(r.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
    // Shaded sphere: one fan per ring, Lambert lighting from the theme's direction (camera space).
    let c = r.center() + egui::vec2(0.0, r.height() * 0.04);
    let rad = r.height().min(r.width()) * 0.34;
    let (y, pt) = (yaw.to_radians(), pitch.to_radians());
    let l = Vec3::new(pt.cos() * y.sin(), pt.sin(), pt.cos() * y.cos()).normalize_or_zero();
    let base = [0.80, 0.80, 0.82];
    let shade = |n: Vec3| {
        let d = n.dot(l).max(0.0);
        let k = |i: usize| (base[i] * (ambient + d * light[i])).min(1.0);
        to_c32([k(0), k(1), k(2)])
    };
    let (rings, segs) = (10, 28);
    let mut mesh = egui::Mesh::default();
    for ri in 0..=rings {
        let t = ri as f32 / rings as f32; // 0 = centre, 1 = rim
        for si in 0..segs {
            let a = si as f32 / segs as f32 * std::f32::consts::TAU;
            let (x, yy) = (t * a.cos(), t * a.sin());
            let z = (1.0 - x * x - yy * yy).max(0.0).sqrt();
            let n = Vec3::new(x, -yy, z);
            mesh.colored_vertex(c + egui::vec2(x, yy) * rad, shade(n));
        }
    }
    for ri in 0..rings as u32 {
        for si in 0..segs as u32 {
            let a = ri * segs as u32 + si;
            let b = ri * segs as u32 + (si + 1) % segs as u32;
            let (a2, b2) = (a + segs as u32, b + segs as u32);
            mesh.add_triangle(a, b, b2);
            mesh.add_triangle(a, b2, a2);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    // Floor shadow hint.
    p.circle_filled(c + egui::vec2(0.0, rad * 1.08), rad * 0.5, egui::Color32::from_black_alpha(26));
}

pub struct Look {
    pub shader: u8,
    /// 0..MATCAPS.len()-1 = built-in presets, MATCAPS.len() = custom image
    pub matcap: usize,
    pub custom_name: Option<String>,
    pub request_matcap: bool,

    pub light_yaw: f32,   // degrees
    pub light_pitch: f32, // degrees
    pub light_intensity: f32,
    pub light_color: [f32; 3],
    pub ambient: f32,
    pub follow_camera: bool,

    pub spec: f32,
    pub gloss: f32,
    pub override_on: bool,
    pub override_col: [f32; 3],

    pub bg_custom: bool,
    pub bg: [f32; 3],
    /// Gradient background from a lighting theme (used when `bg_custom` is off).
    pub bg_grad: Option<([u8; 3], [u8; 3])>,
    /// Index into `THEMES` of the theme last picked (None once the light is changed by hand).
    pub theme: Option<usize>,
}

impl Look {
    pub fn new() -> Self {
        Look {
            shader: 0,
            matcap: 0,
            custom_name: None,
            request_matcap: false,
            light_yaw: 35.0,
            light_pitch: 40.0,
            light_intensity: 0.95,
            light_color: [1.0, 1.0, 1.0],
            ambient: 0.30,
            follow_camera: true,
            spec: 0.35,
            gloss: 48.0,
            override_on: false,
            override_col: [0.80, 0.80, 0.82],
            bg_custom: false,
            bg: [0.13, 0.145, 0.17],
            bg_grad: None,
            theme: Some(0),
        }
    }

    pub fn apply_theme(&mut self, i: usize) {
        let t = &THEMES[i];
        self.light_color = t.light;
        self.light_intensity = t.intensity;
        self.ambient = t.ambient;
        self.light_yaw = t.yaw;
        self.light_pitch = t.pitch;
        self.bg_grad = t.bg;
        self.bg_custom = false;
        self.theme = Some(i);
    }

    /// Settings as JSON (Save settings…).
    pub fn to_json(&self) -> String {
        let v = serde_json::json!({
            "app": "3D Viewer", "kind": "look",
            "shader": self.shader, "matcap": self.matcap.min(MATCAPS.len() - 1),
            "light_yaw": self.light_yaw, "light_pitch": self.light_pitch,
            "light_intensity": self.light_intensity, "light_color": self.light_color,
            "ambient": self.ambient, "follow_camera": self.follow_camera,
            "spec": self.spec, "gloss": self.gloss,
            "override_on": self.override_on, "override_col": self.override_col,
            "bg_custom": self.bg_custom, "bg": self.bg,
            "bg_grad": self.bg_grad.map(|(a, b)| [a, b]),
            "theme": self.theme,
        });
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }

    /// Loads settings saved by `to_json`; unknown or missing values keep their current setting.
    pub fn from_json(&mut self, text: &str) -> Result<(), String> {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("Not a settings file: {e}"))?;
        if v.get("kind").and_then(|k| k.as_str()) != Some("look") {
            return Err("This is not a 3D Viewer settings file.".into());
        }
        let f = |k: &str| v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32);
        let b = |k: &str| v.get(k).and_then(|x| x.as_bool());
        let c3 = |k: &str| -> Option<[f32; 3]> {
            let a = v.get(k)?.as_array()?;
            Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32])
        };
        if let Some(x) = v.get("shader").and_then(|x| x.as_u64()) {
            self.shader = (x as usize).min(SHADERS.len() - 1) as u8;
        }
        if let Some(x) = v.get("matcap").and_then(|x| x.as_u64()) {
            self.matcap = (x as usize).min(MATCAPS.len() - 1);
        }
        if let Some(x) = f("light_yaw") { self.light_yaw = x.rem_euclid(360.0); }
        if let Some(x) = f("light_pitch") { self.light_pitch = x.clamp(-89.0, 89.0); }
        if let Some(x) = f("light_intensity") { self.light_intensity = x.clamp(0.0, 2.0); }
        if let Some(x) = c3("light_color") { self.light_color = x; }
        if let Some(x) = f("ambient") { self.ambient = x.clamp(0.0, 1.0); }
        if let Some(x) = b("follow_camera") { self.follow_camera = x; }
        if let Some(x) = f("spec") { self.spec = x; }
        if let Some(x) = f("gloss") { self.gloss = x; }
        if let Some(x) = b("override_on") { self.override_on = x; }
        if let Some(x) = c3("override_col") { self.override_col = x; }
        if let Some(x) = b("bg_custom") { self.bg_custom = x; }
        if let Some(x) = c3("bg") { self.bg = x; }
        self.bg_grad = v.get("bg_grad").and_then(|g| {
            let g = g.as_array()?;
            let one = |x: &serde_json::Value| -> Option<[u8; 3]> {
                let a = x.as_array()?;
                Some([a.first()?.as_u64()? as u8, a.get(1)?.as_u64()? as u8, a.get(2)?.as_u64()? as u8])
            };
            Some((one(g.first()?)?, one(g.get(1)?)?))
        });
        self.theme = v.get("theme").and_then(|x| x.as_u64()).map(|x| x as usize).filter(|&x| x < THEMES.len());
        Ok(())
    }

    pub fn reset_light(&mut self) {
        self.apply_theme(0);
        self.follow_camera = true;
    }

    /// Shift + left-drag in the viewport.
    pub fn rotate_light(&mut self, dx: f32, dy: f32) {
        self.light_yaw = (self.light_yaw - dx * 0.5).rem_euclid(360.0);
        self.light_pitch = (self.light_pitch + dy * 0.5).clamp(-89.0, 89.0);
        self.theme = None;
    }

    fn matcap_id(&self) -> (i32, bool) {
        if self.matcap >= MATCAPS.len() {
            (100, true)
        } else {
            (self.matcap as i32, false)
        }
    }

    /// Builds the shader parameters. `view` is the camera view matrix.
    pub fn style(&self, view: Mat4) -> Style {
        let (yaw, pitch) = (self.light_yaw.to_radians(), self.light_pitch.to_radians());
        let dir = Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos());
        // Headlight mode: the light is fixed relative to the camera.
        // Otherwise it is fixed in the scene and turns with the model while you orbit.
        let view_dir = if self.follow_camera {
            dir
        } else {
            (glam::Mat3::from_mat4(view) * dir).normalize_or_zero()
        };
        let (matcap, tex) = self.matcap_id();
        Style {
            shader: self.shader as i32,
            matcap,
            matcap_tex: tex,
            light_dir: view_dir.to_array(),
            light_color: [
                self.light_color[0] * self.light_intensity,
                self.light_color[1] * self.light_intensity,
                self.light_color[2] * self.light_intensity,
            ],
            ambient: self.ambient,
            spec: self.spec,
            gloss: self.gloss,
            override_on: self.override_on,
            override_col: self.override_col,
        }
    }

    /// Theme thumbnails (3 per row). `dark` picks the app background used by "Studio".
    pub fn themes_ui(&mut self, ui: &mut egui::Ui, app_bg: (egui::Color32, egui::Color32), accent: egui::Color32, text: egui::Color32) {
        let gap = 8.0;
        let w = ((ui.available_width() - gap * 2.0) / 3.0).floor();
        let h = (w * 0.78).round();
        for row in THEMES.chunks(3).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (k, t) in row.1.iter().enumerate() {
                    let i = row.0 * 3 + k;
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
                        let (top, bottom) = t.bg.map(|(a, b)| (rgb(a), rgb(b))).unwrap_or(app_bg);
                        let painter = ui.painter_at(r);
                        painter.rect_filled(r, 10.0, bottom);
                        paint_preview(&painter, r.shrink(1.0), top, bottom, t.light.map(|x| x * t.intensity), t.ambient, t.yaw, t.pitch);
                        let selected = self.theme == Some(i);
                        let stroke = if selected {
                            egui::Stroke::new(2.5_f32, accent)
                        } else if resp.hovered() {
                            egui::Stroke::new(1.5_f32, accent.gamma_multiply(0.6))
                        } else {
                            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(18))
                        };
                        ui.painter().rect_stroke(r, 10.0, stroke);
                        if resp.on_hover_text(format!("{} lighting", t.name)).clicked() {
                            self.apply_theme(i);
                        }
                        ui.add_sized([w, 14.0], egui::Label::new(egui::RichText::new(t.name).size(11.5).color(text)).truncate());
                    });
                }
            });
            ui.add_space(4.0);
        }
    }

    /// Light rotation dial: the angle sets the direction, the distance from the centre the height
    /// (centre = light from straight above, rim = light from the horizon).
    pub fn dial_ui(&mut self, ui: &mut egui::Ui, card: egui::Color32, line: egui::Color32, accent: egui::Color32, muted: egui::Color32) {
        let size = ui.available_width().min(168.0);
        ui.vertical_centered(|ui| {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
            let c = r.center();
            let rad = size / 2.0 - 10.0;
            let p = ui.painter();
            p.circle_filled(c, rad + 6.0, card);
            p.circle_stroke(c, rad, egui::Stroke::new(1.0_f32, line));
            p.circle_stroke(c, rad * 0.5, egui::Stroke::new(1.0_f32, line));
            p.line_segment([c - egui::vec2(rad, 0.0), c + egui::vec2(rad, 0.0)], egui::Stroke::new(1.0_f32, line));
            p.line_segment([c - egui::vec2(0.0, rad), c + egui::vec2(0.0, rad)], egui::Stroke::new(1.0_f32, line));
            for (txt, off) in [("Front", egui::vec2(0.0, rad - 9.0)), ("Back", egui::vec2(0.0, -rad + 9.0)), ("L", egui::vec2(-rad + 8.0, 0.0)), ("R", egui::vec2(rad - 8.0, 0.0))] {
                p.text(c + off, egui::Align2::CENTER_CENTER, txt, egui::FontId::proportional(10.0), muted);
            }
            // Current light → dot.
            let k = 1.0 - self.light_pitch.clamp(0.0, 90.0) / 90.0;
            let a = self.light_yaw.to_radians();
            let dot = c + egui::vec2(a.sin(), a.cos()) * rad * k;
            p.line_segment([c, dot], egui::Stroke::new(2.0_f32, accent.gamma_multiply(0.6)));
            p.circle_filled(dot, 9.0, accent);
            p.circle_filled(dot, 4.0, to_c32(self.light_color));
            if let Some(pos) = resp.interact_pointer_pos() {
                if resp.dragged() || resp.clicked() {
                    let d = pos - c;
                    let dist = (d.length() / rad).clamp(0.0, 1.0);
                    if d.length() > 0.5 {
                        self.light_yaw = d.x.atan2(d.y).to_degrees().rem_euclid(360.0);
                    }
                    self.light_pitch = (1.0 - dist) * 89.0;
                    self.theme = None;
                }
            }
            resp.on_hover_text("Drag to move the light.\nAround = direction, towards the centre = higher.");
        });
    }

    /// Light sliders under the dial.
    pub fn light_ui(&mut self, ui: &mut egui::Ui) {
        let before = (self.light_intensity, self.ambient, self.light_color, self.light_yaw, self.light_pitch);
        ui.checkbox(&mut self.follow_camera, "Light follows the camera");
        egui::Grid::new("light_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Intensity");
            ui.add(egui::Slider::new(&mut self.light_intensity, 0.0..=2.0).fixed_decimals(2));
            ui.end_row();
            ui.label("Ambient");
            ui.add(egui::Slider::new(&mut self.ambient, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
            ui.label("Direction");
            ui.add(egui::Slider::new(&mut self.light_yaw, 0.0..=360.0).suffix("°").fixed_decimals(0));
            ui.end_row();
            ui.label("Height");
            ui.add(egui::Slider::new(&mut self.light_pitch, -89.0..=89.0).suffix("°").fixed_decimals(0));
            ui.end_row();
            ui.label("Colour");
            ui.color_edit_button_rgb(&mut self.light_color);
            ui.end_row();
        });
        if before != (self.light_intensity, self.ambient, self.light_color, self.light_yaw, self.light_pitch) {
            self.theme = None;
        }
    }

    /// Shader, matcap and material settings.
    pub fn shading_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Shader");
            egui::ComboBox::from_id_salt("look_shader")
                .selected_text(SHADERS[self.shader as usize])
                .show_ui(ui, |ui| {
                    for (i, n) in SHADERS.iter().enumerate() {
                        ui.selectable_value(&mut self.shader, i as u8, *n);
                    }
                });
        });

        if self.shader == 3 {
            ui.horizontal(|ui| {
                ui.label("Matcap");
                let current = if self.matcap >= MATCAPS.len() {
                    self.custom_name.clone().unwrap_or_else(|| "Custom image".into())
                } else {
                    MATCAPS[self.matcap].to_string()
                };
                egui::ComboBox::from_id_salt("look_matcap").selected_text(current).show_ui(ui, |ui| {
                    for (i, n) in MATCAPS.iter().enumerate() {
                        ui.selectable_value(&mut self.matcap, i, *n);
                    }
                    if let Some(name) = &self.custom_name {
                        ui.selectable_value(&mut self.matcap, MATCAPS.len(), name.as_str());
                    }
                });
            });
            if ui.button("Load matcap image…").on_hover_text("PNG or JPG sphere image").clicked() {
                self.request_matcap = true;
            }
        }

        if self.shader == 0 {
            ui.checkbox(&mut self.override_on, "Override colour");
            if self.override_on {
                ui.horizontal(|ui| {
                    ui.label("Colour");
                    ui.color_edit_button_rgb(&mut self.override_col);
                });
            }
            ui.add(egui::Slider::new(&mut self.spec, 0.0..=1.5).text("Specular"));
            ui.add(egui::Slider::new(&mut self.gloss, 2.0..=256.0).logarithmic(true).text("Glossiness"));
        } else if self.shader == 2 || self.shader == 5 {
            ui.checkbox(&mut self.override_on, "Override colour");
            if self.override_on {
                ui.color_edit_button_rgb(&mut self.override_col);
            }
        } else if self.shader == 1 || self.shader == 4 {
            ui.weak("This shader ignores material colours and textures.");
        }
    }

    /// Background choice: the app's own, the lighting theme's, or a solid colour.
    pub fn background_ui(&mut self, ui: &mut egui::Ui) {
        let mut mode = if self.bg_custom { 2 } else if self.bg_grad.is_some() { 1 } else { 0 };
        let had_grad = self.bg_grad;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut mode, 0, "App");
            ui.add_enabled_ui(had_grad.is_some() || self.theme.and_then(|t| THEMES[t].bg).is_some(), |ui| {
                ui.selectable_value(&mut mode, 1, "Theme");
            });
            ui.selectable_value(&mut mode, 2, "Colour");
            if mode == 2 {
                ui.color_edit_button_rgb(&mut self.bg);
            }
        });
        match mode {
            0 => {
                self.bg_custom = false;
                self.bg_grad = None;
            }
            1 => {
                self.bg_custom = false;
                if self.bg_grad.is_none() {
                    self.bg_grad = self.theme.and_then(|t| THEMES[t].bg);
                }
            }
            _ => self.bg_custom = true,
        }
    }
}
