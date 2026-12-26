//! Felpil Admin (fel-ad) — panel de control: servicios, Docker, limpieza y estado.
//! Nada se borra ni se apaga sin que lo pidas.

mod clean;
mod docker;
mod gpu;
mod health;
mod hw;
mod services;
mod sys;
mod tablet;
mod view_hw;
mod view_tablet;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, RichText, Sense,
    Stroke, Vec2,
};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sys::fmt_bytes;

// ───────────────────────── Paleta (macOS oscuro) ─────────────────────────
const BG: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
const CARD: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x2e);
const CARD2: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3c);
const TEXT: Color32 = Color32::from_rgb(0xf5, 0xf5, 0xf7);
const DIM: Color32 = Color32::from_rgb(0x98, 0x98, 0x9d);
const GREEN: Color32 = Color32::from_rgb(0x30, 0xd1, 0x58);
const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd6, 0x0a);
const ORANGE: Color32 = Color32::from_rgb(0xff, 0x9f, 0x0a);
const RED: Color32 = Color32::from_rgb(0xff, 0x45, 0x3a);
const BLUE: Color32 = Color32::from_rgb(0x0a, 0x84, 0xff);
const PURPLE: Color32 = Color32::from_rgb(0xbf, 0x5a, 0xf2);

const REFRESH: Duration = Duration::from_secs(5);
/// Ancho máximo del contenido (px).
const MAX_W: f32 = 920.0;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Inicio,
    Servicios,
    Docker,
    Grafica,
    Hardware,
    Tablet,
    Limpieza,
}

#[derive(Clone, PartialEq)]
enum Job {
    Idle,
    Working,
    Done(u64),
    Failed(String),
}

struct CleanRow {
    def: clean::Def,
    size: Option<u64>,
    selected: bool,
    blocked: Option<&'static str>,
    job: Job,
}

struct SvcRow {
    def: services::Def,
    st: Option<services::State>,
    busy: bool,
    error: Option<String>,
}

#[derive(Default)]
struct DockerState {
    installed: bool,
    active: bool,
    loaded: bool,
    groups: Vec<docker::Group>,
    busy: HashSet<String>, // ids de contenedor o claves de grupo / "*"
    error: Option<String>,
}

struct Model {
    cleans: Vec<CleanRow>,
    svcs: Vec<SvcRow>,
    mem: sys::Mem,
    disks: Vec<sys::Disk>,
    boot: Option<(f32, f32)>,
    power: Option<String>,
    cleaning: bool,
    last_freed: Option<u64>,
    docker: DockerState,
    nopass: bool,
    toast: Option<(String, Color32, Instant)>,
    gpu: GpuState,
    /// Avisos de «Salud del sistema» (None = aún revisando).
    health: Option<Vec<health::Issue>>,
    /// Claves de avisos con un arreglo en curso.
    health_busy: HashSet<String>,
    hw: Option<hw::Snapshot>,
    /// Historial (temperatura °C, uso %) del procesador.
    cpu_hist: std::collections::VecDeque<(f32, f32)>,
    smart: Option<hw::SmartCache>,
    smart_busy: bool,
    /// Tablet como segunda pantalla (None = aún leyendo).
    tablet: Option<tablet::State>,
    tablet_busy: bool,
}

#[derive(Default)]
struct GpuState {
    vendor: Option<gpu::Vendor>,
    detected: bool,
    info: Option<gpu::Info>,
    procs: Vec<gpu::Proc>,
    /// Historial (temperatura °C, uso %) de los últimos ~2 min.
    hist: std::collections::VecDeque<(f32, f32)>,
    persisted: Option<u32>,
    persist_pref: bool,
    busy: bool,
    nvidia_settings: bool,
    coolercontrol: bool,
}

type Shared = Arc<Mutex<Model>>;

/// Todo lo que la interfaz puede pedir.
enum Act {
    SvcRun(usize, bool),
    /// Encender/apagar de golpe todo lo de «Acciones rápidas».
    AllRun(bool),
    SvcBoot(usize, bool),
    Containers {
        key: String,
        ids: Vec<String>,
        on: bool,
        label: String,
    },
    Power(&'static str),
    NoPass(bool),
    DevCheck,
    Clean,
    Rescan,
    GpuPower(u32, bool),
    GpuPerf(&'static str),
    GpuClose(u32, String),
    Open(&'static str, &'static [&'static str]),
    HealthFix(String, health::Fix),
    SmartCheck,
    /// Encender/apagar la tablet como segunda pantalla.
    Tablet(bool),
    /// Dónde suena el audio: true = PC, false = tablet.
    TabletAudio(bool),
}

struct App {
    m: Shared,
    tab: Tab,
    confirm: bool,
    expanded: HashSet<String>,
    kill_confirm: Option<u32>,
    gpu_visible: Arc<std::sync::atomic::AtomicBool>,
    hw_visible: Arc<std::sync::atomic::AtomicBool>,
    tablet_visible: Arc<std::sync::atomic::AtomicBool>,
}

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--scan") {
        // Que `fel-ad --scan | head` termine en silencio en vez de fallar con «Broken pipe».
        // SAFETY: se restaura la acción por defecto de una señal antes de crear hilos.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
        scan_cli();
        return Ok(());
    }
    // Uso interno: lo lanza la pestaña Tablet mientras Sunshine está en marcha.
    if std::env::args().any(|a| a == "--tablet-audio") {
        tablet::watch_audio();
        return Ok(());
    }
    if std::env::args().any(|a| a == "-h" || a == "--help") {
        println!(
            "fel-ad            abre Felpil Admin\nfel-ad --scan     resumen de solo lectura en la terminal"
        );
        return Ok(());
    }
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Felpil Admin")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../assets/icons/png/256x256/fel-ad.png"
                ))
                .unwrap_or_default(),
            )
            .with_app_id("fel-ad")
            .with_inner_size([640.0, 780.0])
            .with_min_inner_size([380.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "fel-ad",
        opts,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}

// ───────────────────────── Estilo y piezas visuales ─────────────────────────

fn load_fonts(ctx: &egui::Context) {
    let home = sys::home().to_string_lossy().into_owned();
    let try_load = |paths: &[String]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let reg = try_load(&[
        format!("{home}/.local/share/fonts/macos/SF-Pro-Text-Regular.otf"),
        "/usr/share/fonts/opentype/inter/Inter-Regular.otf".into(),
        "/usr/share/fonts/truetype/inter/Inter-Regular.ttf".into(),
    ]);
    let bold = try_load(&[
        format!("{home}/.local/share/fonts/macos/SF-Pro-Display-Semibold.otf"),
        format!("{home}/.local/share/fonts/macos/SF-Pro-Text-Semibold.otf"),
        "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf".into(),
        "/usr/share/fonts/truetype/inter/Inter-SemiBold.ttf".into(),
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
        v.selection.bg_fill = BLUE;
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.corner_radius = CornerRadius::same(8);
            w.bg_stroke = Stroke::NONE;
        }
        v.widgets.inactive.weak_bg_fill = CARD2;
        v.widgets.inactive.bg_fill = CARD2;
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x48, 0x48, 0x4a);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x48, 0x48, 0x4a);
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

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let r = egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner;
    ui.add_space(8.0);
    r
}

fn spinner(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    for k in 0..8 {
        let a = t * 6.0 + k as f32 * std::f32::consts::TAU / 8.0;
        let alpha = ((k as f32 + 1.0) / 8.0 * 255.0) as u8;
        ui.painter().circle_filled(
            rect.center() + Vec2::angled(a) * size * 0.38,
            size * 0.08,
            Color32::from_rgba_unmultiplied(0x0a, 0x84, 0xff, alpha),
        );
    }
    ui.ctx().request_repaint();
}

fn bar(ui: &mut egui::Ui, segs: &[(f32, Color32)]) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 10.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), CARD2);
    let mut x = rect.left();
    for (f, col) in segs {
        let wseg = rect.width() * f.clamp(0.0, 1.0);
        if wseg < 0.5 {
            continue;
        }
        let r =
            egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(wseg, rect.height()));
        p.rect_filled(r, CornerRadius::same(5), *col);
        x += wseg;
    }
}

fn pill(ui: &mut egui::Ui, text: &str, col: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.0), col);
    let size = galley.size() + Vec2::new(14.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(255), col.gamma_multiply(0.18));
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, col);
}

fn dot(ui: &mut egui::Ui, col: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, col);
}

/// Interruptor estilo macOS. Devuelve true si se pulsó.
fn switch(ui: &mut egui::Ui, on: bool, small: bool) -> bool {
    let size = if small {
        Vec2::new(32.0, 18.0)
    } else {
        Vec2::new(40.0, 23.0)
    };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let t = ui.ctx().animate_bool_responsive(resp.id, on);
    let bg = if on {
        GREEN
    } else {
        Color32::from_rgb(0x48, 0x48, 0x4a)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(255), bg);
    let r = rect.height() / 2.0 - 2.0;
    let x = egui::lerp(rect.left() + r + 2.0..=rect.right() - r - 2.0, t);
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), r, Color32::WHITE);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn title(ui: &mut egui::Ui, text: &str, size: f32) {
    ui.add(egui::Label::new(RichText::new(text).font(bold(size))).truncate());
}

fn desc(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(DIM).size(12.0));
}

fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(Color32::WHITE)).fill(BLUE)
}

// ───────────────────────── Lógica ─────────────────────────

