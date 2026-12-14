//! Ventana de resultados: una tarjeta por dispositivo, pruebas en hilos de fondo.

use crate::audio::{self, Kind};
use crate::daemon::Target;
use crate::video::{self, CamResult};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect,
    RichText, Sense, Stroke, Vec2,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ───────────────────────── Paleta (macOS oscuro) ─────────────────────────
const BG: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
const CARD: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x2e);
const CARD2: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3c);
const TEXT: Color32 = Color32::from_rgb(0xf5, 0xf5, 0xf7);
const DIM: Color32 = Color32::from_rgb(0x98, 0x98, 0x9d);
const GREEN: Color32 = Color32::from_rgb(0x30, 0xd1, 0x58);
const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd6, 0x0a);
const RED: Color32 = Color32::from_rgb(0xff, 0x45, 0x3a);
const BLUE: Color32 = Color32::from_rgb(0x0a, 0x84, 0xff);

const AUTO_CLOSE: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum St {
    Testing,
    Ok,
    Warn,
    Err,
}

impl St {
    fn color(self) -> Color32 {
        match self {
            St::Testing => BLUE,
            St::Ok => GREEN,
            St::Warn => YELLOW,
            St::Err => RED,
        }
    }
}

#[derive(Clone)]
enum Action {
    FixGain(u32, audio::HwGain),
    Unmute(Kind, String),
    Volume100(Kind, String),
    SetDefault(Kind, String),
    Chime(String),
    Retest,
}

impl Action {
    fn label(&self) -> &'static str {
        match self {
            Action::FixGain(..) => "Subir ganancia",
            Action::Unmute(..) => "Quitar silencio",
            Action::Volume100(..) => "Volumen al 100 %",
            Action::SetDefault(..) => "Usar como predeterminado",
            Action::Chime(_) => "▶  Sonido de prueba",
            Action::Retest => "↻  Probar de nuevo",
        }
    }
    fn primary(&self) -> bool {
        !matches!(self, Action::Chime(_) | Action::Retest)
    }
}

#[derive(Clone)]
struct Check {
    st: St,
    text: String,
}

#[derive(Default)]
struct Meter {
    db: f32,      // nivel suavizado, dBFS
    peak_db: f32, // pico retenido
    peak_t: f64,
    max_rms: f32, // máximo visto (para detectar micro muerto)
}

struct Item {
    target: Target,
    icon: &'static str,
    title: String,
    subtitle: String,
    st: St,
    checks: Vec<Check>,
    actions: Vec<Action>,
    meter: Option<Meter>,
    frame: Option<video::Frame>,
    tex: Option<egui::TextureHandle>,
    run_id: u32, // se incrementa al repetir la prueba
}

type Shared = Arc<Mutex<Vec<Item>>>;

pub struct App {
    items: Shared,
    stop: Arc<AtomicBool>,
    from_daemon: bool,
    all_ok_since: Option<Instant>,
    keep_open: bool,
}

pub fn run(targets: Vec<Target>, from_daemon: bool) -> eframe::Result {
    let h: f32 = 96.0
        + targets
            .iter()
            .map(|t| match t {
                Target::Source(_) => 214.0,
                Target::Sink(_) => 170.0,
                Target::Video(_) => 400.0,
            })
            .sum::<f32>()
        + 56.0;
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Chequeo de dispositivos")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../assets/icons/png/256x256/devcheck.png"
                ))
                .unwrap_or_default(),
            )
            .with_app_id("devcheck")
            .with_inner_size([460.0, h.clamp(260.0, 860.0)])
            .with_min_inner_size([400.0, 220.0]),
        ..Default::default()
    };
    eframe::run_native(
        "devcheck",
        opts,
        Box::new(move |cc| Ok(Box::new(App::new(cc, targets, from_daemon)))),
    )
}

