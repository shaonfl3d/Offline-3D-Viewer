#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod export;
mod loaders;
mod look;
mod model;
mod renderer;
mod theme;

use eframe::egui::{self, Color32, Key, PointerButton, Sense};
use eframe::egui_glow;
use glam::{Mat4, Vec3};
use model::{mesh_stats, Model, Stats};
use look::{Look, SHADERS};
use renderer::{DrawParams, Renderer};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::Instant,
};

const FOV_Y: f32 = 45.0_f32 * std::f32::consts::PI / 180.0;

struct Camera {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    dist: f32,
    radius: f32,
}

impl Camera {
    fn new() -> Self {
        Camera { target: Vec3::ZERO, yaw: 0.6, pitch: 0.4, dist: 5.0, radius: 1.0 }
    }
    fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + self.dist * Vec3::new(cp * sy, sp, cp * cy)
    }
    fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye(), self.target, Vec3::Y)
    }
}

type LoadResult = (PathBuf, Result<Model, String>, u128);

struct App {
    renderer: Option<Arc<Mutex<Renderer>>>,
    gl_error: Option<String>,
    model: Option<Model>,
    stats: Stats,
    mesh_stats: Vec<Stats>,
    path: Option<PathBuf>,
    file_size: u64,
    load_ms: u128,
    error: Option<String>,
    rx: Option<mpsc::Receiver<LoadResult>>,
    loading: bool,
    cam: Camera,
    visible: Vec<bool>,
    selected: Option<usize>,
    mode: u8,
    flat: bool,
    z_up: bool,
    /// Z-up was switched on automatically for a CAD file (so it is switched off again for the next mesh file).
    z_up_auto: bool,
    dark: bool,
    view_rect: egui::Rect,
    want_screenshot: bool,
    look: Look,
    want_close: bool,
    logo: Option<egui::TextureHandle>,
    mesh_filter: String,
    /// The selection came from a click in the 3D view: scroll the parts list to it.
    scroll_to_sel: bool,
    export_open: bool,
    export_fmt: export::Format,
    export_opt: export::Options,
    /// The file the export options were set up for.
    export_opt_for: Option<PathBuf>,
    export_visible_only: bool,
    export_rx: Option<mpsc::Receiver<Result<export::Report, String>>>,
    /// Open the export window as soon as the next file has loaded ("Convert a file").
    convert_after_load: bool,
    notice: Option<(String, bool, Instant)>,
    /// Show the model's textures.
    textures_on: bool,
    /// Right panel tab: 0 = info, 1 = lighting, 2 = shading.
    tab: u8,
    /// Draw glass / see-through materials transparent.
    transparency_on: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        let (renderer, gl_error) = match cc.gl.as_ref() {
            Some(gl) => match Renderer::new(gl) {
                Ok(r) => (Some(Arc::new(Mutex::new(r))), None),
                Err(e) => (None, Some(e)),
            },
            None => (None, Some("OpenGL is not available on this system.".to_string())),
        };
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, true);
        let mut app = App {
            renderer,
            gl_error,
            model: None,
            stats: Stats::default(),
            mesh_stats: vec![],
            path: None,
            file_size: 0,
            load_ms: 0,
            error: None,
            rx: None,
            loading: false,
            cam: Camera::new(),
            visible: vec![],
            selected: None,
            mode: 0,
            flat: false,
            z_up: false,
            z_up_auto: false,
            dark: true,
            view_rect: egui::Rect::NOTHING,
            want_screenshot: false,
            look: Look::new(),
            want_close: false,
            logo: load_icon().map(|i| {
                let img = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
                cc.egui_ctx.load_texture("app_logo", img, egui::TextureOptions::LINEAR)
            }),
            mesh_filter: String::new(),
            scroll_to_sel: false,
            export_open: false,
            export_fmt: export::Format::Fbx,
            export_opt: export::Options::default(),
            export_opt_for: None,
            export_visible_only: true,
            export_rx: None,
            convert_after_load: false,
            notice: None,
            textures_on: true,
            tab: 0,
            transparency_on: true,
        };
        if let Some(p) = initial {
            app.start_load(&cc.egui_ctx, p);
        }
        app
    }

    fn start_load(&mut self, ctx: &egui::Context, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.loading = true;
        self.error = None;
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let p2 = path.clone();
            let result = std::panic::catch_unwind(move || loaders::load(&p2))
                .unwrap_or_else(|_| Err("The file parser crashed. The file may be corrupt.".to_string()));
            let _ = tx.send((path, result, t.elapsed().as_millis()));
            ctx2.request_repaint();
        });
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        let mut exts: Vec<&str> = loaders::SUPPORTED.to_vec();
        exts.extend_from_slice(loaders::PLANNED);
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("3D models", &exts)
            .add_filter("All files", &["*"])
            .pick_file()
        {
            self.start_load(ctx, p);
        }
    }

    fn load_matcap(&mut self, frame: &eframe::Frame) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Matcap image", &["png", "jpg", "jpeg"])
            .pick_file()
        else {
            return;
        };
        match image::open(&path) {
            Ok(img) => {
                let img = img.to_rgba8();
                let (w, h) = img.dimensions();
                // Keep textures small and square-ish friendly.
                let img = if w.max(h) > 1024 {
                    let k = 1024.0 / w.max(h) as f32;
                    image::imageops::resize(
                        &img,
                        ((w as f32 * k) as u32).max(1),
                        ((h as f32 * k) as u32).max(1),
                        image::imageops::FilterType::Triangle,
                    )
                } else {
                    img
                };
                let (w, h) = img.dimensions();
                if let (Some(gl), Some(r)) = (frame.gl(), self.renderer.as_ref()) {
                    r.lock().unwrap().set_matcap(gl, img.as_raw(), w, h);
                    let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("custom").to_string();
                    self.look.custom_name = Some(name);
                    self.look.matcap = look::MATCAPS.len();
                    self.look.shader = 3;
                }
            }
            Err(e) => self.error = Some(format!("Could not load matcap image: {e}")),
        }
    }

    /// Returns to the home page: frees the model and its GPU buffers.
    fn close_model(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if let (Some(gl), Some(r)) = (frame.gl(), self.renderer.as_ref()) {
            if let Ok(mut r) = r.lock() {
                r.clear(gl);
            }
        }
        self.model = None;
        self.stats = Stats::default();
        self.mesh_stats.clear();
        self.visible.clear();
        self.selected = None;
        self.path = None;
        self.error = None;
        self.loading = false;
        self.rx = None;
        self.file_size = 0;
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("3D Viewer".to_string()));
    }

    fn model_matrix(&self) -> Mat4 {
        if self.z_up {
            Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
        } else {
            Mat4::IDENTITY
        }
    }

    fn fit(&mut self) {
        let Some(model) = self.model.as_ref() else { return };
        // Frame what is actually shown; hidden meshes are ignored unless everything is hidden.
        let mut shown: Option<model::Bounds> = None;
        for (i, m) in model.meshes.iter().enumerate() {
            if self.visible.get(i).copied().unwrap_or(true) {
                if let Some(b) = model::mesh_bounds(m) {
                    shown = Some(match shown {
                        None => b,
                        Some(a) => model::Bounds { min: a.min.min(b.min), max: a.max.max(b.max) },
                    });
                }
            }
        }
        let Some(b) = shown.or_else(|| model.bounds()) else { return };
        let mm = self.model_matrix();
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for i in 0..8 {
            let c = Vec3::new(
                if i & 1 == 0 { b.min.x } else { b.max.x },
                if i & 2 == 0 { b.min.y } else { b.max.y },
                if i & 4 == 0 { b.min.z } else { b.max.z },
            );
            let w = mm.transform_point3(c);
            min = min.min(w);
            max = max.max(w);
        }
        self.cam.target = (min + max) * 0.5;
        self.cam.radius = ((max - min).length() * 0.5).max(1e-6);
        self.cam.dist = self.cam.radius / (FOV_Y * 0.5).sin() * 1.15;
    }

    fn finish_load(&mut self, ctx: &egui::Context, frame: &eframe::Frame, path: PathBuf, model: Model, ms: u128) {
        if let (Some(gl), Some(r)) = (frame.gl(), self.renderer.as_ref()) {
            r.lock().unwrap().upload(gl, &model);
        }
        self.stats = model.stats();
        self.mesh_stats = model.meshes.iter().map(mesh_stats).collect();
        self.visible = model.meshes.iter().map(|m| !m.hidden).collect();
        // CAD files (STEP, IGES, BREP, FreeCAD) are Z-up by convention: stand them upright.
        if loaders::is_cad(&path) {
            if !self.z_up {
                self.z_up = true;
                self.z_up_auto = true;
            }
        } else if self.z_up_auto {
            self.z_up = false;
            self.z_up_auto = false;
        }
        self.selected = None;
        // Meshes without stored normals look better flat-shaded (typical for STL/CAD).
        self.flat = model.meshes.iter().any(|m| m.normals.is_empty());
        self.file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.load_ms = ms;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("model").to_string();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{name} - 3D Viewer")));
        self.path = Some(path);
        self.model = Some(model);
        self.mesh_filter.clear();
        self.fit();
        if std::mem::take(&mut self.convert_after_load) {
            self.export_open = true;
        }
    }

    fn poll_loader(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(rx) = &self.rx else { return };
        if let Ok((path, result, ms)) = rx.try_recv() {
            self.rx = None;
            self.loading = false;
            match result {
                Ok(m) => self.finish_load(ctx, frame, path, m, ms),
                Err(e) => {
                    self.convert_after_load = false;
                    self.error = Some(format!("{}: {e}", path.display()));
                }
            }
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(p) = dropped.into_iter().find_map(|f| f.path) {
            self.start_load(ctx, p);
        }
        let (open, fit, wire) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(Key::O),
                i.key_pressed(Key::F) && !i.modifiers.command,
                i.key_pressed(Key::W) && !i.modifiers.command,
            )
        });
        if open {
            self.open_dialog(ctx);
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::E)) && self.model.is_some() {
            self.export_open = true;
        }
        if self.export_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.export_open = false;
            return;
        }
        let close = ctx.input(|i| i.key_pressed(Key::Escape) || (i.modifiers.command && i.key_pressed(Key::W)));
        if close && self.model.is_some() && !ctx.wants_keyboard_input() {
            self.want_close = true;
        }
        if fit && !ctx.wants_keyboard_input() {
            self.fit();
        }
        if wire && !ctx.wants_keyboard_input() {
            self.mode = (self.mode + 1) % 3;
        }
        let (zkey, tkey) = ctx.input(|i| (i.key_pressed(Key::Z) && !i.modifiers.command, i.key_pressed(Key::T) && !i.modifiers.command));
        if self.model.is_some() && !ctx.wants_keyboard_input() {
            if zkey {
                self.z_up = !self.z_up;
                self.z_up_auto = false;
                self.fit();
            }
            if tkey {
                self.textures_on = !self.textures_on;
            }
        }
        // Screenshot result
        let shots: Vec<_> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
                .collect()
        });
        for img in shots {
            let ppp = ctx.pixels_per_point();
            let region = img.region(&self.view_rect, Some(ppp));
            let rgba: Vec<u8> = region.pixels.iter().flat_map(|c| c.to_array()).collect();
            let stem = self
                .path
                .as_ref()
                .and_then(|p| p.file_stem())
                .and_then(|s| s.to_str())
                .unwrap_or("model");
            if let Some(out) = rfd::FileDialog::new()
                .set_file_name(format!("{stem}.png"))
                .add_filter("PNG image", &["png"])
                .save_file()
            {
                if let Err(e) = image::save_buffer(
                    &out,
                    &rgba,
                    region.width() as u32,
                    region.height() as u32,
                    image::ColorType::Rgba8,
                ) {
                    self.error = Some(format!("Could not save screenshot: {e}"));
                }
            }
        }
    }

    // ------------------------------------------------------------------ small widgets

    /// Square-ish toolbar button with an icon and an optional label.
    fn tool_btn(ui: &mut egui::Ui, icon: &str, label: Option<&str>, tip: &str, selected: bool, enabled: bool) -> egui::Response {
        let p = theme::pal(ui.visuals().dark_mode);
        let text = match label {
            Some(l) => format!("{icon}  {l}"),
            None => icon.to_string(),
        };
        let size = if label.is_some() { 14.0 } else { 17.0 };
        let color = if selected { Color32::WHITE } else { p.text };
        let btn = egui::Button::new(egui::RichText::new(text).size(size).color(color))
            .fill(if selected { theme::ACCENT } else { Color32::TRANSPARENT })
            .stroke(egui::Stroke::NONE)
            .rounding(egui::Rounding::same(8.0))
            .min_size(egui::vec2(34.0, 32.0));
        ui.add_enabled(enabled, btn).on_hover_text(tip)
    }

    /// A rounded group behind a row of toolbar buttons.
    fn tool_group<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let p = theme::pal(ui.visuals().dark_mode);
        egui::Frame::none()
            .fill(p.card)
            .stroke(egui::Stroke::new(1.0_f32, p.line))
            .rounding(egui::Rounding::same(11.0))
            .inner_margin(egui::Margin::same(3.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.horizontal(add).inner
            })
            .inner
    }

    /// Rounded "card" section used in the side panels.
    fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let p = theme::pal(ui.visuals().dark_mode);
        egui::Frame::none()
            .fill(p.card)
            .stroke(egui::Stroke::new(1.0_f32, p.line))
            .rounding(egui::Rounding::same(12.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui)
            })
            .inner
    }

    fn card_title(ui: &mut egui::Ui, icon: &str, title: &str) {
        let p = theme::pal(ui.visuals().dark_mode);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(icon).size(16.0).color(theme::ACCENT));
            ui.label(egui::RichText::new(title).size(14.5).strong().color(p.text));
        });
        ui.add_space(2.0);
    }

    // ------------------------------------------------------------------ top bar

    fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);
        let has = self.model.is_some();
        let wide = ui.available_width() > 1180.0;
        ui.horizontal(|ui| {
            if let Some(t) = &self.logo {
                ui.add(egui::Image::new((t.id(), egui::vec2(26.0, 26.0))));
            }
            ui.label(egui::RichText::new("3D Viewer").size(16.5).strong().color(p.text));
            ui.add_space(10.0);

            Self::tool_group(ui, |ui| {
                let open = egui::Button::new(egui::RichText::new(format!("{}  Open", ic::FOLDER_OPEN)).color(Color32::WHITE).strong())
                    .fill(theme::ACCENT)
                    .rounding(egui::Rounding::same(8.0))
                    .min_size(egui::vec2(34.0, 32.0));
                if ui.add(open).on_hover_text("Open a 3D file (Ctrl+O)").clicked() {
                    self.open_dialog(ctx);
                }
                if Self::tool_btn(ui, ic::EXPORT, Some("Export"), "Convert / export to OBJ, FBX, GLB, STL or PLY (Ctrl+E)", false, has).clicked() {
                    self.export_open = true;
                }
                if Self::tool_btn(ui, ic::X, None, "Close model (Esc)", false, has).clicked() {
                    self.want_close = true;
                }
            });

            Self::tool_group(ui, |ui| {
                if Self::tool_btn(ui, ic::CORNERS_OUT, None, "Fit to view (F, or double-click)", false, has).clicked() {
                    self.fit();
                }
                let modes = [(0u8, ic::CUBE, "Solid"), (2, ic::POLYGON, "Solid + edges"), (1, ic::CUBE_TRANSPARENT, "Wireframe")];
                for (m, icon, name) in modes {
                    let label = if wide { Some(name) } else { None };
                    if Self::tool_btn(ui, icon, label, &format!("{name} (W cycles)"), self.mode == m, has).clicked() {
                        self.mode = m;
                    }
                }
            });

            Self::tool_group(ui, |ui| {
                if Self::tool_btn(ui, ic::ARROW_FAT_LINE_UP, Some("Z-up"), "Z-up model: stand up files made with Z as the up axis (CAD, 3ds Max, some STL)  (Z)", self.z_up, has)
                    .clicked()
                {
                    self.z_up = !self.z_up;
                    self.z_up_auto = false;
                    self.fit();
                }
                let has_tex = self.model.as_ref().is_some_and(|m| !m.textures.is_empty());
                let tip = if has_tex { "Show textures (T)" } else { "This model has no textures" };
                if Self::tool_btn(ui, ic::IMAGE, None, tip, self.textures_on && has_tex, has_tex).clicked() {
                    self.textures_on = !self.textures_on;
                }
            });

            Self::tool_group(ui, |ui| {
                ui.add_enabled_ui(has, |ui| {
                    ui.label(egui::RichText::new(ic::PALETTE).size(17.0).color(p.muted));
                    egui::ComboBox::from_id_salt("toolbar_shader")
                        .selected_text(SHADERS[self.look.shader as usize])
                        .width(96.0)
                        .show_ui(ui, |ui| {
                            for (i, n) in SHADERS.iter().enumerate() {
                                ui.selectable_value(&mut self.look.shader, i as u8, *n);
                            }
                        });
                });
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (icon, tip) = if self.dark { (ic::SUN, "Light theme") } else { (ic::MOON, "Dark theme") };
                if Self::tool_btn(ui, icon, None, tip, false, true).clicked() {
                    self.dark = !self.dark;
                    theme::apply(ctx, self.dark);
                }
                if Self::tool_btn(ui, ic::CAMERA, None, "Save the view as a PNG image", false, has).clicked() {
                    self.want_screenshot = true;
                }
                if let Some(path) = &self.path {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    let fmt = self.model.as_ref().map(|m| m.format.clone()).unwrap_or_default();
                    egui::Frame::none()
                        .fill(p.accent_soft)
                        .rounding(egui::Rounding::same(20.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(format!("{}  {}   {}", ic::FILE, name, fmt)).size(13.0).color(p.text));
                        })
                        .response
                        .on_hover_text(path.display().to_string());
                }
            });
        });
    }

    // ------------------------------------------------------------------ left panel: parts

    fn mesh_panel(&mut self, ui: &mut egui::Ui) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);
        let Some(model) = &self.model else { return };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(ic::STACK).size(17.0).color(theme::ACCENT));
            ui.label(egui::RichText::new("Parts").size(15.0).strong().color(p.text));
            egui::Frame::none()
                .fill(p.accent_soft)
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(7.0, 1.0))
                .show(ui, |ui| ui.label(egui::RichText::new(model.meshes.len().to_string()).size(12.0).color(p.text)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if Self::tool_btn(ui, ic::EYE_SLASH, None, "Hide all", false, true).clicked() {
                    self.visible.iter_mut().for_each(|v| *v = false);
                }
                if Self::tool_btn(ui, ic::EYE, None, "Show all", false, true).clicked() {
                    self.visible.iter_mut().for_each(|v| *v = true);
                }
            });
        });
        ui.add_space(2.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.mesh_filter)
                .hint_text(format!("{}  Search parts", ic::MAGNIFYING_GLASS))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);

        let filter = self.mesh_filter.to_lowercase();
        let mut toggle_vis: Option<usize> = None;
        let mut select: Option<Option<usize>> = None;
        let scroll_to = std::mem::take(&mut self.scroll_to_sel);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, m) in model.meshes.iter().enumerate() {
                if !filter.is_empty() && !m.name.to_lowercase().contains(&filter) {
                    continue;
                }
                let sel = self.selected == Some(i);
                let vis = self.visible.get(i).copied().unwrap_or(true);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
                let painter = ui.painter_at(rect);
                if sel {
                    painter.rect_filled(rect, 8.0, p.accent_soft);
                    painter.rect_stroke(rect.shrink(0.5), 8.0, egui::Stroke::new(1.0_f32, theme::ACCENT));
                } else if resp.hovered() {
                    painter.rect_filled(rect, 8.0, p.card_hi);
                }
                // eye toggle
                let eye_rect = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 3.0), egui::vec2(24.0, 24.0));
                let eye = ui.interact(eye_rect, ui.id().with(("eye", i)), Sense::click()).on_hover_text(if vis { "Hide" } else { "Show" });
                if eye.hovered() {
                    painter.rect_filled(eye_rect, 6.0, p.card_hi);
                }
                painter.text(
                    eye_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    if vis { ic::EYE } else { ic::EYE_SLASH },
                    egui::FontId::proportional(15.0),
                    if vis { p.muted } else { p.faint },
                );
                // colour swatch + name
                let c = m.color.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8);
                painter.circle_filled(egui::pos2(rect.min.x + 38.0, rect.center().y), 4.5, Color32::from_rgb(c[0], c[1], c[2]));
                let tri = fmt_int(m.triangle_count());
                let tri_w = 8.0 + tri.len() as f32 * 6.6;
                let name_clip = egui::Rect::from_min_max(egui::pos2(rect.min.x + 50.0, rect.min.y), egui::pos2(rect.max.x - tri_w - 6.0, rect.max.y));
                painter.with_clip_rect(name_clip).text(
                    egui::pos2(name_clip.min.x, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &m.name,
                    egui::FontId::proportional(13.5),
                    if vis { p.text } else { p.faint },
                );
                painter.text(
                    egui::pos2(rect.max.x - 8.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    tri,
                    egui::FontId::proportional(11.5),
                    p.faint,
                );
                if eye.clicked() {
                    toggle_vis = Some(i);
                } else if resp.on_hover_text(format!("{}\n{} triangles", m.name, fmt_int(m.triangle_count()))).clicked() {
                    select = Some(if sel { None } else { Some(i) });
                }
                if sel && scroll_to {
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }
            }
        });
        if let Some(i) = toggle_vis {
            if let Some(v) = self.visible.get_mut(i) {
                *v = !*v;
            }
        }
        if let Some(s) = select {
            self.selected = s;
        }
    }

    // ------------------------------------------------------------------ right panel: details

    fn stat_tiles(ui: &mut egui::Ui, s: &Stats, parts: Option<usize>) {
        use theme::icon as ic;
        let p = theme::pal(ui.visuals().dark_mode);
        let mut items: Vec<(&str, &str, String)> = vec![
            (ic::DOTS_NINE, "Vertices", fmt_int(s.vertices)),
            (ic::TRIANGLE, "Triangles", fmt_int(s.triangles)),
        ];
        if let Some(n) = parts {
            items.push((ic::STACK, "Parts", fmt_int(n)));
        }
        items.push((ic::RULER, "Size X", fmt_f(s.size[0] as f64)));
        items.push((ic::RULER, "Size Y", fmt_f(s.size[1] as f64)));
        items.push((ic::RULER, "Size Z", fmt_f(s.size[2] as f64)));
        items.push((ic::CUBE, "Volume", fmt_f(s.volume.abs())));
        items.push((ic::SQUARES_FOUR, "Surface", fmt_f(s.surface)));
        let w = ((ui.available_width() - 6.0) / 2.0).max(60.0);
        egui::Grid::new(ui.next_auto_id()).num_columns(2).spacing([6.0, 6.0]).show(ui, |ui| {
            for (k, (icon, label, value)) in items.iter().enumerate() {
                egui::Frame::none()
                    .fill(p.card_hi)
                    .rounding(egui::Rounding::same(9.0))
                    .inner_margin(egui::Margin::symmetric(9.0, 6.0))
                    .show(ui, |ui| {
                        ui.set_width(w - 18.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(egui::RichText::new(format!("{icon} {label}")).size(11.5).color(p.muted));
                            ui.label(egui::RichText::new(value).size(15.0).strong().color(p.text));
                        });
                    });
                if k % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    }

    /// Tab strip at the top of the right panel.
    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);
        let tabs = [(0u8, ic::INFO, "Info"), (1, ic::SUN_HORIZON, "Lighting"), (2, ic::PAINT_BRUSH, "Shading")];
        egui::Frame::none()
            .fill(p.card)
            .stroke(egui::Stroke::new(1.0_f32, p.line))
            .rounding(egui::Rounding::same(12.0))
            .inner_margin(egui::Margin::same(4.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.columns(3, |cols| {
                    for (k, (id, icon, name)) in tabs.iter().enumerate() {
                        let ui = &mut cols[k];
                        let sel = self.tab == *id;
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), Sense::click());
                        let fill = if sel {
                            theme::ACCENT
                        } else if resp.hovered() {
                            p.card_hi
                        } else {
                            Color32::TRANSPARENT
                        };
                        ui.painter().rect_filled(r, 9.0, fill);
                        let col = if sel { Color32::WHITE } else { p.muted };
                        ui.painter().text(r.center() - egui::vec2(0.0, 8.0), egui::Align2::CENTER_CENTER, *icon, egui::FontId::proportional(18.0), col);
                        ui.painter().text(r.center() + egui::vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, *name, egui::FontId::proportional(11.5), col);
                        if resp.clicked() {
                            self.tab = *id;
                        }
                    }
                });
            });
    }

    fn details_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.model.is_none() {
            return;
        }
        self.tab_strip(ui);
        ui.add_space(8.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
            1 => self.lighting_tab(ui),
            2 => self.shading_tab(ui, ctx),
            _ => self.info_tab(ui),
        });
    }

    fn info_tab(&mut self, ui: &mut egui::Ui) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);
        let model = self.model.as_ref().unwrap();
        Self::card(ui, |ui| {
            Self::card_title(ui, ic::INFO, "Model");
            Self::stat_tiles(ui, &self.stats, Some(model.meshes.len()));
            ui.label(egui::RichText::new("Volume is only meaningful for closed (watertight) meshes.").size(11.5).color(p.faint));
        });
        if let Some(i) = self.selected {
            ui.add_space(8.0);
            Self::card(ui, |ui| {
                Self::card_title(ui, ic::CURSOR_CLICK, "Selected part");
                ui.label(egui::RichText::new(&model.meshes[i].name).size(13.5).color(p.text));
                ui.add_space(2.0);
                Self::stat_tiles(ui, &self.mesh_stats[i], None);
                if let Some((mn, mx)) = self.mesh_stats[i].bounds {
                    ui.label(
                        egui::RichText::new(format!("Min ({:.2}, {:.2}, {:.2})\nMax ({:.2}, {:.2}, {:.2})", mn.x, mn.y, mn.z, mx.x, mx.y, mx.z))
                            .size(11.5)
                            .color(p.faint),
                    );
                }
            });
        }
        ui.add_space(8.0);
        Self::card(ui, |ui| {
            Self::card_title(ui, ic::FILE, "File");
            egui::Grid::new("file").num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, k: &str, v: String| {
                    ui.label(egui::RichText::new(k).color(p.muted));
                    ui.label(egui::RichText::new(v).color(p.text));
                    ui.end_row();
                };
                if let Some(path) = &self.path {
                    row(ui, "Name", path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string());
                }
                row(ui, "Format", model.format.clone());
                row(ui, "File size", fmt_bytes(self.file_size));
                row(ui, "Load time", format!("{} ms", self.load_ms));
            });
            if let Some(path) = &self.path {
                ui.label(egui::RichText::new(path.display().to_string()).size(11.5).color(p.faint));
            }
        });
        if !model.materials.is_empty() {
            ui.add_space(8.0);
            Self::card(ui, |ui| {
                Self::card_title(ui, ic::DROP, &format!("Materials ({})", model.materials.len()));
                for mat in &model.materials {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
                        let c = mat.color.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8);
                        ui.painter().rect_filled(r, 4.0, Color32::from_rgb(c[0], c[1], c[2]));
                        ui.label(egui::RichText::new(&mat.name).color(p.text));
                    });
                }
            });
        }
        if !model.textures.is_empty() || !model.missing_textures.is_empty() {
            ui.add_space(8.0);
            Self::card(ui, |ui| {
                Self::card_title(ui, ic::IMAGE, &format!("Textures ({})", model.textures.len()));
                for t in &model.textures {
                    ui.horizontal(|ui| {
                        let name = std::path::Path::new(&t.name).file_name().and_then(|n| n.to_str()).unwrap_or(&t.name);
                        ui.label(egui::RichText::new(name).color(p.text)).on_hover_text(&t.name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(format!("{}×{}", t.width, t.height)).size(11.5).color(p.faint));
                        });
                    });
                }
                if !model.missing_textures.is_empty() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(format!("{}  Not found ({})", ic::WARNING, model.missing_textures.len())).color(theme::ERR));
                    for m in &model.missing_textures {
                        ui.label(egui::RichText::new(m).size(11.5).color(p.muted));
                    }
                    ui.label(
                        egui::RichText::new("Put the images next to the model file (or in a \"textures\" folder) and open it again.")
                            .size(11.5)
                            .color(p.faint),
                    );
                }
            });
        }
    }

    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);
        let lit = matches!(self.look.shader, 0..=2);
        Self::card(ui, |ui| {
            Self::card_title(ui, ic::SUN_HORIZON, "Environment");
            ui.label(egui::RichText::new("Pick a lighting theme").size(11.5).color(p.faint));
            ui.add_space(4.0);
            self.look.themes_ui(ui, (p.view_top, p.view_bottom), theme::ACCENT, p.muted);
            ui.horizontal(|ui| {
                if ui.button(format!("{}  Save settings", ic::FLOPPY_DISK)).on_hover_text("Save the lighting and shading settings to a file").clicked() {
                    self.save_look();
                }
                if ui.button(format!("{}  Load", ic::FOLDER_SIMPLE)).on_hover_text("Load settings saved before").clicked() {
                    self.load_look();
                }
            });
        });
        ui.add_space(8.0);
        Self::card(ui, |ui| {
            Self::card_title(ui, ic::LIGHTBULB, "Light rotation");
            if !lit {
                ui.label(egui::RichText::new(format!("The {} shader does not use the light.", SHADERS[self.look.shader as usize])).size(11.5).color(p.faint));
            }
            ui.add_enabled_ui(lit, |ui| {
                self.look.dial_ui(ui, p.card_hi, p.faint.gamma_multiply(0.5), theme::ACCENT, p.faint);
                ui.add_space(6.0);
                self.look.light_ui(ui);
                ui.horizontal(|ui| {
                    if ui.small_button(format!("{} Reset", ic::ARROW_COUNTER_CLOCKWISE)).clicked() {
                        self.look.reset_light();
                    }
                    ui.label(egui::RichText::new("Shift + drag in the view also moves it").size(11.0).color(p.faint));
                });
            });
        });
    }

    fn shading_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);
        Self::card(ui, |ui| {
            Self::card_title(ui, ic::PALETTE, "Shader & material");
            self.look.shading_ui(ui);
        });
        ui.add_space(8.0);
        Self::card(ui, |ui| {
            Self::card_title(ui, ic::SLIDERS, "Display");
            let has_tex = self.model.as_ref().is_some_and(|m| !m.textures.is_empty());
            ui.add_enabled(has_tex, egui::Checkbox::new(&mut self.textures_on, "Show textures  (T)"));
            let has_glass = self.model.as_ref().is_some_and(|m| m.meshes.iter().any(|x| x.opacity < 1.0));
            ui.add_enabled(has_glass, egui::Checkbox::new(&mut self.transparency_on, "See-through glass"))
                .on_hover_text("Glass and other transparent materials are drawn see-through");
            ui.checkbox(&mut self.flat, "Flat shading");
            if ui.checkbox(&mut self.z_up, "Z-up model  (Z)").changed() {
                self.z_up_auto = false;
                self.fit();
            }
            #[cfg(any(feature = "cad", feature = "cad-system"))]
            {
                let names = ["Draft", "Normal", "Fine"];
                let mut q = loaders::cad::quality();
                ui.horizontal(|ui| {
                    ui.label("CAD detail");
                    egui::ComboBox::from_id_salt("cad_q").selected_text(names[q as usize]).show_ui(ui, |ui| {
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut q, i as u8, *n);
                        }
                    });
                });
                if q != loaders::cad::quality() {
                    loaders::cad::set_quality(q);
                    if let Some(path) = self.path.clone() {
                        if loaders::is_cad(&path) {
                            self.start_load(ctx, path);
                        }
                    }
                }
            }
            #[cfg(not(any(feature = "cad", feature = "cad-system")))]
            let _ = ctx;
        });
        ui.add_space(8.0);
        Self::card(ui, |ui| {
            Self::card_title(ui, ic::IMAGE_SQUARE, "Background");
            self.look.background_ui(ui);
            ui.label(egui::RichText::new("Theme = the background of the lighting theme.").size(11.5).color(p.faint));
        });
    }

    fn save_look(&mut self) {
        let Some(path) = rfd::FileDialog::new().set_file_name("3dviewer-look.json").add_filter("3D Viewer settings", &["json"]).save_file() else {
            return;
        };
        self.notice = Some(match std::fs::write(&path, self.look.to_json()) {
            Ok(()) => (format!("Settings saved to {}", path.display()), false, Instant::now()),
            Err(e) => (format!("Could not save settings: {e}"), true, Instant::now()),
        });
    }

    fn load_look(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("3D Viewer settings", &["json"]).pick_file() else { return };
        let r = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| self.look.from_json(&t));
        self.notice = Some(match r {
            Ok(()) => ("Settings loaded".to_string(), false, Instant::now()),
            Err(e) => (e, true, Instant::now()),
        });
    }

    // ------------------------------------------------------------------ viewport

    /// Finds the visible part under a screen position (nearest hit along the camera ray).
    fn pick(&self, rect: egui::Rect, pos: egui::Pos2, mvp: Mat4) -> Option<usize> {
        let model = self.model.as_ref()?;
        let ndc_x = (pos.x - rect.left()) / rect.width() * 2.0 - 1.0;
        let ndc_y = 1.0 - (pos.y - rect.top()) / rect.height() * 2.0;
        let inv = mvp.inverse();
        let o = inv.project_point3(Vec3::new(ndc_x, ndc_y, -1.0));
        let far = inv.project_point3(Vec3::new(ndc_x, ndc_y, 1.0));
        let d = far - o;
        let mut best: Option<(f32, usize)> = None;
        for (i, m) in model.meshes.iter().enumerate() {
            if !self.visible.get(i).copied().unwrap_or(true) {
                continue;
            }
            if let Some(b) = model::mesh_bounds(m) {
                if !ray_hits_box(o, d, b.min, b.max) {
                    continue;
                }
            }
            for t in m.indices.chunks_exact(3) {
                let a = Vec3::from(m.positions[t[0] as usize]);
                let b = Vec3::from(m.positions[t[1] as usize]);
                let c = Vec3::from(m.positions[t[2] as usize]);
                if let Some(s) = ray_triangle(o, d, a, b, c) {
                    if best.map_or(true, |(bs, _)| s < bs) {
                        best = Some((s, i));
                    }
                }
            }
        }
        best.map(|(_, i)| i)
    }

    fn viewport(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);
        let rect = ui.available_rect_before_wrap();
        self.view_rect = rect;
        if self.look.bg_custom {
            let c = self.look.bg.map(|x| (x * 255.0) as u8);
            ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(c[0], c[1], c[2]));
        } else {
            // soft vertical gradient (the lighting theme's, or the app's)
            let (top, bottom) = match self.look.bg_grad {
                Some((a, b)) => (Color32::from_rgb(a[0], a[1], a[2]), Color32::from_rgb(b[0], b[1], b[2])),
                None => (p.view_top, p.view_bottom),
            };
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rect.left_top(), top);
            mesh.colored_vertex(rect.right_top(), top);
            mesh.colored_vertex(rect.right_bottom(), bottom);
            mesh.colored_vertex(rect.left_bottom(), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(egui::Shape::mesh(mesh));
        }
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());

        if self.model.is_none() {
            self.empty_state(ui, rect, ctx);
            return;
        }
        let Some(renderer) = self.renderer.clone() else { return };

        // Camera interaction
        let d = resp.drag_delta();
        let shift = ctx.input(|i| i.modifiers.shift);
        if resp.dragged_by(PointerButton::Primary) && shift {
            self.look.rotate_light(d.x, d.y);
        } else if resp.dragged_by(PointerButton::Primary) {
            self.cam.yaw -= d.x * 0.008;
            self.cam.pitch = (self.cam.pitch + d.y * 0.008).clamp(-1.55, 1.55);
        } else if resp.dragged_by(PointerButton::Secondary) || resp.dragged_by(PointerButton::Middle) {
            let inv = self.cam.view().inverse();
            let right = inv.x_axis.truncate();
            let up = inv.y_axis.truncate();
            let k = self.cam.dist * 2.0 * (FOV_Y * 0.5).tan() / rect.height().max(1.0);
            self.cam.target += (-right * d.x + up * d.y) * k;
        }
        if resp.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.cam.dist = (self.cam.dist * (1.0 - scroll * 0.0016)).clamp(self.cam.radius * 0.02, self.cam.radius * 80.0);
            }
        }

        let aspect = (rect.width() / rect.height().max(1.0)).max(0.01);
        let r = self.cam.radius;
        let near = (self.cam.dist - r * 1.5).max(r * 0.01);
        let far = self.cam.dist + r * 3.0;
        let proj = Mat4::perspective_rh_gl(FOV_Y, aspect, near, far);
        let view = self.cam.view();
        let model_m = self.model_matrix();
        let mvp = proj * view * model_m;

        if resp.double_clicked() {
            self.fit();
        } else if resp.clicked() {
            // Click selects the part under the cursor (and highlights it in the parts list).
            if let Some(pos) = resp.interact_pointer_pos() {
                let hit = self.pick(rect, pos, mvp);
                if hit.is_some() && hit != self.selected {
                    self.scroll_to_sel = true;
                }
                self.selected = hit;
            }
        }

        let params = DrawParams {
            mvp,
            view_model: view * model_m,
            flat: self.flat,
            mode: self.mode,
            visible: self.visible.clone(),
            selected: self.selected,
            style: self.look.style(view),
            textures: self.textures_on,
            transparency: self.transparency_on,
        };
        let cb = egui_glow::CallbackFn::new(move |_info, painter| {
            if let Ok(r) = renderer.lock() {
                r.draw(painter.gl(), &params);
            }
        });
        ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });

        // Selected part chip (top-left)
        if let (Some(i), Some(model)) = (self.selected, self.model.as_ref()) {
            let name = model.meshes[i].name.clone();
            let area = egui::Area::new(egui::Id::new("sel_chip")).fixed_pos(rect.left_top() + egui::vec2(12.0, 12.0)).order(egui::Order::Foreground);
            area.show(ctx, |ui| {
                egui::Frame::none()
                    .fill(p.card)
                    .stroke(egui::Stroke::new(1.0_f32, theme::ACCENT))
                    .rounding(egui::Rounding::same(18.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(ic::CURSOR_CLICK).color(theme::ACCENT));
                            ui.label(egui::RichText::new(name).color(p.text).size(13.0));
                            if ui.add(egui::Button::new(egui::RichText::new(ic::X).size(12.0)).frame(false)).on_hover_text("Deselect").clicked() {
                                self.selected = None;
                            }
                        });
                    });
            });
        }

        // Orientation gizmo (bottom-right)
        let center = rect.right_bottom() + egui::vec2(-46.0, -46.0);
        let rot = glam::Mat3::from_mat4(view * model_m);
        let mut axes = [(Vec3::X, "X", Color32::from_rgb(235, 87, 87)), (Vec3::Y, "Y", Color32::from_rgb(110, 200, 90)), (Vec3::Z, "Z", Color32::from_rgb(80, 140, 250))]
            .map(|(a, n, c)| (rot * a, n, c));
        axes.sort_by(|a, b| a.0.z.partial_cmp(&b.0.z).unwrap_or(std::cmp::Ordering::Equal));
        let painter = ui.painter_at(rect);
        painter.circle_filled(center, 36.0, Color32::from_black_alpha(if self.dark { 60 } else { 18 }));
        for (v, n, c) in axes {
            let tip = center + egui::vec2(v.x, -v.y) * 26.0;
            painter.line_segment([center, tip], egui::Stroke::new(2.5_f32, c));
            painter.circle_filled(tip, 8.0, c);
            painter.text(tip, egui::Align2::CENTER_CENTER, n, egui::FontId::proportional(10.5), Color32::WHITE);
        }

        // Hint (bottom-left)
        painter.text(
            rect.left_bottom() + egui::vec2(12.0, -10.0),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{}  Click: select   Drag: orbit   Shift+drag: light   Right-drag: pan   Wheel: zoom   Double-click: fit",
                ic::MOUSE
            ),
            egui::FontId::proportional(12.0),
            p.faint,
        );
        if self.want_screenshot {
            self.want_screenshot = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
    }

    // ------------------------------------------------------------------ home screen

    fn empty_state(&mut self, ui: &mut egui::Ui, rect: egui::Rect, ctx: &egui::Context) {
        use theme::icon as ic;
        let p = theme::pal(self.dark);

        let card_w = 620.0_f32.min((rect.width() - 48.0).max(280.0));
        let card_h = 520.0_f32.min((rect.height() - 60.0).max(300.0));
        let card = egui::Rect::from_center_size(rect.center() + egui::vec2(0.0, -10.0), egui::vec2(card_w, card_h));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(card));
        child.vertical_centered(|ui| {
            if let Some(t) = &self.logo {
                ui.add(egui::Image::new((t.id(), egui::vec2(64.0, 64.0))));
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("3D Viewer").size(36.0).strong().color(p.text));
            ui.label(egui::RichText::new("View, inspect and convert 3D models. Fully offline.").size(15.0).color(p.muted));
            ui.add_space(18.0);

            // Drop zone
            let (zone, _) = ui.allocate_exact_size(egui::vec2(card_w, 190.0), Sense::hover());
            let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
            let border = if hovering { theme::ACCENT } else { p.line };
            ui.painter().rect(zone, 18.0, p.card, egui::Stroke::new(1.5_f32, border));
            // dashed inner outline
            let inner = zone.shrink(10.0);
            let dash = egui::Shape::dashed_line(
                &[inner.left_top(), inner.right_top(), inner.right_bottom(), inner.left_bottom(), inner.left_top()],
                egui::Stroke::new(1.2_f32, if hovering { theme::ACCENT } else { p.faint }),
                7.0,
                5.0,
            );
            ui.painter().extend(dash);
            if self.loading {
                ui.painter().text(zone.center(), egui::Align2::CENTER_CENTER, format!("{}  Loading…", ic::SPINNER), egui::FontId::proportional(20.0), p.text);
                ctx.request_repaint();
            } else {
                ui.painter().text(zone.center() + egui::vec2(0.0, -52.0), egui::Align2::CENTER_CENTER, ic::UPLOAD_SIMPLE, egui::FontId::proportional(34.0), theme::ACCENT);
                ui.painter().text(zone.center() + egui::vec2(0.0, -16.0), egui::Align2::CENTER_CENTER, "Drop a 3D file here", egui::FontId::proportional(19.0), p.text);
                let bw = 158.0;
                let open = egui::Button::new(egui::RichText::new(format!("{}  Open file", ic::FOLDER_OPEN)).color(Color32::WHITE).strong())
                    .fill(theme::ACCENT)
                    .rounding(egui::Rounding::same(10.0));
                let row = egui::Rect::from_center_size(zone.center() + egui::vec2(0.0, 34.0), egui::vec2(bw * 2.0 + 10.0, 36.0));
                let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
                bui.spacing_mut().item_spacing.x = 10.0;
                let r = bui.add_sized([bw, 36.0], open);
                if r.on_hover_text("Ctrl+O").clicked() {
                    self.open_dialog(ctx);
                }
                let conv = egui::Button::new(egui::RichText::new(format!("{}  Convert a file", ic::ARROWS_LEFT_RIGHT)).color(p.text))
                    .fill(p.card_hi)
                    .rounding(egui::Rounding::same(10.0));
                let r = bui.add_sized([bw, 36.0], conv);
                if r.on_hover_text("Open a file, then choose OBJ, FBX, GLB, STL or PLY").clicked() {
                    self.convert_after_load = true;
                    self.open_dialog(ctx);
                }
            }

            ui.add_space(18.0);
            // Format chips: measured, packed into rows that fit, each row centred.
            let chips = |ui: &mut egui::Ui, title: &str, items: &[&str]| {
                ui.label(egui::RichText::new(title).size(11.0).color(p.faint));
                ui.add_space(2.0);
                let font = egui::FontId::proportional(12.0);
                let (gap, pad, h) = (5.0, 9.0, 22.0);
                let galleys: Vec<_> = items.iter().map(|e| ui.fonts(|f| f.layout_no_wrap(e.to_string(), font.clone(), p.text))).collect();
                // Balanced rows: as few as fit in the card, with about the same width each.
                let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + pad * 2.0).collect();
                let total_w: f32 = widths.iter().sum::<f32>() + gap * (widths.len() as f32 - 1.0);
                let n_rows = (total_w / card_w).ceil().max(1.0);
                let max_w = (total_w / n_rows + 40.0).min(card_w);
                let mut rows: Vec<Vec<usize>> = vec![vec![]];
                let mut row_w = 0.0;
                for (i, g) in galleys.iter().enumerate() {
                    let w = g.size().x + pad * 2.0;
                    if !rows.last().unwrap().is_empty() && row_w + gap + w > max_w {
                        rows.push(vec![]);
                        row_w = 0.0;
                    }
                    row_w += if rows.last().unwrap().is_empty() { w } else { gap + w };
                    rows.last_mut().unwrap().push(i);
                }
                for row in rows {
                    let total: f32 = row.iter().map(|&i| galleys[i].size().x + pad * 2.0).sum::<f32>() + gap * (row.len() as f32 - 1.0);
                    let (r, _) = ui.allocate_exact_size(egui::vec2(total, h), Sense::hover());
                    let mut x = r.left();
                    for &i in &row {
                        let w = galleys[i].size().x + pad * 2.0;
                        let chip = egui::Rect::from_min_size(egui::pos2(x, r.top()), egui::vec2(w, h));
                        ui.painter().rect_filled(chip, 11.0, p.card_hi);
                        ui.painter().galley(chip.center() - galleys[i].size() / 2.0, galleys[i].clone(), p.text);
                        x += w + gap;
                    }
                    ui.add_space(gap - ui.spacing().item_spacing.y);
                }
                ui.add_space(8.0);
            };
            chips(ui, "OPENS", &["STL", "OBJ", "FBX", "GLB", "GLTF", "PLY", "OFF", "3MF", "AMF", "DAE", "WRL", "3DS", "BIM", "USD", "USDZ"]);
            if loaders::CAD_ENABLED {
                chips(ui, "CAD", &["STEP", "IGES", "BREP", "FCSTD"]);
            }
            chips(ui, "CONVERTS TO", &["OBJ", "FBX", "GLB", "STL", "PLY"]);
        });
        // Credit at the bottom, never on top of the content when the window is short.
        let y = (rect.bottom() - 14.0).max(child.min_rect().bottom() + 26.0);
        ui.painter().text(
            egui::pos2(rect.center().x, y),
            egui::Align2::CENTER_BOTTOM,
            format!("Developed by Azizul Haque Shaon   ·   v{}", env!("CARGO_PKG_VERSION")),
            egui::FontId::proportional(12.5),
            p.faint,
        );
    }

    // ------------------------------------------------------------------ export window

    fn default_unit(&self) -> export::Unit {
        let ext = self.path.as_deref().map(loaders::ext_of).unwrap_or_default();
        match ext.as_str() {
            "step" | "stp" | "iges" | "igs" | "brep" | "brp" | "fcstd" | "stl" | "3mf" | "amf" | "ply" | "off" => export::Unit::Millimeter,
            "gltf" | "glb" | "bim" => export::Unit::Meter,
            _ => export::Unit::Centimeter,
        }
    }

    fn export_window(&mut self, ctx: &egui::Context) {
        use theme::icon as ic;
        if !self.export_open || self.model.is_none() {
            self.export_open = false;
            return;
        }
        let p = theme::pal(self.dark);
        if self.export_opt_for.as_ref() != self.path.as_ref() {
            // New file: reset the options to suit it.
            self.export_opt = export::Options { source_z_up: self.z_up, unit: self.default_unit(), scale: 1.0 };
            self.export_opt_for = self.path.clone();
        }
        let n_visible = self.visible.iter().filter(|v| **v).count();
        let n_all = self.visible.len();
        let mut open = true;
        let mut go = false;
        egui::Window::new(egui::RichText::new(format!("{}  Export / Convert", ic::EXPORT)).strong().size(16.0))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .default_width(440.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(egui::RichText::new("Save the model in a format other 3D programs open.").color(p.muted));
                ui.add_space(6.0);
                for f in export::FORMATS {
                    let sel = self.export_fmt == f;
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), Sense::click());
                    let painter = ui.painter_at(rect);
                    painter.rect(
                        rect,
                        10.0,
                        if sel { p.accent_soft } else if resp.hovered() { p.card_hi } else { Color32::TRANSPARENT },
                        egui::Stroke::new(1.0_f32, if sel { theme::ACCENT } else { p.line }),
                    );
                    painter.text(
                        rect.left_center() + egui::vec2(18.0, 0.0),
                        egui::Align2::CENTER_CENTER,
                        if sel { ic::RADIO_BUTTON } else { ic::CIRCLE },
                        egui::FontId::proportional(16.0),
                        if sel { theme::ACCENT } else { p.faint },
                    );
                    painter.text(rect.left_top() + egui::vec2(36.0, 7.0), egui::Align2::LEFT_TOP, f.title(), egui::FontId::proportional(14.5), p.text);
                    painter.with_clip_rect(rect.shrink(4.0)).text(
                        rect.left_top() + egui::vec2(36.0, 26.0),
                        egui::Align2::LEFT_TOP,
                        f.hint(),
                        egui::FontId::proportional(11.5),
                        p.muted,
                    );
                    if resp.clicked() {
                        self.export_fmt = f;
                    }
                }
                ui.add_space(8.0);
                egui::Grid::new("exp_opts").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label(egui::RichText::new("Parts").color(p.muted));
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.export_visible_only, true, format!("Visible ({n_visible})"));
                        ui.selectable_value(&mut self.export_visible_only, false, format!("All ({n_all})"));
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("Model units").color(p.muted));
                    egui::ComboBox::from_id_salt("exp_unit").selected_text(self.export_opt.unit.label()).show_ui(ui, |ui| {
                        for u in export::UNITS {
                            ui.selectable_value(&mut self.export_opt.unit, u, u.label());
                        }
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("Scale").color(p.muted));
                    ui.add(egui::DragValue::new(&mut self.export_opt.scale).speed(0.01).range(0.000001..=1_000_000.0).max_decimals(6));
                    ui.end_row();
                    ui.label(egui::RichText::new("Up axis").color(p.muted));
                    ui.checkbox(&mut self.export_opt.source_z_up, "Model is Z-up (CAD)");
                    ui.end_row();
                });
                ui.label(
                    egui::RichText::new("The up axis and units are converted for each format, so the model stands upright at the right size after import.")
                        .size(11.5)
                        .color(p.faint),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let busy = self.export_rx.is_some();
                    let btn = egui::Button::new(egui::RichText::new(format!("{}  Export as {}…", ic::DOWNLOAD_SIMPLE, self.export_fmt.ext().to_uppercase())).color(Color32::WHITE).strong())
                        .fill(theme::ACCENT)
                        .rounding(egui::Rounding::same(10.0))
                        .min_size(egui::vec2(180.0, 36.0));
                    if ui.add_enabled(!busy, btn).clicked() {
                        go = true;
                    }
                    if busy {
                        ui.spinner();
                        ui.label("Exporting…");
                    }
                });
            });
        if !open {
            self.export_open = false;
        }
        if go {
            self.start_export(ctx);
        }
    }

    fn start_export(&mut self, ctx: &egui::Context) {
        let Some(model) = &self.model else { return };
        let f = self.export_fmt;
        let stem = self.path.as_ref().and_then(|p| p.file_stem()).and_then(|s| s.to_str()).unwrap_or("model").to_string();
        let mut dlg = rfd::FileDialog::new().set_file_name(format!("{stem}.{}", f.ext())).add_filter(f.title(), &[f.ext()]);
        if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        let Some(mut out) = dlg.save_file() else { return };
        if out.extension().is_none() {
            out.set_extension(f.ext());
        }
        let meshes: Vec<model::Mesh> = model
            .meshes
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.export_visible_only || self.visible.get(*i).copied().unwrap_or(true))
            .map(|(_, m)| m.clone())
            .collect();
        let textures = model.textures.clone();
        let opt = self.export_opt;
        let (tx, rx) = mpsc::channel();
        self.export_rx = Some(rx);
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(move || export::export(&meshes, &textures, &out, f, opt))
                .unwrap_or_else(|_| Err("The exporter crashed.".to_string()));
            let _ = tx.send(r);
            ctx2.request_repaint();
        });
    }

    fn poll_export(&mut self) {
        let Some(rx) = &self.export_rx else { return };
        if let Ok(r) = rx.try_recv() {
            self.export_rx = None;
            match r {
                Ok(rep) => {
                    let name = rep.files[0].file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    let extra = if rep.files.len() > 1 { " (+ .mtl)" } else { "" };
                    self.notice = Some((
                        format!("Saved {name}{extra}: {} parts, {} triangles", rep.meshes, fmt_int(rep.triangles)),
                        true,
                        Instant::now(),
                    ));
                    self.export_open = false;
                }
                Err(e) => self.notice = Some((e, false, Instant::now())),
            }
        }
    }

    fn notice_toast(&mut self, ctx: &egui::Context) {
        use theme::icon as ic;
        let Some((msg, ok, t)) = &self.notice else { return };
        if t.elapsed().as_secs_f32() > 6.0 {
            self.notice = None;
            return;
        }
        let p = theme::pal(self.dark);
        let (msg, ok) = (msg.clone(), *ok);
        egui::Area::new(egui::Id::new("toast"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 70.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(p.card)
                    .stroke(egui::Stroke::new(1.0_f32, if ok { theme::OK } else { theme::ERR }))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 9.0))
                    .shadow(ctx.style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(if ok { ic::CHECK_CIRCLE } else { ic::WARNING }).size(17.0).color(if ok { theme::OK } else { theme::ERR }));
                            ui.label(egui::RichText::new(msg).color(p.text));
                        });
                    });
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// Ray / axis-aligned box test (slab method).
fn ray_hits_box(o: Vec3, d: Vec3, min: Vec3, max: Vec3) -> bool {
    let inv = Vec3::ONE / d;
    let t0 = (min - o) * inv;
    let t1 = (max - o) * inv;
    let tmin = t0.min(t1).max_element();
    let tmax = t0.max(t1).min_element();
    tmax >= tmin.max(0.0)
}