impl App {
    fn new(ctx: &egui::Context) -> Self {
        load_fonts(ctx);
        style(ctx);
        let m = Model {
            cleans: clean::defs()
                .into_iter()
                .map(|d| CleanRow {
                    selected: d.default_on,
                    def: d,
                    size: None,
                    blocked: None,
                    job: Job::Idle,
                })
                .collect(),
            svcs: services::defs()
                .into_iter()
                .map(|d| SvcRow {
                    def: d,
                    st: None,
                    busy: false,
                    error: None,
                })
                .collect(),
            mem: sys::meminfo(),
            disks: sys::disks(),
            boot: None,
            power: None,
            cleaning: false,
            last_freed: None,
            docker: DockerState {
                installed: docker::installed(),
                ..Default::default()
            },
            nopass: services::nopass_installed(),
            toast: None,
            gpu: GpuState::default(),
            health: None,
            health_busy: HashSet::new(),
            hw: None,
            cpu_hist: Default::default(),
            smart: hw::smart_cached(),
            smart_busy: false,
            tablet: None,
            tablet_busy: false,
        };
        let app = App {
            m: Arc::new(Mutex::new(m)),
            tab: Tab::Inicio,
            confirm: false,
            expanded: HashSet::new(),
            kill_confirm: None,
            gpu_visible: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            hw_visible: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            tablet_visible: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        app.scan_all(ctx);
        // Hilo de hardware: sensores cada 2 s (lectura de /sys, muy barata).
        let (m, c, vis) = (app.m.clone(), ctx.clone(), app.hw_visible.clone());
        std::thread::spawn(move || {
            let mut s = hw::Sampler::new();
            loop {
                let snap = s.sample();
                {
                    let mut g = m.lock().unwrap();
                    if let (Some(t), Some(u)) = (snap.cpu.temp, snap.cpu.usage) {
                        g.cpu_hist.push_back((t, u));
                        while g.cpu_hist.len() > 60 {
                            g.cpu_hist.pop_front();
                        }
                    }
                    g.hw = Some(snap);
                }
                if vis.load(std::sync::atomic::Ordering::Relaxed) {
                    c.request_repaint();
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        // Hilo de la tablet: una lectura al abrir y luego solo con la pestaña a la vista.
        let (m, c, vis) = (app.m.clone(), ctx.clone(), app.tablet_visible.clone());
        std::thread::spawn(move || {
            let mut first = true;
            loop {
                if first || vis.load(std::sync::atomic::Ordering::Relaxed) {
                    first = false;
                    let t = tablet::read();
                    m.lock().unwrap().tablet = Some(t);
                    c.request_repaint();
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        // Hilo de la gráfica: lectura cada 2 s (procesos solo con la pestaña abierta).
        let (m, c, vis) = (app.m.clone(), ctx.clone(), app.gpu_visible.clone());
        std::thread::spawn(move || {
            let ctx = c;
            let vendor = gpu::detect();
            {
                let mut g = m.lock().unwrap();
                g.gpu.vendor = vendor;
                g.gpu.detected = true;
                g.gpu.persisted = gpu::persisted_limit();
                g.gpu.persist_pref = g.gpu.persisted.is_some();
                g.gpu.nvidia_settings = gpu::tool("nvidia-settings");
                g.gpu.coolercontrol = gpu::tool("coolercontrol");
            }
            ctx.request_repaint();
            let Some(v) = vendor else { return };
            let mut tick = 0u32;
            loop {
                let info = gpu::read(v);
                let visible = vis.load(std::sync::atomic::Ordering::Relaxed);
                let procs = (visible || tick.is_multiple_of(5)).then(|| gpu::procs(v));
                {
                    let mut g = m.lock().unwrap();
                    if let Some(i) = &info {
                        g.gpu
                            .hist
                            .push_back((i.temp.unwrap_or(0.0), i.util.unwrap_or(0.0)));
                        while g.gpu.hist.len() > 60 {
                            g.gpu.hist.pop_front();
                        }
                    }
                    g.gpu.info = info;
                    if let Some(p) = procs {
                        g.gpu.procs = p;
                    }
                }
                if visible {
                    ctx.request_repaint();
                }
                tick += 1;
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        // Hilo de refresco: servicios, Docker y memoria cada pocos segundos.
        let (m, ctx) = (app.m.clone(), ctx.clone());
        std::thread::spawn(move || {
            let b = sys::boot_time();
            let p = services::power_profile();
            {
                let mut g = m.lock().unwrap();
                g.boot = b;
                g.power = p;
            }
            let mut tick = 0u32;
            loop {
                refresh(&m);
                // La salud del sistema cambia poco: cada 30 s.
                if tick.is_multiple_of(6) {
                    refresh_health(&m);
                }
                tick += 1;
                ctx.request_repaint();
                std::thread::sleep(REFRESH);
            }
        });
        app
    }

    fn scan_all(&self, ctx: &egui::Context) {
        let n = self.m.lock().unwrap().cleans.len();
        for i in 0..n {
            let (m, ctx) = (self.m.clone(), ctx.clone());
            let def = {
                let mut g = m.lock().unwrap();
                g.cleans[i].size = None;
                g.cleans[i].def.clone()
            };
            std::thread::spawn(move || {
                let size = clean::measure(&def.kind);
                let blocked = def
                    .needs_closed
                    .and_then(|(p, msg)| sys::proc_running(p).then_some(msg));
                let mut g = m.lock().unwrap();
                let row = &mut g.cleans[i];
                row.size = Some(size);
                row.blocked = blocked;
                if blocked.is_some() || size < 1_000_000 {
                    row.selected = false;
                }
                ctx.request_repaint();
            });
        }
    }

    fn act(&mut self, ctx: &egui::Context, a: Act) {
        let (m, ctx2) = (self.m.clone(), ctx.clone());
        match a {
            Act::SvcRun(i, on) | Act::SvcBoot(i, on) => {
                let run = matches!(a, Act::SvcRun(..));
                let def = {
                    let mut g = m.lock().unwrap();
                    g.svcs[i].busy = true;
                    g.svcs[i].error = None;
                    g.svcs[i].def.clone()
                };
                std::thread::spawn(move || {
                    let res = if run {
                        services::set_running(&def, on)
                    } else {
                        services::set_boot(&def, on)
                    };
                    let msg = match (&res, run, on) {
                        (Ok(_), true, true) => format!("{} encendido", def.name),
                        (Ok(_), true, false) => format!("{} apagado", def.name),
                        (Ok(_), false, _) => format!("{}: arranque actualizado", def.name),
                        (Err(e), ..) => e.clone(),
                    };
                    let st = services::read(&def);
                    let mut g = m.lock().unwrap();
                    g.svcs[i].st = Some(st);
                    g.svcs[i].busy = false;
                    g.toast = Some((msg, if res.is_ok() { GREEN } else { RED }, Instant::now()));
                    g.svcs[i].error = res.err();
                    drop(g);
                    refresh(&m);
                    ctx2.request_repaint();
                });
            }
            Act::AllRun(on) => {
                // Qué cambiar: servicios en el estado contrario y, si Docker está
                // encendido, sus contenedores.
                let (idx, defs, ids) = {
                    let mut g = m.lock().unwrap();
                    let idx: Vec<usize> = g
                        .svcs
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            !s.busy
                                && !matches!(s.def.ctl, services::Ctl::WaitOnline)
                                && s.st
                                    .as_ref()
                                    .is_some_and(|st| st.present && st.active != on)
                        })
                        .map(|(i, _)| i)
                        .collect();
                    let defs: Vec<services::Def> =
                        idx.iter().map(|&i| g.svcs[i].def.clone()).collect();
                    for &i in &idx {
                        g.svcs[i].busy = true;
                        g.svcs[i].error = None;
                    }
                    let ids: Vec<String> = if g.docker.active {
                        g.docker
                            .groups
                            .iter()
                            .flat_map(|g| &g.items)
                            .filter(|c| c.running != on)
                            .map(|c| c.id.clone())
                            .collect()
                    } else {
                        vec![]
                    };
                    if !ids.is_empty() {
                        g.docker.busy.insert("*".into());
                    }
                    (idx, defs, ids)
                };
                std::thread::spawn(move || {
                    let ctr = |ids: &[String]| {
                        if on {
                            docker::start(ids)
                        } else {
                            docker::stop(ids)
                        }
                    };
                    // Al apagar, primero los contenedores (con calma) y luego el motor;
                    // al encender, primero el motor y luego los contenedores.
                    let res = if on {
                        services::set_running_many(&defs, true).and_then(|_| ctr(&ids))
                    } else {
                        ctr(&ids).and_then(|_| services::set_running_many(&defs, false))
                    };
                    let sts: Vec<services::State> = defs.iter().map(services::read).collect();
                    {
                        let mut g = m.lock().unwrap();
                        for (&i, st) in idx.iter().zip(sts) {
                            g.svcs[i].st = Some(st);
                            g.svcs[i].busy = false;
                        }
                        g.docker.busy.remove("*");
                        g.toast = Some(match &res {
                            Ok(_) if idx.is_empty() && ids.is_empty() => {
                                ("No había nada que cambiar".into(), DIM, Instant::now())
                            }
                            Ok(_) if on => ("Todo encendido".into(), GREEN, Instant::now()),
                            Ok(_) => ("Todo apagado".into(), GREEN, Instant::now()),
                            Err(e) => (e.clone(), RED, Instant::now()),
                        });
                    }
                    refresh(&m);
                    ctx2.request_repaint();
                });
            }
            Act::Containers {
                key,
                ids,
                on,
                label,
            } => {
                m.lock().unwrap().docker.busy.insert(key.clone());
                std::thread::spawn(move || {
                    let res = if on {
                        docker::start(&ids)
                    } else {
                        docker::stop(&ids)
                    };
                    {
                        let mut g = m.lock().unwrap();
                        g.docker.busy.remove(&key);
                        let verb = if on { "encendido" } else { "apagado" };
                        g.toast = Some(match &res {
                            Ok(_) => (format!("{label}: {verb}"), GREEN, Instant::now()),
                            Err(e) => (e.clone(), RED, Instant::now()),
                        });
                        g.docker.error = res.err();
                    }
                    refresh(&m);
                    ctx2.request_repaint();
                });
            }
            Act::Power(p) => {
                std::thread::spawn(move || {
                    let res = services::set_power_profile(p);
                    let np = services::power_profile();
                    let mut g = m.lock().unwrap();
                    g.power = np;
                    if let Err(e) = res {
                        g.toast = Some((e, RED, Instant::now()));
                    }
                    ctx2.request_repaint();
                });
            }
            Act::NoPass(on) => {
                std::thread::spawn(move || {
                    let res = if on {
                        services::install_nopass()
                    } else {
                        services::remove_nopass()
                    };
                    let mut g = m.lock().unwrap();
                    g.nopass = services::nopass_installed();
                    g.toast = Some(match res {
                        Ok(_) if on => (
                            "Listo: encender/apagar ya no pide contraseña".into(),
                            GREEN,
                            Instant::now(),
                        ),
                        Ok(_) => (
                            "Se volverá a pedir contraseña".into(),
                            GREEN,
                            Instant::now(),
                        ),
                        Err(e) => (e, RED, Instant::now()),
                    });
                    ctx2.request_repaint();
                });
            }
            Act::DevCheck => {
                let bin = [
                    "devcheck",
                    &format!("{}/.local/bin/devcheck", sys::home().display()),
                ]
                .into_iter()
                .find(|b| sys::has(b) || std::path::Path::new(b).exists())
                .map(str::to_string);
                let msg = match bin.map(|b| std::process::Command::new(b).spawn()) {
                    Some(Ok(mut c)) => {
                        std::thread::spawn(move || c.wait());
                        ("Abriendo la prueba de audio y cámara…".to_string(), GREEN)
                    }
                    _ => (
                        "devcheck no está instalado (ver README)".to_string(),
                        ORANGE,
                    ),
                };
                m.lock().unwrap().toast = Some((msg.0, msg.1, Instant::now()));
            }
            Act::Clean => self.run_clean(ctx),
            Act::GpuPower(w, persist) => {
                m.lock().unwrap().gpu.busy = true;
                std::thread::spawn(move || {
                    let res = gpu::set_power_limit(w, persist);
                    let v = m.lock().unwrap().gpu.vendor;
                    let info = v.and_then(gpu::read);
                    let mut g = m.lock().unwrap();
                    g.gpu.busy = false;
                    g.gpu.persisted = gpu::persisted_limit();
                    g.gpu.persist_pref = g.gpu.persisted.is_some();
                    if info.is_some() {
                        g.gpu.info = info;
                    }
                    g.toast = Some(match res {
                        Ok(_) if persist => (
                            format!("Límite de {w} W (también al reiniciar)"),
                            GREEN,
                            Instant::now(),
                        ),
                        Ok(_) => (format!("Límite de potencia: {w} W"), GREEN, Instant::now()),
                        Err(e) => (e, RED, Instant::now()),
                    });
                    ctx2.request_repaint();
                });
            }
            Act::GpuPerf(level) => {
                m.lock().unwrap().gpu.busy = true;
                std::thread::spawn(move || {
                    let res = gpu::set_amd_perf(level);
                    let mut g = m.lock().unwrap();
                    g.gpu.busy = false;
                    g.gpu.info = g.gpu.vendor.and_then(gpu::read);
                    g.toast = Some(match res {
                        Ok(_) => (
                            format!("Rendimiento de la GPU: {level}"),
                            GREEN,
                            Instant::now(),
                        ),
                        Err(e) => (e, RED, Instant::now()),
                    });
                    ctx2.request_repaint();
                });
            }
            Act::GpuClose(pid, name) => {
                let res = gpu::close(pid);
                let mut g = m.lock().unwrap();
                g.toast = Some(match res {
                    Ok(_) => (format!("Cerrando {name}…"), GREEN, Instant::now()),
                    Err(e) => (e, RED, Instant::now()),
                });
                g.gpu.procs.retain(|p| p.pid != pid);
            }
            Act::Open(cmd, args) => {
                if let Err(e) = gpu::open(cmd, args) {
                    m.lock().unwrap().toast = Some((e, RED, Instant::now()));
                }
            }
            Act::Rescan => {
                m.lock().unwrap().last_freed = None;
                self.scan_all(ctx);
            }
            Act::HealthFix(key, fix) => {
                if let health::Fix::Goto(t) = fix {
                    self.tab = if t == "limpieza" {
                        Tab::Limpieza
                    } else {
                        Tab::Hardware
                    };
                    return;
                }
                m.lock().unwrap().health_busy.insert(key.clone());
                std::thread::spawn(move || {
                    let res = health::apply(&fix);
                    refresh_health(&m);
                    let mut g = m.lock().unwrap();
                    g.health_busy.remove(&key);
                    g.toast = Some(match res {
                        Ok(msg) => (msg, GREEN, Instant::now()),
                        Err(e) => (e, RED, Instant::now()),
                    });
                    ctx2.request_repaint();
                });
            }
            Act::Tablet(_) | Act::TabletAudio(_) => {
                {
                    let mut g = m.lock().unwrap();
                    if g.tablet_busy {
                        return;
                    }
                    g.tablet_busy = true;
                }
                std::thread::spawn(move || {
                    let res = match a {
                        Act::Tablet(true) => tablet::turn_on(),
                        Act::Tablet(false) => tablet::turn_off(),
                        Act::TabletAudio(pc) => tablet::set_audio(pc),
                        _ => return,
                    };
                    let t = tablet::read();
                    let mut g = m.lock().unwrap();
                    g.tablet = Some(t);
                    g.tablet_busy = false;
                    g.toast = Some(match res {
                        Ok(msg) => (msg, GREEN, Instant::now()),
                        Err(e) => (e, RED, Instant::now()),
                    });
                    ctx2.request_repaint();
                });
            }
            Act::SmartCheck => {
                m.lock().unwrap().smart_busy = true;
                std::thread::spawn(move || {
                    let res = hw::smart_check();
                    let mut g = m.lock().unwrap();
                    g.smart_busy = false;
                    match res {
                        Ok(c) => {
                            let bad = c.disks.iter().filter(|d| d.level() > 0).count();
                            g.toast = Some(if bad == 0 {
                                ("Discos revisados: todo bien".into(), GREEN, Instant::now())
                            } else {
                                (
                                    format!("{bad} disco(s) necesitan atención"),
                                    ORANGE,
                                    Instant::now(),
                                )
                            });
                            g.smart = Some(c);
                        }
                        Err(e) => g.toast = Some((e, RED, Instant::now())),
                    }
                    drop(g);
                    refresh_health(&m);
                    ctx2.request_repaint();
                });
            }
        }
    }

    fn run_clean(&self, ctx: &egui::Context) {
        let (m, ctx) = (self.m.clone(), ctx.clone());
        std::thread::spawn(move || {
            let jobs: Vec<(usize, clean::Def, u64)> = {
                let mut g = m.lock().unwrap();
                g.cleaning = true;
                g.last_freed = None;
                g.cleans
                    .iter_mut()
                    .enumerate()
                    .filter(|(_, r)| r.selected && r.blocked.is_none())
                    .map(|(i, r)| {
                        r.job = Job::Working;
                        (i, r.def.clone(), r.size.unwrap_or(0))
                    })
                    .collect()
            };
            ctx.request_repaint();
            let used = || sys::disks().iter().map(|d| d.used).sum::<u64>();
            let before_all = used();
            // Todo lo de administrador junto: una sola contraseña.
            let root: Vec<&str> = jobs
                .iter()
                .filter_map(|(_, d, _)| clean::root_cmd(&d.kind))
                .collect();
            let root_res = if root.is_empty() {
                Ok(())
            } else {
                sys::as_root(&root.join(" ; "))
            };
            for (i, def, before) in jobs {
                let res = if clean::root_cmd(&def.kind).is_some() {
                    root_res.clone()
                } else {
                    clean::clean_user(&def.kind)
                };
                let after = clean::measure(&def.kind);
                let mut g = m.lock().unwrap();
                let row = &mut g.cleans[i];
                row.size = Some(after);
                row.selected = false;
                row.job = match res {
                    Ok(()) => Job::Done(before.saturating_sub(after)),
                    Err(e) => Job::Failed(e),
                };
                drop(g);
                ctx.request_repaint();
            }
            let freed = before_all.saturating_sub(used());
            let mut g = m.lock().unwrap();
            g.cleaning = false;
            g.last_freed = Some(freed);
            g.disks = sys::disks();
            g.toast = Some((
                format!("{} liberados", fmt_bytes(freed)),
                GREEN,
                Instant::now(),
            ));
            ctx.request_repaint();
        });
    }
}

/// Revisa la salud del sistema (fuera del lock).
fn refresh_health(m: &Shared) {
    let (disks, temp) = {
        let g = m.lock().unwrap();
        (g.disks.clone(), g.hw.as_ref().and_then(|h| h.cpu.temp))
    };
    let smart = hw::smart_cached();
    let issues = health::check(&health::Inputs {
        disks: &disks,
        cpu_temp: temp,
        smart: smart.as_ref(),
    });
    m.lock().unwrap().health = Some(issues);
}

/// Lee el estado real (fuera del lock, que solo se toma para escribir).
fn refresh(m: &Shared) {
    let defs: Vec<services::Def> = m
        .lock()
        .unwrap()
        .svcs
        .iter()
        .map(|s| s.def.clone())
        .collect();
    let states: Vec<services::State> = defs.iter().map(services::read).collect();
    let installed = m.lock().unwrap().docker.installed;
    let active = installed && docker::daemon_active();
    let groups = if active { docker::groups() } else { vec![] };
    let mem = sys::meminfo();
    let mut g = m.lock().unwrap();
    for (row, st) in g.svcs.iter_mut().zip(states) {
        if !row.busy {
            row.st = Some(st);
        }
    }
    g.docker.active = active;
    g.docker.groups = groups;
    g.docker.loaded = true;
    g.mem = mem;
}

// ───────────────────────── Vistas ─────────────────────────

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(root);
    }
}

impl App {
    /// Dibuja toda la app (separado de eframe para poder renderizarla en pruebas).
    fn draw(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        let mut acts: Vec<Act> = vec![];
        egui::Frame::new()
            .fill(BG)
            .inner_margin(16.0)
            .show(root, |ui| {
                ui.set_min_size(ui.available_size());
                // Contenido centrado con ancho máximo: en pantallas anchas no se estira.
                let full = ui.max_rect();
                let w = full.width().min(MAX_W);
                let rect = egui::Rect::from_min_size(
                    egui::pos2(full.center().x - w / 2.0, full.top()),
                    egui::vec2(w, full.height()),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    // Cabecera
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Felpil Admin").font(bold(22.0)));
                        ui.label(RichText::new("fel-ad").color(DIM).size(12.0));
                    });
                    ui.add_space(8.0);
                    self.tabs(ui);
                    self.gpu_visible.store(
                        self.tab == Tab::Grafica,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    self.hw_visible.store(
                        self.tab == Tab::Hardware,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    self.tablet_visible.store(
                        self.tab == Tab::Tablet,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    ui.add_space(10.0);
                    match self.tab {
                        Tab::Inicio => self.view_home(ui, &mut acts),
                        Tab::Servicios => self.view_services(ui, &mut acts),
                        Tab::Docker => self.view_docker(ui, &mut acts),
                        Tab::Grafica => self.view_gpu(ui, &mut acts),
                        Tab::Hardware => self.view_hw(ui, &mut acts),
                        Tab::Tablet => self.view_tablet(ui, &mut acts),
                        Tab::Limpieza => self.view_clean(ui, &mut acts),
                    }
                });
            });
        self.toast(&ctx);
        for a in acts {
            self.act(&ctx, a);
        }
    }
}

impl App {
    /// Pestañas segmentadas dibujadas a mano: cada una ocupa exactamente su parte del ancho
    /// y el texto se adapta (más pequeño o abreviado) para no desbordar nunca.
    fn tabs(&mut self, ui: &mut egui::Ui) {
        let has_gpu = self.m.lock().unwrap().gpu.vendor.is_some();
        let mut tabs: Vec<(Tab, &str, &str)> = vec![
            (Tab::Inicio, "Inicio", "Inicio"),
            (Tab::Servicios, "Servicios", "Serv."),
            (Tab::Docker, "Docker", "Docker"),
        ];
        if has_gpu {
            tabs.push((Tab::Grafica, "Gráfica", "GPU"));
        }
        tabs.push((Tab::Hardware, "Hardware", "HW"));
        tabs.push((Tab::Tablet, "Tablet", "Tablet"));
        tabs.push((Tab::Limpieza, "Limpieza", "Limpiar"));

        let h = 34.0;
        let (outer, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        ui.painter().rect_filled(outer, CornerRadius::same(9), CARD);
        let inner = outer.shrink(3.0);
        let gap = 2.0;
        let n = tabs.len() as f32;
        let w = (inner.width() - gap * (n - 1.0)) / n;
        for (k, (t, long, short)) in tabs.into_iter().enumerate() {
            let r = egui::Rect::from_min_size(
                egui::pos2(inner.left() + k as f32 * (w + gap), inner.top()),
                Vec2::new(w, inner.height()),
            );
            let resp = ui.interact(r, ui.scope_id().with(("tab", k)), Sense::click());
            let sel = self.tab == t;
            if sel {
                ui.painter().rect_filled(r, CornerRadius::same(7), CARD2);
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(7), CARD2.gamma_multiply(0.4));
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.tab = t;
            }
            // Texto: tamaño normal; si no cabe, más pequeño; si aún no cabe, abreviado.
            let col = if sel { TEXT } else { DIM };
            let fit = |text: &str, size: f32| {
                ui.painter()
                    .layout_no_wrap(text.to_string(), FontId::proportional(size), col)
            };
            let mut g = fit(long, 13.0);
            for (text, size) in [(long, 12.0), (short, 12.5), (short, 11.0)] {
                if g.size().x <= w - 8.0 {
                    break;
                }
                g = fit(text, size);
            }
            ui.painter().galley(r.center() - g.size() / 2.0, g, col);
        }
    }

    fn toast(&self, ctx: &egui::Context) {
        let t = self.m.lock().unwrap().toast.clone();
        let Some((msg, col, at)) = t else { return };
        let age = at.elapsed().as_secs_f32();
        if age > 3.5 {
            self.m.lock().unwrap().toast = None;
            return;
        }
        let alpha = ((3.5 - age) / 0.4).clamp(0.0, 1.0);
        egui::Area::new(egui::Id::unique("fel-ad-toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -18.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(0x3a, 0x3a, 0x3c).gamma_multiply(alpha))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            dot(ui, col.gamma_multiply(alpha));
                            ui.label(RichText::new(msg).color(TEXT.gamma_multiply(alpha)));
                        });
                    });
            });
        ctx.request_repaint();
    }

    // ── Inicio ──
    fn view_home(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let mut go = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let g = self.m.lock().unwrap();
            view_hw::health_card(ui, &g, acts);
            // Acciones rápidas: encender/apagar lo que corre en segundo plano.
            card(ui, |ui| {
                title(ui, "Acciones rápidas", 15.0);
                desc(ui, "Enciende o apaga lo que corre en segundo plano.");
                ui.add_space(2.0);
                // (nombre, encendido, ocupado, índice de servicio o None = todos los contenedores)
                let mut chips: Vec<(String, bool, bool, Option<usize>)> = vec![];
                for (i, s) in g.svcs.iter().enumerate() {
                    let Some(st) = &s.st else { continue };
                    if !st.present || matches!(s.def.ctl, services::Ctl::WaitOnline) {
                        continue;
                    }
                    let name = s.def.name.split(" (").next().unwrap_or(s.def.name);
                    chips.push((name.to_string(), st.active, s.busy, Some(i)));
                }
                let all: Vec<docker::Container> =
                    g.docker.groups.iter().flat_map(|g| g.items.clone()).collect();
                if g.docker.active {
                    let any = all.iter().any(|c| c.running);
                    chips.push(("Contenedores".into(), any, g.docker.busy.contains("*"), None));
                }
                // Interruptor maestro: encendido si hay algo encendido; al quitarlo apaga todo.
                if chips.len() > 1 {
                    let on_n = chips.iter().filter(|c| c.1).count();
                    let busy = chips.iter().any(|c| c.2);
                    if let Some(new) = master_chip(ui, on_n, chips.len(), busy) {
                        acts.push(Act::AllRun(new));
                    }
                    ui.add_space(2.0);
                }
                let mut clicked: Option<(Option<usize>, bool)> = None;
                grid(ui, &chips, 170.0, 4, |ui, (name, on, busy, id)| {
                    if let Some(new) = chip(ui, name, *on, *busy) {
                        clicked = Some((*id, new));
                    }
                });
                match clicked {
                    Some((Some(i), on)) => acts.push(Act::SvcRun(i, on)),
                    Some((None, on)) => {
                        let ids = all.iter().filter(|c| c.running != on).map(|c| c.id.clone()).collect();
                        acts.push(Act::Containers { key: "*".into(), ids, on, label: "Contenedores".into() });
                    }
                    None => {}
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("🎤  Probar audio y cámara").clicked() {
                        acts.push(Act::DevCheck);
                    }
                    if ui.button("🗑  Liberar espacio").clicked() {
                        go = Some(Tab::Limpieza);
                    }
                    if ui.button("🐳  Contenedores").clicked() {
                        go = Some(Tab::Docker);
                    }
                });
            });

            // Gráfica (resumen)
            if let (Some(_), Some(i)) = (g.gpu.vendor, &g.gpu.info) {
                card(ui, |ui| {
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| title(ui, &i.name, 15.0),
                        |ui| {
                            if ui.button("Ver gráfica").clicked() {
                                go = Some(Tab::Grafica);
                            }
                        },
                    );
                    ui.horizontal_wrapped(|ui| {
                        if let Some(t) = i.temp {
                            pill(ui, &format!("{t:.0} °C"), temp_color(t));
                        }
                        if let Some(u) = i.util {
                            pill(ui, &format!("Uso {u:.0} %"), if u > 85.0 { ORANGE } else { DIM });
                        }
                        if i.mem_total > 0 {
                            pill(ui, &format!("VRAM {} / {}", fmt_bytes(i.mem_used), fmt_bytes(i.mem_total)), DIM);
                        }
                        if let Some(p) = i.power {
                            pill(ui, &format!("{p:.0} W"), DIM);
                        }
                    });
                });
            }

            // Memoria
            card(ui, |ui| {
                let mem = &g.mem;
                let used = mem.total.saturating_sub(mem.available);
                let cache = mem.cached.min(mem.available);
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| title(ui, "Memoria", 15.0),
                    |ui| {
                        ui.label(RichText::new(format!("{} libres de {}", fmt_bytes(mem.available), fmt_bytes(mem.total))).color(DIM));
                    },
                );
                let t = mem.total.max(1) as f32;
                bar(ui, &[(used as f32 / t, BLUE), (cache as f32 / t, PURPLE.gamma_multiply(0.6))]);
                ui.horizontal_wrapped(|ui| {
                    dot(ui, BLUE);
                    ui.label(RichText::new(format!("En uso {}", fmt_bytes(used))).color(DIM).size(12.0));
                    dot(ui, PURPLE.gamma_multiply(0.6));
                    ui.label(RichText::new(format!("Caché {}", fmt_bytes(cache))).color(DIM).size(12.0));
                    if mem.swap_used > 50_000_000 {
                        dot(ui, ORANGE);
                        ui.label(RichText::new(format!("Swap {}", fmt_bytes(mem.swap_used))).color(DIM).size(12.0));
                    }
                });
                desc(ui, "La caché acelera el sistema y Linux la libera sola cuando hace falta: aquí no se vacía a propósito.");
            });

            // Disco
            card(ui, |ui| {
                title(ui, "Disco", 15.0);
                for d in &g.disks {
                    let f = d.used as f32 / d.total.max(1) as f32;
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| {
                            ui.label(RichText::new(if d.mount == "/" { "Sistema (/)" } else { &d.mount }).size(12.5));
                        },
                        |ui| {
                            ui.label(RichText::new(format!("{} de {}", fmt_bytes(d.used), fmt_bytes(d.total))).color(DIM).size(12.5));
                        },
                    );
                    bar(ui, &[(f, if f > 0.9 { RED } else if f > 0.75 { ORANGE } else { GREEN })]);
                }
            });

            // Diagnóstico
            card(ui, |ui| {
                title(ui, "Lo que puedes mejorar", 15.0);
                let scanning = g.cleans.iter().any(|r| r.size.is_none());
                let reclaim: u64 = g.cleans.iter().filter_map(|r| r.size).sum();
                let bg_mem: u64 = g.svcs.iter().filter_map(|s| s.st.as_ref()).filter(|s| s.active).map(|s| s.mem).sum();
                ui.horizontal_wrapped(|ui| {
                    if scanning {
                        spinner(ui, 16.0);
                        ui.label("Midiendo lo que se puede limpiar…");
                    } else {
                        dot(ui, if reclaim > 5_000_000_000 { ORANGE } else { GREEN });
                        ui.label(format!("Puedes liberar hasta {} de disco", fmt_bytes(reclaim)));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    dot(ui, if bg_mem > 2_000_000_000 { ORANGE } else { GREEN });
                    ui.label(format!("Segundo plano: {} de RAM", fmt_bytes(bg_mem)));
                });
                if let Some((total, user)) = g.boot {
                    ui.horizontal_wrapped(|ui| {
                        dot(ui, if user > 10.0 { ORANGE } else { GREEN });
                        ui.label(format!("Arranque: {total:.0} s ({user:.0} s tras desbloquear el disco)"));
                    });
                }
            });
        });
        if let Some(t) = go {
            self.tab = t;
        }
    }

    // ── Servicios ──
    fn view_services(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let g = self.m.lock().unwrap();
            if let Some(p) = &g.power {
                card(ui, |ui| {
                    title(ui, "Perfil de energía", 14.5);
                    desc(ui, "Rendimiento sube la frecuencia de la CPU: más rápido, más calor y consumo.");
                    ui.horizontal_wrapped(|ui| {
                        for (id, name) in [("battery", "Ahorro"), ("balanced", "Equilibrado"), ("performance", "Rendimiento")] {
                            let sel = p == id;
                            let b = egui::Button::new(RichText::new(name).color(if sel { Color32::WHITE } else { TEXT }))
                                .fill(if sel { BLUE } else { CARD2 });
                            if ui.add(b).clicked() && !sel {
                                acts.push(Act::Power(id));
                            }
                        }
                    });
                });
            }

            for (i, s) in g.svcs.iter().enumerate() {
                let Some(st) = &s.st else {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            spinner(ui, 16.0);
                            ui.label(RichText::new(s.def.name).color(DIM));
                        });
                    });
                    continue;
                };
                if !st.present {
                    continue;
                }
                let wait = matches!(s.def.ctl, services::Ctl::WaitOnline);
                card(ui, |ui| {
                    // Fila 1: nombre ← → interruptor principal (nunca se corta)
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| title(ui, s.def.name, 14.5),
                        |ui| {
                            if s.busy {
                                spinner(ui, 20.0);
                            } else {
                                let on = if wait { st.at_boot } else { st.active };
                                if switch(ui, on, false) {
                                    acts.push(if wait { Act::SvcBoot(i, !on) } else { Act::SvcRun(i, !on) });
                                }
                                ui.label(RichText::new(if on { "Encendido" } else { "Apagado" }).color(DIM).size(12.0));
                            }
                        },
                    );
                    // Fila 2: estado
                    if !wait {
                        ui.horizontal_wrapped(|ui| {
                            if st.active {
                                pill(ui, "En marcha", GREEN);
                                if st.mem > 0 {
                                    pill(ui, &format!("{} RAM", fmt_bytes(st.mem)), if st.mem > 500_000_000 { ORANGE } else { DIM });
                                }
                            } else {
                                pill(ui, "Parado", DIM);
                            }
                        });
                    }
                    desc(ui, s.def.desc);
                    if let Some(e) = &s.error {
                        ui.label(RichText::new(format!("✖ {e}")).color(RED).size(12.0));
                    }
                    // Fila 3: arranque
                    if !wait && !s.busy {
                        ui.separator();
                        egui::Sides::new().shrink_left().truncate().show(
                            ui,
                            |ui| {
                                let lab = match s.def.ctl {
                                    services::Ctl::Docker if st.at_boot => "Arranque: siempre",
                                    services::Ctl::Docker => "Arranque: bajo demanda",
                                    _ => "Iniciar con el sistema",
                                };
                                ui.label(RichText::new(lab).color(DIM).size(12.0));
                            },
                            |ui| {
                                if switch(ui, st.at_boot, true) {
                                    acts.push(Act::SvcBoot(i, !st.at_boot));
                                }
                            },
                        );
                    }
                });
            }

            card(ui, |ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| title(ui, "Encender y apagar sin contraseña", 14.5),
                    |ui| {
                        if switch(ui, g.nopass, false) {
                            acts.push(Act::NoPass(!g.nopass));
                        }
                    },
                );
                desc(
                    ui,
                    "Instala una regla de polkit que te deja encender/apagar SOLO los servicios de esta lista sin escribir la contraseña. Cambiar el arranque la sigue pidiendo.",
                );
            });
        });
    }

    // ── Docker ──
    fn view_docker(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let g = self.m.lock().unwrap();
        let d = &g.docker;
        if !d.installed {
            card(ui, |ui| {
                title(ui, "Docker no está instalado", 15.0);
            });
            return;
        }
        let engine = g
            .svcs
            .iter()
            .position(|s| matches!(s.def.ctl, services::Ctl::Docker));
        if !d.active {
            card(ui, |ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| title(ui, "Docker está apagado", 15.0),
                    |ui| {
                        if let Some(i) = engine {
                            if g.svcs[i].busy {
                                spinner(ui, 20.0);
                            } else if ui.add(primary("Encender Docker")).clicked() {
                                acts.push(Act::SvcRun(i, true));
                            }
                        }
                    },
                );
                desc(
                    ui,
                    "Tus contenedores no ocupan RAM ni CPU. Al encender Docker vuelven los que tengan reinicio automático.",
                );
            });
            return;
        }
        if !d.loaded {
            ui.horizontal(|ui| {
                spinner(ui, 18.0);
                ui.label("Leyendo contenedores…");
            });
            return;
        }

        let all: Vec<&docker::Container> = d.groups.iter().flat_map(|g| g.items.iter()).collect();
        let running = all.iter().filter(|c| c.running).count();
        let ram: u64 = all.iter().map(|c| c.mem).sum();
        card(ui, |ui| {
            let heading = format!("{running} de {} en marcha", all.len());
            // Botones: el destacado (azul) es siempre la acción que tiene sentido ahora.
            let mut buttons = |ui: &mut egui::Ui| {
                if d.busy.contains("*") {
                    spinner(ui, 20.0);
                    return;
                }
                let on_primary = running == 0;
                let btn = |text: &str, primary_btn: bool| {
                    if primary_btn {
                        primary(text)
                    } else {
                        egui::Button::new(text.to_string())
                    }
                };
                let mut fire = |on: bool| {
                    let ids = all
                        .iter()
                        .filter(|c| c.running != on)
                        .map(|c| c.id.clone())
                        .collect();
                    acts.push(Act::Containers {
                        key: "*".into(),
                        ids,
                        on,
                        label: "Todos".into(),
                    });
                };
                if ui
                    .add_enabled(running < all.len(), btn("Encender todos", on_primary))
                    .clicked()
                {
                    fire(true);
                }
                if ui
                    .add_enabled(running > 0, btn("Apagar todos", !on_primary))
                    .clicked()
                {
                    fire(false);
                }
            };
            if ui.available_width() >= 460.0 {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| title(ui, &heading, 15.0),
                    |ui| buttons(ui),
                );
            } else {
                // Estrecho: título arriba y botones debajo.
                title(ui, &heading, 15.0);
                ui.horizontal_wrapped(|ui| buttons(ui));
            }
            ui.horizontal_wrapped(|ui| {
                pill(
                    ui,
                    &format!("{} RAM", fmt_bytes(ram)),
                    if ram > 2_000_000_000 { ORANGE } else { DIM },
                );
                pill(ui, &format!("{} grupos", d.groups.len()), DIM);
            });
            if let Some(e) = &d.error {
                ui.label(RichText::new(format!("✖ {e}")).color(RED).size(12.0));
            }
        });

        let mut toggle_expand: Option<String> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for grp in &d.groups {
                    let n_run = grp.running();
                    let open = self.expanded.contains(&grp.key);
                    let single = grp.items.len() == 1;
                    card(ui, |ui| {
                        egui::Sides::new().shrink_left().truncate().show(
                            ui,
                            |ui| {
                                if !single && chevron(ui, open).clicked() {
                                    toggle_expand = Some(grp.key.clone());
                                }
                                dot(
                                    ui,
                                    if n_run == grp.items.len() {
                                        GREEN
                                    } else if n_run > 0 {
                                        YELLOW
                                    } else {
                                        DIM
                                    },
                                );
                                let r = ui.add(
                                    egui::Label::new(RichText::new(&grp.title).font(bold(14.5)))
                                        .truncate()
                                        .sense(Sense::click()),
                                );
                                if r.clicked() && !single {
                                    toggle_expand = Some(grp.key.clone());
                                }
                            },
                            |ui| {
                                if d.busy.contains(&grp.key) || d.busy.contains("*") {
                                    spinner(ui, 20.0);
                                } else if switch(ui, n_run > 0, false) {
                                    let on = n_run == 0;
                                    let ids = grp
                                        .items
                                        .iter()
                                        .filter(|c| c.running != on)
                                        .map(|c| c.id.clone())
                                        .collect();
                                    acts.push(Act::Containers {
                                        key: grp.key.clone(),
                                        ids,
                                        on,
                                        label: grp.title.clone(),
                                    });
                                }
                            },
                        );
                        ui.horizontal_wrapped(|ui| {
                            if single {
                                pill(
                                    ui,
                                    if n_run == 1 { "En marcha" } else { "Parado" },
                                    if n_run == 1 { GREEN } else { DIM },
                                );
                                ui.label(RichText::new(&grp.items[0].image).color(DIM).size(11.5));
                            } else {
                                pill(
                                    ui,
                                    &format!("{n_run}/{} en marcha", grp.items.len()),
                                    if n_run > 0 { GREEN } else { DIM },
                                );
                            }
                            if grp.mem() > 0 {
                                pill(
                                    ui,
                                    &format!("{} RAM", fmt_bytes(grp.mem())),
                                    if grp.mem() > 1_000_000_000 {
                                        ORANGE
                                    } else {
                                        DIM
                                    },
                                );
                            }
                        });
                        if open && !single {
                            ui.add_space(2.0);
                            for c in &grp.items {
                                egui::Frame::new()
                                    .fill(CARD2.gamma_multiply(0.55))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        egui::Sides::new().shrink_left().truncate().show(
                                            ui,
                                            |ui| {
                                                dot(ui, if c.running { GREEN } else { DIM });
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&c.short).size(13.0),
                                                    )
                                                    .truncate(),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&c.image)
                                                            .color(DIM)
                                                            .size(11.0),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                            |ui| {
                                                if d.busy.contains(&c.id)
                                                    || d.busy.contains(&grp.key)
                                                    || d.busy.contains("*")
                                                {
                                                    spinner(ui, 16.0);
                                                } else if switch(ui, c.running, true) {
                                                    acts.push(Act::Containers {
                                                        key: c.id.clone(),
                                                        ids: vec![c.id.clone()],
                                                        on: !c.running,
                                                        label: c.short.clone(),
                                                    });
                                                }
                                                if c.mem > 0 {
                                                    ui.label(
                                                        RichText::new(fmt_bytes(c.mem))
                                                            .color(DIM)
                                                            .size(11.5),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                ui.add_space(2.0);
                            }
                        }
                    });
                }
            });
        drop(g);
        if let Some(k) = toggle_expand
            && !self.expanded.remove(&k)
        {
            self.expanded.insert(k);
        }
    }

    // ── Limpieza ──
    fn view_clean(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let (total_sel, n_sel, cleaning, freed, any_root) = {
            let g = self.m.lock().unwrap();
            let sel: Vec<&CleanRow> = g
                .cleans
                .iter()
                .filter(|r| r.selected && r.blocked.is_none())
                .collect();
            (
                sel.iter().filter_map(|r| r.size).sum::<u64>(),
                sel.len(),
                g.cleaning,
                g.last_freed,
                sel.iter().any(|r| r.def.tag == clean::Tag::Root),
            )
        };

        egui::Panel::bottom("clean-bar")
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin {
                top: 10,
                ..Default::default()
            }))
            .show(ui, |ui| {
                if self.confirm && !cleaning {
                    card(ui, |ui| {
                        title(
                            ui,
                            &format!("¿Liberar {} en {} elementos?", fmt_bytes(total_sel), n_sel),
                            14.5,
                        );
                        if any_root {
                            desc(
                                ui,
                                "Se te pedirá la contraseña una sola vez para lo del sistema.",
                            );
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.add(primary("Sí, limpiar")).clicked() {
                                self.confirm = false;
                                acts.push(Act::Clean);
                            }
                            if ui.button("Cancelar").clicked() {
                                self.confirm = false;
                            }
                        });
                    });
                } else {
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| {
                            if cleaning {
                                spinner(ui, 18.0);
                                ui.label("Limpiando…");
                            } else if let Some(f) = freed {
                                dot(ui, GREEN);
                                ui.label(
                                    RichText::new(format!("Listo: {} liberados", fmt_bytes(f)))
                                        .font(bold(13.5)),
                                );
                            } else {
                                ui.label(
                                    RichText::new(format!(
                                        "{} seleccionados",
                                        fmt_bytes(total_sel)
                                    ))
                                    .color(DIM),
                                );
                            }
                        },
                        |ui| {
                            let enabled = n_sel > 0 && !cleaning;
                            if ui
                                .add_enabled(
                                    enabled,
                                    primary(&format!("Limpiar {}", fmt_bytes(total_sel))),
                                )
                                .clicked()
                            {
                                self.confirm = true;
                            }
                            if ui
                                .add_enabled(!cleaning, egui::Button::new("↻"))
                                .on_hover_text("Volver a medir")
                                .clicked()
                            {
                                acts.push(Act::Rescan);
                            }
                        },
                    );
                }
            });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut g = self.m.lock().unwrap();
                let busy = g.cleaning;
                for r in g.cleans.iter_mut() {
                    card(ui, |ui| {
                        egui::Sides::new().shrink_left().truncate().show(
                            ui,
                            |ui| {
                                let can = r.blocked.is_none()
                                    && !busy
                                    && r.size.map(|s| s > 0).unwrap_or(false);
                                ui.add_enabled(can, egui::Checkbox::without_text(&mut r.selected));
                                title(ui, r.def.name, 14.0);
                            },
                            |ui| match (&r.job, r.size) {
                                (Job::Working, _) | (_, None) => spinner(ui, 16.0),
                                (_, Some(s)) => {
                                    ui.label(
                                        RichText::new(fmt_bytes(s))
                                            .font(bold(14.0))
                                            .color(if s > 1_000_000_000 { TEXT } else { DIM }),
                                    );
                                }
                            },
                        );
                        ui.horizontal_wrapped(|ui| match r.def.tag {
                            clean::Tag::Safe => pill(ui, "Seguro", GREEN),
                            clean::Tag::Redo => pill(ui, "Se vuelve a descargar", YELLOW),
                            clean::Tag::Root => pill(ui, "Sistema · contraseña", PURPLE),
                        });
                        desc(ui, r.def.desc);
                        if let Some(b) = r.blocked {
                            ui.label(RichText::new(format!("⚠ {b}")).color(ORANGE).size(12.0));
                        }
                        match &r.job {
                            Job::Done(f) => {
                                ui.label(
                                    RichText::new(format!("✔ {} liberados", fmt_bytes(*f)))
                                        .color(GREEN)
                                        .size(12.0),
                                );
                            }
                            Job::Failed(e) => {
                                ui.label(RichText::new(format!("✖ {e}")).color(RED).size(12.0));
                            }
                            _ => {}
                        }
                    });
                }
            });
    }
}