fn load_fonts(ctx: &egui::Context) {
    let home = std::env::var("HOME").unwrap_or_default();
    let try_load = |paths: &[String]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let reg = try_load(&[
        format!("{home}/.local/share/fonts/macos/SF-Pro-Text-Regular.otf"),
        "/usr/share/fonts/opentype/inter/Inter-Regular.otf".into(),
    ]);
    let bold = try_load(&[
        format!("{home}/.local/share/fonts/macos/SF-Pro-Display-Semibold.otf"),
        format!("{home}/.local/share/fonts/macos/SF-Pro-Text-Semibold.otf"),
        "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf".into(),
    ]);
    let mut fonts = FontDefinitions::default();
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(r) = reg {
        fonts
            .font_data
            .insert("ui".into(), Arc::new(FontData::from_owned(r)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".into());
    }
    let mut bold_fam = fallbacks;
    if let Some(b) = bold {
        fonts
            .font_data
            .insert("ui-bold".into(), Arc::new(FontData::from_owned(b)));
        bold_fam.insert(0, "ui-bold".into());
    } else if fonts.font_data.contains_key("ui") {
        bold_fam.insert(0, "ui".into());
    }
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), bold_fam);
    ctx.set_fonts(fonts);
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = BG;
        v.override_text_color = Some(TEXT);
        v.widgets.inactive.weak_bg_fill = CARD2;
        v.widgets.inactive.bg_fill = CARD2;
        v.widgets.inactive.corner_radius = CornerRadius::same(8);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x48, 0x48, 0x4a);
        v.widgets.hovered.corner_radius = CornerRadius::same(8);
        v.widgets.active.corner_radius = CornerRadius::same(8);
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(13.5));
        s.text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(13.0));
        s.text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(11.5));
    });
}

impl App {
    fn new(cc: &eframe::CreationContext, targets: Vec<Target>, from_daemon: bool) -> Self {
        load_fonts(&cc.egui_ctx);
        style(&cc.egui_ctx);
        let items: Vec<Item> = targets
            .into_iter()
            .map(|t| {
                let (icon, title) = match &t {
                    Target::Source(n) => ("🎙", short(n)),
                    Target::Sink(n) => ("🔊", short(n)),
                    Target::Video(p) => ("📷", p.clone()),
                };
                Item {
                    target: t,
                    icon,
                    title,
                    subtitle: "Probando…".into(),
                    st: St::Testing,
                    checks: vec![],
                    actions: vec![],
                    meter: None,
                    frame: None,
                    tex: None,
                    run_id: 0,
                }
            })
            .collect();
        let app = App {
            items: Arc::new(Mutex::new(items)),
            stop: Arc::new(AtomicBool::new(false)),
            from_daemon,
            all_ok_since: None,
            keep_open: false,
        };
        let n = app.items.lock().unwrap().len();
        for i in 0..n {
            app.start_test(&cc.egui_ctx, i, true);
        }
        app
    }

    fn start_test(&self, ctx: &egui::Context, i: usize, first: bool) {
        let (target, run_id) = {
            let mut items = self.items.lock().unwrap();
            let it = &mut items[i];
            it.run_id += 1;
            it.st = St::Testing;
            it.subtitle = "Probando…".into();
            it.checks.clear();
            it.actions.clear();
            (it.target.clone(), it.run_id)
        };
        let (items, ctx, stop) = (self.items.clone(), ctx.clone(), self.stop.clone());
        std::thread::spawn(move || match target {
            Target::Source(name) => test_source(items, ctx, stop, i, run_id, name, first),
            Target::Sink(name) => test_sink(items, ctx, i, run_id, name),
            Target::Video(path) => test_video(items, ctx, i, run_id, path),
        });
    }

    fn run_action(&self, ctx: &egui::Context, i: usize, a: Action) {
        if let Action::Retest = a {
            return self.start_test(ctx, i, false);
        }
        let items = self.items.clone();
        let ctx2 = ctx.clone();
        let stop = self.stop.clone();
        std::thread::spawn(move || {
            match &a {
                Action::FixGain(card, g) => audio::fix_hw_gain(*card, g),
                Action::Unmute(k, n) => audio::set_mute(*k, n, false),
                Action::Volume100(k, n) => audio::set_volume_100(*k, n),
                Action::SetDefault(k, n) => audio::set_default(*k, n),
                Action::Chime(n) => {
                    audio::play_chime(n);
                    return;
                }
                Action::Retest => {}
            }
            std::thread::sleep(Duration::from_millis(300));
            let (target, run_id) = {
                let mut its = items.lock().unwrap();
                its[i].run_id += 1;
                (its[i].target.clone(), its[i].run_id)
            };
            match target {
                Target::Source(n) => test_source(items, ctx2, stop, i, run_id, n, false),
                Target::Sink(n) => test_sink(items, ctx2, i, run_id, n),
                Target::Video(p) => test_video(items, ctx2, i, run_id, p),
            }
        });
    }
}

fn short(name: &str) -> String {
    name.trim_start_matches("alsa_input.")
        .trim_start_matches("alsa_output.")
        .replace('_', " ")
}