/// Möller–Trumbore: distance along the ray (in units of `d`), both faces.
fn ray_triangle(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let pv = d.cross(e2);
    let det = e1.dot(pv);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = o - a;
    let u = tv.dot(pv) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qv = tv.cross(e1);
    let v = d.dot(qv) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(qv) * inv;
    (t > 0.0).then_some(t)
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll_loader(ctx, frame);
        self.poll_export();
        if self.look.request_matcap {
            self.look.request_matcap = false;
            self.load_matcap(frame);
        }
        self.handle_input(ctx);
        if self.want_close {
            self.want_close = false;
            self.close_model(ctx, frame);
        }

        let p = theme::pal(self.dark);
        let bar = |h: f32, v: f32| egui::Frame::none().fill(p.panel).inner_margin(egui::Margin::symmetric(h, v));
        egui::TopBottomPanel::top("toolbar")
            .frame(bar(12.0, 8.0).stroke(egui::Stroke::new(1.0_f32, p.line)))
            .show_separator_line(true)
            .show(ctx, |ui| {
                self.toolbar(ui, ctx);
            });
        egui::TopBottomPanel::bottom("status").frame(bar(14.0, 5.0)).show(ctx, |ui| {
            use theme::icon as ic;
            ui.horizontal(|ui| {
                if self.loading {
                    ui.spinner();
                    ui.label(egui::RichText::new("Loading…").color(p.muted));
                } else if let Some(e) = &self.error {
                    ui.label(egui::RichText::new(format!("{}  {e}", ic::WARNING)).color(theme::ERR));
                } else if let Some(e) = &self.gl_error {
                    ui.label(egui::RichText::new(format!("{}  {e}", ic::WARNING)).color(theme::ERR));
                } else if let Some(path) = &self.path {
                    ui.label(egui::RichText::new(format!("{}  {}", ic::CHECK_CIRCLE, path.display())).size(12.5).color(p.muted));
                } else {
                    ui.label(egui::RichText::new(format!("{}  Ready", ic::CHECK_CIRCLE)).size(12.5).color(p.muted));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(12.0).color(p.faint));
                    ui.label(egui::RichText::new(format!("{}  Offline", ic::WIFI_SLASH)).size(12.0).color(p.faint));
                });
            });
        });
        if self.model.is_some() {
            egui::SidePanel::left("meshes")
                .default_width(250.0)
                .width_range(180.0..=460.0)
                .frame(bar(10.0, 12.0))
                .show(ctx, |ui| self.mesh_panel(ui));
            egui::SidePanel::right("details")
                .default_width(300.0)
                .width_range(240.0..=480.0)
                .frame(bar(10.0, 12.0))
                .show(ctx, |ui| self.details_panel(ui, ctx));
        }
        egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| self.viewport(ui, ctx));
        self.export_window(ctx);
        self.notice_toast(ctx);

        if !ctx.input(|i| i.raw.hovered_files.is_empty()) {
            let r = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop")));
            painter.rect_filled(r, 0.0, Color32::from_black_alpha(160));
            painter.text(r.center(), egui::Align2::CENTER_CENTER, format!("{}  Drop to open", theme::icon::UPLOAD_SIMPLE), egui::FontId::proportional(32.0), Color32::WHITE);
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let (Some(gl), Some(r)) = (gl, self.renderer.as_ref()) {
            if let Ok(mut r) = r.lock() {
                r.free_all(gl);
            }
        }
    }
}