/// Ficha de acción rápida: nombre + interruptor, ancho fijo para que fluya en rejilla.
fn chip(ui: &mut egui::Ui, name: &str, on: bool, busy: bool) -> Option<bool> {
    let mut res = None;
    egui::Frame::new()
        .fill(CARD2.gamma_multiply(0.6))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    dot(ui, if on { GREEN } else { DIM });
                    ui.add(egui::Label::new(RichText::new(name).size(13.0)).truncate());
                },
                |ui| {
                    if busy {
                        spinner(ui, 16.0);
                    } else if switch(ui, on, true) {
                        res = Some(!on);
                    }
                },
            );
        });
    res
}

/// Ficha «Apagar todo» de Acciones rápidas: ocupa todo el ancho, encima de las demás.
/// Devuelve Some(false) para apagar todo o Some(true) para encender todo.
fn master_chip(ui: &mut egui::Ui, on_n: usize, total: usize, busy: bool) -> Option<bool> {
    let on = on_n > 0;
    let mut res = None;
    egui::Frame::new()
        .fill(CARD2.gamma_multiply(0.9))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    let name = if on { "Apagar todo" } else { "Encender todo" };
                    ui.add(egui::Label::new(RichText::new(name).font(bold(13.5))).truncate());
                    let info = if on {
                        format!("{on_n} de {total} encendidos")
                    } else {
                        "Todo apagado".into()
                    };
                    ui.add(egui::Label::new(RichText::new(info).color(DIM).size(12.0)).truncate());
                },
                |ui| {
                    if busy {
                        spinner(ui, 18.0);
                    } else if switch(ui, on, false) {
                        res = Some(!on);
                    }
                },
            );
        });
    res
}