fn finish(items: &Shared, i: usize, run_id: u32, f: impl FnOnce(&mut Item)) {
    let mut its = items.lock().unwrap();
    if its[i].run_id == run_id {
        f(&mut its[i]);
        let worst = its[i]
            .checks
            .iter()
            .map(|c| c.st)
            .fold(St::Ok, |a, b| if b > a { b } else { a });
        its[i].st = worst;
    }
}

fn ok(t: impl Into<String>) -> Check {
    Check {
        st: St::Ok,
        text: t.into(),
    }
}
fn warn(t: impl Into<String>) -> Check {
    Check {
        st: St::Warn,
        text: t.into(),
    }
}
fn err(t: impl Into<String>) -> Check {
    Check {
        st: St::Err,
        text: t.into(),
    }
}

// ───────────────────────── Pruebas ─────────────────────────

fn test_source(
    items: Shared,
    ctx: egui::Context,
    stop: Arc<AtomicBool>,
    i: usize,
    run_id: u32,
    name: String,
    start_meter: bool,
) {
    let Some(node) = audio::wait_for(Kind::Source, &name, Duration::from_secs(6)) else {
        finish(&items, i, run_id, |it| {
            it.subtitle = "No encontrado".into();
            it.checks.push(err("PipeWire no publicó este micrófono"));
            it.actions.push(Action::Retest);
        });
        ctx.request_repaint();
        return;
    };
    {
        let mut its = items.lock().unwrap();
        its[i].title = node.description.clone();
        its[i].subtitle = if node.api == "bluez5" {
            "Micrófono Bluetooth".into()
        } else {
            "Micrófono".into()
        };
        if its[i].meter.is_none() {
            its[i].meter = Some(Meter {
                db: -90.0,
                peak_db: -90.0,
                ..Default::default()
            });
        }
        if let Some(m) = its[i].meter.as_mut() {
            m.max_rms = 0.0;
        }
    }
    ctx.request_repaint();

    // Medidor en vivo: dura lo que la ventana esté abierta.
    if start_meter {
        let (items2, ctx2, src) = (items.clone(), ctx.clone(), node.name.clone());
        std::thread::spawn(move || {
            audio::meter(&src, stop, |rms, peak| {
                let now = ctx2.input(|inp| inp.time);
                let db = 20.0 * rms.max(1e-5).log10();
                let pdb = 20.0 * peak.max(1e-5).log10();
                if let Some(m) = items2.lock().unwrap()[i].meter.as_mut() {
                    m.db = if db > m.db {
                        db
                    } else {
                        m.db * 0.75 + db * 0.25
                    };
                    if pdb >= m.peak_db || now - m.peak_t > 1.2 {
                        m.peak_db = pdb;
                        m.peak_t = now;
                    }
                    m.max_rms = m.max_rms.max(rms);
                }
                ctx2.request_repaint();
            });
        });
    }

    let mut checks = vec![];
    let mut actions = vec![];
    if let Some(card) = node.card {
        if let Some(g) = audio::hw_capture_gain(card) {
            if g.switch_on == Some(false) {
                checks.push(err("Captura apagada en el hardware"));
                actions.push(Action::FixGain(card, g.clone()));
            } else if g.pct() == 0 {
                checks.push(err("Ganancia de hardware en 0 % → no se grabará nada"));
                actions.push(Action::FixGain(card, g.clone()));
            } else if g.pct() < 40 {
                checks.push(warn(format!("Ganancia de hardware baja ({} %)", g.pct())));
                actions.push(Action::FixGain(card, g.clone()));
            } else {
                checks.push(ok(format!("Ganancia de hardware {} %", g.pct())));
            }
        }
    }
    if node.mute {
        checks.push(err("Silenciado en el sistema"));
        actions.push(Action::Unmute(Kind::Source, node.name.clone()));
    } else if node.volume_pct < 30 {
        checks.push(warn(format!(
            "Volumen del sistema bajo ({} %)",
            node.volume_pct
        )));
        actions.push(Action::Volume100(Kind::Source, node.name.clone()));
    } else {
        checks.push(ok(format!("Volumen del sistema {} %", node.volume_pct)));
    }
    if node.is_default {
        checks.push(ok("Es el micrófono predeterminado"));
    } else {
        checks.push(warn("No es el micrófono predeterminado"));
        actions.push(Action::SetDefault(Kind::Source, node.name.clone()));
    }

    // 1,6 s de escucha para detectar silencio digital absoluto (ganancia 0, micro muerto).
    std::thread::sleep(Duration::from_millis(1600));
    let max_rms = items.lock().unwrap()[i]
        .meter
        .as_ref()
        .map(|m| m.max_rms)
        .unwrap_or(0.0);
    if max_rms * 32768.0 < 5.0 {
        checks.push(err("Silencio absoluto: el micro no entrega señal"));
    } else {
        checks.push(ok("Recibe señal — habla para ver el nivel"));
    }
    actions.push(Action::Retest);
    finish(&items, i, run_id, |it| {
        it.checks = checks;
        it.actions = actions;
    });
    ctx.request_repaint();
}