fn fmt_int(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn fmt_f(v: f64) -> String {
    // Small values (models in metres) get more decimals so they don't read as 0.00.
    let s = if v != 0.0 && v.abs() < 1.0 { format!("{:.4}", v) } else { format!("{:.2}", v) };
    let (int, frac) = s.split_once('.').unwrap_or((&s, "00"));
    let neg = int.starts_with('-');
    let digits = int.trim_start_matches('-');
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{}{}.{}", if neg { "-" } else { "" }, out, frac)
}

fn fmt_bytes(b: u64) -> String {
    const U: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < 3 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{b} B") } else { format!("{v:.1} {}", U[i]) }
}

fn load_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width: w, height: h })
}

fn main() -> eframe::Result<()> {
    // "Open with" / double-click passes the file path as the first argument.
    let initial = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| Path::new(p).is_file());
    // Some graphics drivers (virtual machines, remote desktop, old GPUs) have no anti-aliased
    // display mode. If start-up fails, the app restarts itself once without anti-aliasing.
    let no_msaa = std::env::var_os("VIEWER3D_NO_MSAA").is_some();
    let mut vb = egui::ViewportBuilder::default()
        .with_inner_size([1360.0, 820.0])
        .with_min_inner_size([760.0, 480.0])
        .with_title("3D Viewer")
        .with_app_id("viewer3d")
        .with_drag_and_drop(true);
    if let Some(icon) = load_icon() {
        vb = vb.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport: vb,
        depth_buffer: 24,
        multisampling: if no_msaa { 0 } else { 4 },
        ..Default::default()
    };
    let result = eframe::run_native("3D Viewer", options, Box::new(move |cc| Ok(Box::new(App::new(cc, initial)))));
    if result.is_err() && !no_msaa {
        if let Ok(exe) = std::env::current_exe() {
            let retry = std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .env("VIEWER3D_NO_MSAA", "1")
                .spawn();
            if retry.is_ok() {
                return Ok(());
            }
        }
    }
    result
}