/// Rejilla responsive: columnas iguales según el ancho disponible (nunca se desborda).
fn grid<T>(
    ui: &mut egui::Ui,
    items: &[T],
    min_w: f32,
    max_cols: usize,
    mut cell: impl FnMut(&mut egui::Ui, &T),
) {
    if items.is_empty() {
        return;
    }
    let gap = 8.0;
    let fit = ((ui.available_width() + gap) / (min_w + gap)).floor() as usize;
    let cols = fit.clamp(1, max_cols.min(items.len()));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
        for row in items.chunks(cols) {
            ui.columns(cols, |cs| {
                for (c, it) in cs.iter_mut().zip(row) {
                    cell(c, it);
                }
            });
        }
    });
}

/// Solo lectura: imprime lo que se puede limpiar y el estado de los servicios.
fn scan_cli() {
    println!("== Limpieza (recuperable) ==");
    let mut total = 0;
    for d in clean::defs() {
        let s = clean::measure(&d.kind);
        total += s;
        let blocked = d
            .needs_closed
            .and_then(|(p, m)| sys::proc_running(p).then_some(m))
            .unwrap_or("");
        println!("{:>10}  {}  {}", fmt_bytes(s), d.name, blocked);
    }
    println!("{:>10}  TOTAL", fmt_bytes(total));
    println!("== Servicios ==");
    for d in services::defs() {
        let st = services::read(&d);
        if st.present {
            println!(
                "{:<30} encendido={:<5} arranque={:<5} ram={:>8}",
                d.name,
                st.active,
                st.at_boot,
                fmt_bytes(st.mem)
            );
        }
    }
    if docker::installed() && docker::daemon_active() {
        println!("== Docker ==");
        for g in docker::groups() {
            println!(
                "{:<44} {}/{} en marcha  {}",
                g.title,
                g.running(),
                g.items.len(),
                fmt_bytes(g.mem())
            );
        }
    }
    let t = tablet::read();
    if t.installed {
        println!("== Tablet (segunda pantalla) ==");
        println!(
            "pantalla={}  sunshine={}  conectada={}  audio={}  wifi={}  emparejados: {}",
            t.screen.as_deref().unwrap_or("apagada"),
            t.running,
            t.streaming,
            if t.audio_pc { "PC" } else { "tablet" },
            t.wifi_mhz.map_or("no".into(), |f| format!("{f} MHz")),
            t.devices.join(", ")
        );
    }
    if let Some(v) = gpu::detect()
        && let Some(i) = gpu::read(v)
    {
        let o = |x: Option<f32>| x.map_or("?".to_string(), |v| format!("{v:.0}"));
        println!("== Gráfica ==");
        println!(
            "{}  {}°C  uso {}%  VRAM {}/{}  {} W (límite {} W, rango {}–{})",
            i.name,
            o(i.temp),
            o(i.util),
            fmt_bytes(i.mem_used),
            fmt_bytes(i.mem_total),
            o(i.power),
            o(i.power_limit),
            o(i.power_min),
            o(i.power_max)
        );
        for p in gpu::procs(v).iter().take(8) {
            println!(
                "  {:>8}  {}{}",
                fmt_bytes(p.vram),
                p.name,
                if p.closable { "" } else { "  (sistema)" }
            );
        }
    }
    println!(
        "energía: {:?}  arranque: {:?}",
        services::power_profile(),
        sys::boot_time()
    );
    println!("== Hardware ==");
    let mut s = hw::Sampler::new();
    s.sample();
    std::thread::sleep(Duration::from_millis(500));
    let h = s.sample();
    let c = &h.cpu;
    println!(
        "{}  {} hilos  {:?} °C  uso {:?} %  {:?} MHz  modo {:?}",
        c.model,
        c.threads,
        c.temp,
        c.usage.map(|u| u.round()),
        c.freq.map(|f| f.round()),
        c.governor
    );
    for r in &h.board {
        println!("    {:<20} {:.0} °C", r.label, r.value);
    }
    for f in &h.fans {
        println!("    {:<20} {:.0} RPM", f.label, f.value);
    }
    println!("    ventiladores a 0 RPM: {}", h.fans_idle);
    let smart = hw::smart_cached();
    for d in &h.disks {
        println!(
            "{:<10} {:<22} {:<10} {:>9}  {:?} °C  {:?}",
            d.name,
            d.model,
            d.kind,
            fmt_bytes(d.size),
            d.temp,
            d.mounts
        );
        if let Some(x) = smart
            .as_ref()
            .and_then(|c| c.disks.iter().find(|x| x.name == d.name))
        {
            println!(
                "           salud={} vida usada={:?} % escrito={:?} horas={:?} {:?}",
                x.level(),
                x.life_used,
                x.written.map(fmt_bytes),
                x.hours,
                x.problems
            );
        }
    }
    println!("== Salud del sistema ==");
    let issues = health::check(&health::Inputs {
        disks: &sys::disks(),
        cpu_temp: c.temp,
        smart: smart.as_ref(),
    });
    for i in &issues {
        let fixes: Vec<&str> = i.fixes.iter().map(|f| f.0).collect();
        println!(
            "[{}] {}\n      {}\n      arreglos: {:?}",
            match i.level {
                health::Level::Bad => "MAL",
                health::Level::Warn => "AVISO",
                health::Level::Info => "info",
            },
            i.title,
            i.detail,
            fixes
        );
    }
}