fn test_sink(items: Shared, ctx: egui::Context, i: usize, run_id: u32, name: String) {
    let Some(node) = audio::wait_for(Kind::Sink, &name, Duration::from_secs(6)) else {
        finish(&items, i, run_id, |it| {
            it.subtitle = "No encontrado".into();
            it.checks
                .push(err("PipeWire no publicó esta salida de audio"));
            it.actions.push(Action::Retest);
        });
        ctx.request_repaint();
        return;
    };
    let mut checks = vec![];
    let mut actions = vec![];
    if node.mute {
        checks.push(err("Silenciado en el sistema"));
        actions.push(Action::Unmute(Kind::Sink, node.name.clone()));
    } else if node.volume_pct < 20 {
        checks.push(warn(format!("Volumen bajo ({} %)", node.volume_pct)));
        actions.push(Action::Volume100(Kind::Sink, node.name.clone()));
    } else {
        checks.push(ok(format!("Volumen {} %", node.volume_pct)));
    }
    if node.is_default {
        checks.push(ok("Es la salida predeterminada"));
    } else {
        checks.push(warn("No es la salida predeterminada"));
        actions.push(Action::SetDefault(Kind::Sink, node.name.clone()));
    }
    actions.push(Action::Chime(node.name.clone()));
    finish(&items, i, run_id, |it| {
        it.title = node.description.clone();
        it.subtitle = if node.api == "bluez5" {
            "Altavoz / auriculares Bluetooth".into()
        } else {
            "Salida de audio".into()
        };
        it.checks = checks;
        it.actions = actions;
    });
    ctx.request_repaint();
}