// ───────────────────────── Gráfica ─────────────────────────

fn temp_color(t: f32) -> Color32 {
    if t >= 83.0 {
        RED
    } else if t >= 72.0 {
        ORANGE
    } else if t >= 60.0 {
        YELLOW
    } else {
        GREEN
    }
}

/// Dato grande con etiqueta, de ancho fijo para que fluya en rejilla.
fn stat(ui: &mut egui::Ui, label: &str, value: &str, sub: &str, col: Color32) {
    egui::Frame::new()
        .fill(CARD2.gamma_multiply(0.6))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(label).color(DIM).size(11.5));
            ui.label(RichText::new(value).font(bold(19.0)).color(col));
            // Siempre una línea (aunque vacía) para que todas las fichas midan igual.
            ui.add(
                egui::Label::new(
                    RichText::new(if sub.is_empty() { " " } else { sub })
                        .color(DIM)
                        .size(11.0),
                )
                .truncate(),
            );
        });
}

/// Historial: uso (área azul) y temperatura (línea de color) de los últimos 2 min.
fn history(ui: &mut egui::Ui, hist: &std::collections::VecDeque<(f32, f32)>) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 90.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), CARD2.gamma_multiply(0.5));
    for k in 1..4 {
        let y = rect.top() + rect.height() * k as f32 / 4.0;
        p.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            Stroke::new(1.0, CARD2),
        );
    }
    if hist.len() < 2 {
        return;
    }
    let n = 60.0;
    let bw0 = (rect.width() / (n - 1.0) - 1.0).max(1.0);
    // Margen de media barra a cada lado para que nada asome fuera del recuadro.
    let span = rect.width() - bw0;
    let x = |i: usize| rect.right() - bw0 / 2.0 - (hist.len() - 1 - i) as f32 * span / (n - 1.0);
    let y_util = |u: f32| rect.bottom() - (u / 100.0).clamp(0.0, 1.0) * (rect.height() - 6.0) - 3.0;
    let y_temp =
        |t: f32| rect.bottom() - ((t - 25.0) / 70.0).clamp(0.0, 1.0) * (rect.height() - 6.0) - 3.0;
    // Uso: barras finas
    let bw = (rect.width() / (n - 1.0) - 1.0).max(1.0);
    for (i, (_, u)) in hist.iter().enumerate() {
        let top = y_util(*u);
        let r = egui::Rect::from_min_max(
            egui::pos2(x(i) - bw / 2.0, top),
            egui::pos2(x(i) + bw / 2.0, rect.bottom() - 1.0),
        );
        p.rect_filled(r, CornerRadius::same(1), BLUE.gamma_multiply(0.45));
    }
    // Temperatura: línea
    let pts: Vec<egui::Pos2> = hist
        .iter()
        .enumerate()
        .map(|(i, (t, _))| egui::pos2(x(i), y_temp(*t)))
        .collect();
    let col = temp_color(hist.back().map(|h| h.0).unwrap_or(0.0));
    p.add(egui::Shape::line(pts, Stroke::new(2.0, col)));
}