fn obs_running() -> bool {
    std::process::Command::new("pgrep")
        .args(["-x", "obs"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn test_video(items: Shared, ctx: egui::Context, i: usize, run_id: u32, path: String) {
    // Tras conectar, el nodo puede tardar en tener permisos.
    std::thread::sleep(Duration::from_millis(400));
    let info = video::info(&path);
    if let Ok(inf) = &info {
        let mut its = items.lock().unwrap();
        its[i].title = inf.name.clone();
        its[i].subtitle = format!("Cámara · {path}");
    }
    ctx.request_repaint();
    let mut checks = vec![];
    let mut frame = None;
    match info {
        Err(e) => checks.push(err(format!("No se pudo abrir: {e}"))),
        Ok(inf) => {
            if !inf.best.is_empty() {
                checks.push(ok(inf.best));
            }
            // Con OBS abierto no tomamos la cámara: podría quitársela justo cuando la recupera.
            let result = if obs_running() {
                None
            } else {
                Some(video::capture_test(&path))
            };
            match result {
                None => checks.push(ok("OBS está abierto: no abro la imagen para no interferir")),
                Some(r) => match r {
                    CamResult::Busy => {
                        checks.push(warn("En uso por otra aplicación — no pude ver la imagen"))
                    }
                    CamResult::Error(e) => checks.push(err(format!("Error al capturar: {e}"))),
                    CamResult::Ok {
                        fps,
                        luma,
                        res,
                        frame: f,
                    } => {
                        if fps < 10.0 {
                            checks.push(warn(format!(
                                "Imagen a solo {fps:.0} fps ({}×{})",
                                res.0, res.1
                            )));
                        } else {
                            checks.push(ok(format!(
                                "Imagen fluida: {fps:.0} fps ({}×{})",
                                res.0, res.1
                            )));
                        }
                        if f.is_none() {
                            checks.push(warn("No pude decodificar el fotograma"));
                        } else if luma < 12.0 {
                            checks.push(warn("Imagen casi negra (¿tapa puesta o sin luz?)"));
                        } else {
                            checks.push(ok("Imagen visible"));
                        }
                        frame = f;
                    }
                },
            }
        }
    }
    finish(&items, i, run_id, |it| {
        it.checks = checks;
        it.actions = vec![Action::Retest];
        if frame.is_some() {
            it.frame = frame;
            it.tex = None;
        }
    });
    ctx.request_repaint();
}

// ───────────────────────── Dibujo ─────────────────────────

fn status_badge(ui: &mut egui::Ui, st: St, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    if st == St::Testing {
        let t = ui.input(|i| i.time) as f32;
        let r = size * 0.38;
        for k in 0..8 {
            let a = t * 6.0 + k as f32 * std::f32::consts::TAU / 8.0;
            let alpha = ((k as f32 + 1.0) / 8.0 * 255.0) as u8;
            p.circle_filled(
                c + Vec2::angled(a) * r,
                size * 0.08,
                Color32::from_rgba_unmultiplied(0x0a, 0x84, 0xff, alpha),
            );
        }
        ui.ctx().request_repaint();
        return;
    }
    p.circle_filled(c, size / 2.0, st.color());
    let s = size * 0.22;
    let stroke = Stroke::new(size * 0.11, Color32::from_rgb(0x1c, 0x1c, 0x1e));
    match st {
        St::Ok => {
            p.line_segment(
                [c + Vec2::new(-s, 0.0), c + Vec2::new(-s * 0.3, s * 0.7)],
                stroke,
            );
            p.line_segment(
                [c + Vec2::new(-s * 0.3, s * 0.7), c + Vec2::new(s, -s * 0.6)],
                stroke,
            );
        }
        St::Warn => {
            p.line_segment(
                [c + Vec2::new(0.0, -s * 1.1), c + Vec2::new(0.0, s * 0.25)],
                stroke,
            );
            p.circle_filled(c + Vec2::new(0.0, s * 0.95), size * 0.065, stroke.color);
        }
        St::Err => {
            p.line_segment(
                [
                    c + Vec2::new(-s * 0.8, -s * 0.8),
                    c + Vec2::new(s * 0.8, s * 0.8),
                ],
                stroke,
            );
            p.line_segment(
                [
                    c + Vec2::new(s * 0.8, -s * 0.8),
                    c + Vec2::new(-s * 0.8, s * 0.8),
                ],
                stroke,
            );
        }
        St::Testing => {}
    }
}

fn level_meter(ui: &mut egui::Ui, m: &Meter) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w - 52.0, 10.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), CARD2);
    let frac = |db: f32| ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    // Segmentos con color según nivel: verde, amarillo (> -12 dB), rojo (> -3 dB).
    let n = 40;
    let lvl = frac(m.db);
    let seg_w = rect.width() / n as f32;
    for k in 0..n {
        let f0 = k as f32 / n as f32;
        if f0 >= lvl {
            break;
        }
        let db_at = f0 * 60.0 - 60.0;
        let col = if db_at > -3.0 {
            RED
        } else if db_at > -12.0 {
            YELLOW
        } else {
            GREEN
        };
        let r = Rect::from_min_size(
            Pos2::new(rect.left() + k as f32 * seg_w + 0.5, rect.top()),
            Vec2::new(seg_w - 1.5, rect.height()),
        );
        p.rect_filled(r, CornerRadius::same(2), col);
    }
    let px = rect.left() + frac(m.peak_db) * rect.width();
    if m.peak_db > -59.0 {
        p.line_segment(
            [
                Pos2::new(px, rect.top() - 2.0),
                Pos2::new(px, rect.bottom() + 2.0),
            ],
            Stroke::new(2.0, TEXT),
        );
    }
    let label = if m.db < -59.0 {
        "–∞ dB".to_string()
    } else {
        format!("{:.0} dB", m.db)
    };
    ui.painter().text(
        Pos2::new(rect.right() + 50.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        label,
        FontId::monospace(11.5),
        DIM,
    );
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let mut todo: Vec<(usize, Action)> = vec![];
        let (overall, n_bad, testing) = {
            let items = self.items.lock().unwrap();
            let testing = items.iter().any(|i| i.st == St::Testing);
            let n_bad = items.iter().filter(|i| i.st >= St::Warn).count();
            let worst = items
                .iter()
                .map(|i| i.st)
                .fold(St::Ok, |a, b| if b > a && b != St::Testing { b } else { a });
            (if testing { St::Testing } else { worst }, n_bad, testing)
        };

        // Cierre automático si todo está bien (el ratón encima lo pausa).
        let hovering = ctx.input(|i| i.pointer.has_pointer());
        if overall == St::Ok && !testing && !self.keep_open {
            let since = *self.all_ok_since.get_or_insert_with(Instant::now);
            if hovering {
                self.all_ok_since = Some(Instant::now());
            }
            if since.elapsed().as_secs_f32() >= AUTO_CLOSE {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            self.all_ok_since = None;
        }

        egui::Frame::new()
            .fill(BG)
            .inner_margin(18.0)
            .show(root, |ui| {
                ui.set_min_size(ui.available_size());
                // Cabecera
                ui.horizontal(|ui| {
                    status_badge(ui, overall, 30.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let title = match overall {
                            St::Testing => "Probando dispositivos…".to_string(),
                            St::Ok => "Todo listo para grabar".to_string(),
                            _ if n_bad == 1 => "Hay 1 dispositivo con problemas".to_string(),
                            _ => format!("Hay {n_bad} dispositivos con problemas"),
                        };
                        ui.label(RichText::new(title).font(bold(18.0)));
                        let sub = if self.from_daemon {
                            "Nuevo dispositivo conectado"
                        } else {
                            "Chequeo manual"
                        };
                        ui.label(RichText::new(sub).color(DIM).size(12.0));
                    });
                });
                ui.add_space(12.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let mut items = self.items.lock().unwrap();
                        for (idx, it) in items.iter_mut().enumerate() {
                            card(ui, it, idx, &mut todo);
                            ui.add_space(10.0);
                        }
                    });

                // Pie
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        if let Some(since) = self.all_ok_since {
                            let left = (AUTO_CLOSE - since.elapsed().as_secs_f32()).max(0.0);
                            ui.label(
                                RichText::new(format!("Se cierra en {:.0} s", left.ceil()))
                                    .color(DIM)
                                    .size(12.0),
                            );
                            if ui.small_button("Mantener abierta").clicked() {
                                self.keep_open = true;
                            }
                        } else {
                            ui.label(RichText::new("Esc para cerrar").color(DIM).size(12.0));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Cerrar").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    });
                });
            });

        for (i, a) in todo {
            self.run_action(ctx, i, a);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop.store(true, Ordering::Relaxed);
        // Resumen en stderr (queda en el journal del servicio).
        for it in self.items.lock().unwrap().iter() {
            let tag = |s: St| match s {
                St::Testing => "…",
                St::Ok => "OK",
                St::Warn => "AVISO",
                St::Err => "ERROR",
            };
            eprintln!("[{}] {} — {}", tag(it.st), it.title, it.subtitle);
            for c in &it.checks {
                eprintln!("    [{}] {}", tag(c.st), c.text);
            }
        }
    }
}