impl App {
    fn view_gpu(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let g = self.m.lock().unwrap();
        let gs = &g.gpu;
        let Some(vendor) = gs.vendor else {
            card(ui, |ui| {
                if gs.detected {
                    title(ui, "No encontré una gráfica compatible", 15.0);
                    desc(ui, "Se admiten NVIDIA (con nvidia-smi) y AMD (amdgpu).");
                } else {
                    ui.horizontal(|ui| {
                        spinner(ui, 18.0);
                        ui.label("Buscando la gráfica…");
                    });
                }
            });
            return;
        };
        let Some(i) = gs.info.clone() else {
            ui.horizontal(|ui| {
                spinner(ui, 18.0);
                ui.label("Leyendo la gráfica…");
            });
            return;
        };
        let mut kill_confirm = self.kill_confirm;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // ── Monitor ──
            card(ui, |ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| title(ui, &i.name, 16.0),
                    |ui| pill(ui, &format!("Driver {}", i.driver), DIM),
                );
                ui.add_space(2.0);
                let mut stats: Vec<(&str, String, String, Color32)> = vec![];
                if let Some(t) = i.temp {
                    let st = if t >= 83.0 { "Muy caliente" } else if t >= 72.0 { "Caliente" } else { "Normal" };
                    stats.push(("Temperatura", format!("{t:.0} °C"), st.into(), temp_color(t)));
                }
                if let Some(u) = i.util {
                    stats.push(("Uso", format!("{u:.0} %"), format!("Estado {}", i.pstate), TEXT));
                }
                if i.mem_total > 0 {
                    let pct = i.mem_used as f32 / i.mem_total as f32 * 100.0;
                    stats.push(("VRAM", fmt_bytes(i.mem_used), format!("de {} ({pct:.0} %)", fmt_bytes(i.mem_total)),
                        if pct > 90.0 { ORANGE } else { TEXT }));
                }
                if let Some(p) = i.power {
                    let sub = i.power_limit.map(|l| format!("límite {l:.0} W")).unwrap_or_default();
                    stats.push(("Consumo", format!("{p:.0} W"), sub, TEXT));
                }
                if let Some(c) = i.clock {
                    let sub = i.clock_max.map(|m| format!("máx. {m:.0} MHz")).unwrap_or_default();
                    stats.push(("Reloj", format!("{c:.0} MHz"), sub, TEXT));
                }
                if let Some(f) = i.fan {
                    let sub = if f < 1.0 { "Parado (silencioso)" } else { "" };
                    stats.push(("Ventilador", format!("{f:.0} %"), sub.into(), TEXT));
                }
                grid(ui, &stats, 140.0, 3, |ui, (l, v, sub, col)| stat(ui, l, v, sub, *col));
                ui.add_space(4.0);
                history(ui, &gs.hist);
                ui.horizontal_wrapped(|ui| {
                    dot(ui, BLUE.gamma_multiply(0.7));
                    ui.label(RichText::new("Uso").color(DIM).size(11.5));
                    dot(ui, temp_color(i.temp.unwrap_or(0.0)));
                    ui.label(RichText::new("Temperatura (25–95 °C)").color(DIM).size(11.5));
                    ui.label(RichText::new("· últimos 2 min").color(DIM).size(11.5));
                });
            });

            // ── Límite de potencia (NVIDIA) ──
            if let (gpu::Vendor::Nvidia, Some(min), Some(max)) = (vendor, i.power_min, i.power_max) {
                card(ui, |ui| {
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| title(ui, "Límite de potencia", 14.5),
                        |ui| {
                            if gs.busy {
                                spinner(ui, 18.0);
                            } else if let Some(l) = i.power_limit {
                                pill(ui, &format!("{l:.0} W"), BLUE);
                            }
                        },
                    );
                    if max - min < 1.0 {
                        desc(ui, "Tu gráfica no permite cambiar el límite de potencia.");
                        return;
                    }
                    desc(ui, "Menos vatios = menos calor y ruido, a cambio de algo menos de rendimiento en juegos y render. En escritorio normal no notarás diferencia.");
                    if let Some(d) = i.power_default {
                        desc(ui, &format!("De fábrica: {d:.0} W. Se puede ajustar entre {min:.0} y {max:.0} W."));
                    }
                    let (lo, hi) = (min.round() as u32, max.round() as u32);
                    let mid = (lo + hi) / 2;
                    let cur = i.power_limit.unwrap_or(max).round() as u32;
                    let persist = gs.persist_pref;
                    ui.horizontal_wrapped(|ui| {
                        for (w, name) in [(lo, "Silencioso"), (mid, "Equilibrado"), (hi, "Máximo")] {
                            let sel = cur.abs_diff(w) <= 1;
                            let b = egui::Button::new(
                                RichText::new(format!("{name} · {w} W")).color(if sel { Color32::WHITE } else { TEXT }),
                            )
                            .fill(if sel { BLUE } else { CARD2 });
                            if ui.add_enabled(!gs.busy, b).clicked() && !sel {
                                acts.push(Act::GpuPower(w, persist));
                            }
                        }
                    });
                    ui.separator();
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| {
                            let t = match gs.persisted {
                                Some(w) => format!("Mantener al reiniciar ({w} W)"),
                                None => "Mantener al reiniciar".to_string(),
                            };
                            ui.label(RichText::new(t).color(DIM).size(12.0));
                        },
                        |ui| {
                            if !gs.busy && switch(ui, persist, true) {
                                acts.push(Act::GpuPower(cur, !persist));
                            }
                        },
                    );
                });
            }

            // ── Rendimiento (AMD) ──
            if vendor == gpu::Vendor::Amd
                && let Some(level) = &i.perf_level {
                    card(ui, |ui| {
                        title(ui, "Modo de rendimiento", 14.5);
                        desc(ui, "Automático ajusta la velocidad según la carga. Bajo = menos calor; Alto = máximo siempre.");
                        ui.horizontal_wrapped(|ui| {
                            for (id, name) in [("auto", "Automático"), ("low", "Bajo"), ("high", "Alto")] {
                                let sel = level == id;
                                let b = egui::Button::new(RichText::new(name).color(if sel { Color32::WHITE } else { TEXT }))
                                    .fill(if sel { BLUE } else { CARD2 });
                                if ui.add_enabled(!gs.busy, b).clicked() && !sel {
                                    acts.push(Act::GpuPerf(id));
                                }
                            }
                        });
                    });
                }

            // ── Procesos ──
            if vendor == gpu::Vendor::Nvidia {
                card(ui, |ui| {
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| title(ui, "Qué está usando la gráfica", 14.5),
                        |ui| pill(ui, &format!("{} procesos", gs.procs.len()), DIM),
                    );
                    desc(ui, "Puedes cerrar tus programas para liberar VRAM. Los del escritorio están protegidos.");
                    for p in &gs.procs {
                        egui::Frame::new()
                            .fill(CARD2.gamma_multiply(0.55))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                egui::Sides::new().shrink_left().truncate().show(
                                    ui,
                                    |ui| {
                                        ui.add(egui::Label::new(RichText::new(&p.name).size(13.0)).truncate());
                                        if p.compute {
                                            pill(ui, "Cómputo", PURPLE);
                                        }
                                        if !p.closable {
                                            pill(ui, "Sistema", DIM);
                                        }
                                    },
                                    |ui| {
                                        if p.closable {
                                            if kill_confirm == Some(p.pid) {
                                                if ui.add(egui::Button::new(RichText::new("Sí, cerrar").color(Color32::WHITE)).fill(RED)).clicked() {
                                                    acts.push(Act::GpuClose(p.pid, p.name.clone()));
                                                    kill_confirm = None;
                                                }
                                                if ui.small_button("No").clicked() {
                                                    kill_confirm = None;
                                                }
                                            } else if ui.small_button("Cerrar").clicked() {
                                                kill_confirm = Some(p.pid);
                                            }
                                        }
                                        ui.label(RichText::new(fmt_bytes(p.vram)).color(DIM).size(12.0));
                                    },
                                );
                            });
                        ui.add_space(2.0);
                    }
                });
            }

            // ── Herramientas ──
            if gs.nvidia_settings || gs.coolercontrol {
                card(ui, |ui| {
                    title(ui, "Herramientas", 14.5);
                    ui.horizontal_wrapped(|ui| {
                        if gs.nvidia_settings && ui.button("Panel de NVIDIA").clicked() {
                            acts.push(Act::Open("nvidia-settings", &[]));
                        }
                        if gs.coolercontrol && ui.button("Ventiladores (CoolerControl)").clicked() {
                            // Qt WebEngine se dibuja en blanco con NVIDIA + Wayland si usa la GPU.
                            acts.push(Act::Open("coolercontrol", &["--disable-gpu"]));
                        }
                    });
                });
            }
        });
        drop(g);
        self.kill_confirm = kill_confirm;
    }
}

/// Flecha de desplegar dibujada a mano (no depende de que la fuente tenga ▸/▾).
fn chevron(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    let c = rect.center();
    let s = 4.0;
    let col = if resp.hovered() { TEXT } else { DIM };
    let pts = if open {
        [
            c + Vec2::new(-s, -s * 0.5),
            c + Vec2::new(0.0, s * 0.5),
            c + Vec2::new(s, -s * 0.5),
        ]
    } else {
        [
            c + Vec2::new(-s * 0.5, -s),
            c + Vec2::new(s * 0.5, 0.0),
            c + Vec2::new(-s * 0.5, s),
        ]
    };
    ui.painter()
        .line_segment([pts[0], pts[1]], Stroke::new(1.8, col));
    ui.painter()
        .line_segment([pts[1], pts[2]], Stroke::new(1.8, col));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;

    /// Renderiza cada pestaña a varios anchos en target/capturas/*.png para revisar el
    /// diseño responsive. Lee el sistema real (solo lectura) y usa la GPU:
    ///     cargo test -p fel-ad --release -- --ignored capturas
    /// Una prueba por ancho: corren en paralelo.
    #[test]
    #[ignore]
    fn capturas_400() {
        capturas(400.0, 860.0);
    }

    #[test]
    #[ignore]
    fn capturas_720() {
        capturas(720.0, 860.0);
    }

    #[test]
    #[ignore]
    fn capturas_1600() {
        capturas(1600.0, 900.0);
    }

    fn capturas(w: f32, h: f32) {
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/capturas");
        std::fs::create_dir_all(&out).unwrap();
        let tabs = [
            (Tab::Inicio, "inicio"),
            (Tab::Servicios, "servicios"),
            (Tab::Docker, "docker"),
            (Tab::Grafica, "grafica"),
            (Tab::Hardware, "hardware"),
            (Tab::Tablet, "tablet"),
            (Tab::Limpieza, "limpieza"),
        ];
        for (tab, name) in tabs {
            let mut app: Option<App> = None;
            let mut harness = Harness::builder()
                .with_size(egui::vec2(w, h))
                .wgpu()
                .build_ui(|ui| {
                    let app = app.get_or_insert_with(|| {
                        let mut a = App::new(ui.ctx());
                        a.tab = tab;
                        a
                    });
                    app.draw(ui);
                });
            // Dar tiempo a los hilos de fondo para leer servicios, Docker y GPU.
            for _ in 0..45 {
                harness.step();
                std::thread::sleep(Duration::from_millis(100));
            }
            let img = harness.render().expect("render");
            img.save(out.join(format!("{name}-{}.png", w as u32)))
                .unwrap();
        }
    }
}