fn card(ui: &mut egui::Ui, it: &mut Item, idx: usize, todo: &mut Vec<(usize, Action)>) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Icono en cuadrado redondeado
                let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(9), CARD2);
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    it.icon,
                    FontId::proportional(19.0),
                    TEXT,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(RichText::new(&it.title).font(bold(14.5))).truncate());
                    ui.label(RichText::new(&it.subtitle).color(DIM).size(12.0));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(ui, it.st, 20.0);
                });
            });

            if let Some(m) = &it.meter {
                ui.add_space(6.0);
                level_meter(ui, m);
            }

            if let Some(f) = &it.frame {
                let tex = it.tex.get_or_insert_with(|| {
                    let img = egui::ColorImage::from_rgb([f.w, f.h], &f.rgb);
                    ui.ctx()
                        .load_texture("cam", img, egui::TextureOptions::LINEAR)
                });
                ui.add_space(6.0);
                let w = ui.available_width();
                let h = w * f.h as f32 / f.w.max(1) as f32;
                ui.add(
                    egui::Image::new((tex.id(), Vec2::new(w, h.min(240.0))))
                        .corner_radius(CornerRadius::same(8)),
                );
            }

            if !it.checks.is_empty() {
                ui.add_space(6.0);
                for c in &it.checks {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, c.st.color());
                        let col = if c.st >= St::Warn { TEXT } else { DIM };
                        ui.label(RichText::new(&c.text).color(col).size(12.5));
                    });
                }
            }

            if !it.actions.is_empty() && it.st != St::Testing {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for a in &it.actions {
                        let btn = if a.primary() {
                            egui::Button::new(RichText::new(a.label()).color(Color32::WHITE))
                                .fill(BLUE)
                        } else {
                            egui::Button::new(a.label())
                        };
                        if ui.add(btn).clicked() {
                            todo.push((idx, a.clone()));
                        }
                    }
                });
            }
        });
}
