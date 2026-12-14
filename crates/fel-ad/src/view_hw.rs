//! Vistas: tarjeta «Salud del sistema» (Inicio) y pestaña Hardware.

use super::*;
use crate::health::{Fix, Level};

fn level_color(l: Level) -> Color32 {
    match l {
        Level::Bad => RED,
        Level::Warn => ORANGE,
        Level::Info => BLUE,
    }
}

fn ago(secs: u64) -> String {
    match secs {
        0..=89 => "hace un momento".into(),
        90..=5399 => format!("hace {} min", secs / 60),
        5400..=129_599 => format!("hace {} h", secs / 3600),
        _ => format!("hace {} días", secs / 86_400),
    }
}

/// Recuadro interior (dentro de una tarjeta).
fn inner<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD2.gamma_multiply(0.6))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Tarjeta «Salud del sistema» de la pestaña Inicio.
pub(crate) fn health_card(ui: &mut egui::Ui, g: &Model, acts: &mut Vec<Act>) {
    card(ui, |ui| {
        let issues = g.health.as_deref();
        let serious = issues.map_or(0, |v| v.iter().filter(|i| i.level > Level::Info).count());
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| title(ui, "Salud del sistema", 15.0),
            |ui| match issues {
                None => spinner(ui, 16.0),
                Some(_) if serious == 0 => pill(ui, "Todo en orden", GREEN),
                Some(_) => pill(
                    ui,
                    &format!("{serious} aviso{}", if serious == 1 { "" } else { "s" }),
                    ORANGE,
                ),
            },
        );
        let Some(issues) = issues else {
            desc(ui, "Revisando servicios, discos y temperatura…");
            return;
        };
        if serious == 0 {
            ui.horizontal_wrapped(|ui| {
                dot(ui, GREEN);
                ui.label(
                    "Ningún servicio falla, los discos tienen espacio y la temperatura es normal.",
                );
            });
        }
        for is in issues {
            inner(ui, |ui| {
                ui.horizontal_top(|ui| {
                    dot(ui, level_color(is.level));
                    ui.add(egui::Label::new(RichText::new(&is.title).font(bold(13.0))).wrap());
                });
                desc(ui, &is.detail);
                if is.fixes.is_empty() {
                    return;
                }
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    if g.health_busy.contains(&is.key) {
                        spinner(ui, 18.0);
                        return;
                    }
                    for (k, (label, fix)) in is.fixes.iter().enumerate() {
                        let main = k == 0 && !matches!(fix, Fix::Dismiss { .. });
                        let b = if main {
                            primary(label)
                        } else {
                            egui::Button::new(*label)
                        };
                        if ui.add(b).clicked() {
                            acts.push(Act::HealthFix(is.key.clone(), fix.clone()));
                        }
                    }
                });
            });
        }
    });
}

/// Número con coma decimal, como el resto de la app.
fn dec(x: f32, p: usize) -> String {
    format!("{x:.p$}").replace('.', ",")
}

fn governor_name(g: &str) -> &str {
    match g {
        "performance" => "Máximo",
        "powersave" => "Ahorro",
        "schedutil" | "ondemand" | "conservative" => "Automático",
        other => other,
    }
}

fn speed(b: Option<f64>) -> String {
    match b {
        Some(b) if b >= 1000.0 => format!("{}/s", fmt_bytes(b as u64)),
        Some(_) => "0 B/s".into(),
        None => "…".into(),
    }
}

impl App {
    pub(crate) fn view_hw(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let g = self.m.lock().unwrap();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let Some(h) = &g.hw else {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        spinner(ui, 18.0);
                        ui.label("Leyendo sensores…");
                    });
                });
                return;
            };

            // ── Procesador ──
            let c = &h.cpu;
            card(ui, |ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| title(ui, &c.model, 15.0),
                    |ui| pill(ui, &format!("{} hilos", c.threads), DIM),
                );
                let mut stats: Vec<(&str, String, String, Color32)> = vec![];
                if let Some(t) = c.temp {
                    let st = if t >= 90.0 {
                        "Muy caliente"
                    } else if t >= 80.0 {
                        "Caliente"
                    } else {
                        "Normal"
                    };
                    stats.push(("Temperatura", format!("{t:.0} °C"), st.into(), temp_color(t)));
                }
                stats.push((
                    "Uso",
                    c.usage.map_or("…".into(), |u| format!("{u:.0} %")),
                    c.load1.map_or(String::new(), |l| format!("carga {}", dec(l, 2))),
                    TEXT,
                ));
                if let Some(f) = c.freq {
                    let sub = c
                        .freq_max
                        .map(|m| format!("máx. {} GHz", dec(m / 1000.0, 1)))
                        .unwrap_or_default();
                    stats.push(("Frecuencia", format!("{} GHz", dec(f / 1000.0, 1)), sub, TEXT));
                }
                if let Some(gv) = &c.governor {
                    stats.push((
                        "Modo",
                        governor_name(gv).to_string(),
                        "se cambia en Servicios".into(),
                        TEXT,
                    ));
                }
                grid(ui, &stats, 140.0, 4, |ui, (l, v, sub, col)| stat(ui, l, v, sub, *col));
                if c.temp.is_some() {
                    ui.add_space(4.0);
                    history(ui, &g.cpu_hist);
                    ui.horizontal_wrapped(|ui| {
                        dot(ui, BLUE.gamma_multiply(0.7));
                        ui.label(RichText::new("Uso").color(DIM).size(11.5));
                        dot(ui, GREEN);
                        ui.label(
                            RichText::new("Temperatura (25–95 °C) · últimos 2 min")
                                .color(DIM)
                                .size(11.5),
                        );
                    });
                }
            });

            // ── Placa base y ventiladores ──
            card(ui, |ui| {
                title(ui, "Placa base y ventiladores", 15.0);
                let mut stats: Vec<(String, String, String, Color32)> = vec![];
                for r in &h.board {
                    stats.push((r.label.clone(), format!("{:.0} °C", r.value), String::new(), temp_color(r.value)));
                }
                for f in &h.fans {
                    stats.push((f.label.clone(), format!("{:.0} RPM", f.value), "girando".into(), TEXT));
                }
                if stats.is_empty() {
                    desc(
                        ui,
                        "No encontré sensores de la placa. Instala lm-sensors y ejecuta «sudo sensors-detect».",
                    );
                } else {
                    grid(ui, &stats, 140.0, 4, |ui, (l, v, sub, col)| stat(ui, l, v, sub, *col));
                }
                if h.fans_idle > 0 {
                    desc(
                        ui,
                        &format!(
                            "{} conector{} de ventilador a 0 RPM: vacíos o parados. Es normal si tu placa tiene más conectores que ventiladores.",
                            h.fans_idle,
                            if h.fans_idle == 1 { "" } else { "es" }
                        ),
                    );
                }
            });

            // ── Discos ──
            card(ui, |ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| title(ui, "Discos", 15.0),
                    |ui| {
                        if g.smart_busy {
                            spinner(ui, 18.0);
                        } else {
                            let label = if g.smart.is_some() { "Volver a revisar" } else { "Revisar salud" };
                            if ui.add(primary(label)).clicked() {
                                acts.push(Act::SmartCheck);
                            }
                        }
                    },
                );
                let when = g
                    .smart
                    .as_ref()
                    .map(|s| format!(" Última revisión: {}.", ago(hw::now_unix().saturating_sub(s.when))))
                    .unwrap_or_default();
                desc(
                    ui,
                    &format!(
                        "La salud sale del autodiagnóstico de cada disco (SMART). Pide tu contraseña porque necesita acceso directo al disco; solo lee, no cambia nada.{when}"
                    ),
                );
                for d in &h.disks {
                    let sh = g
                        .smart
                        .as_ref()
                        .and_then(|s| s.disks.iter().find(|x| x.name == d.name));
                    inner(ui, |ui| disk_row(ui, d, sh));
                }
            });
        });
    }
}

fn disk_row(ui: &mut egui::Ui, d: &hw::DiskLive, sh: Option<&hw::Health>) {
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| title(ui, &d.model, 14.0),
        |ui| {
            pill(ui, &fmt_bytes(d.size), DIM);
            pill(ui, d.kind, DIM);
        },
    );
    ui.horizontal_wrapped(|ui| {
        if let Some(t) = d.temp.or(sh.and_then(|s| s.temp)) {
            pill(ui, &format!("{t:.0} °C"), temp_color(t + 10.0));
        }
        pill(ui, &format!("Lee {}", speed(d.read_bps)), DIM);
        pill(ui, &format!("Escribe {}", speed(d.write_bps)), DIM);
    });
    if !d.mounts.is_empty() {
        desc(ui, &format!("Contiene: {}", d.mounts.join(", ")));
    }
    let Some(s) = sh else {
        desc(ui, "Salud sin revisar todavía.");
        return;
    };
    ui.add_space(2.0);
    let (txt, col) = match s.level() {
        0 => ("Salud: buena", GREEN),
        1 => ("Salud: necesita atención", ORANGE),
        _ => ("Salud: MALA", RED),
    };
    ui.horizontal_wrapped(|ui| {
        dot(ui, col);
        ui.label(RichText::new(txt).font(bold(13.0)).color(col));
    });
    if let Some(l) = s.life_used {
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.label(RichText::new("Vida útil usada").size(12.0));
            },
            |ui| {
                ui.label(RichText::new(format!("{l:.0} %")).color(DIM).size(12.0));
            },
        );
        let f = (l / 100.0).clamp(0.0, 1.0);
        bar(
            ui,
            &[(
                f.max(0.01),
                if l >= 90.0 {
                    RED
                } else if l >= 70.0 {
                    ORANGE
                } else {
                    GREEN
                },
            )],
        );
    }
    let mut facts = vec![];
    if let Some(w) = s.written {
        facts.push(format!("Escrito en total: {}", fmt_bytes(w)));
    }
    if let Some(hrs) = s.hours {
        facts.push(format!("Encendido: {hrs} h (unos {} días)", hrs / 24));
    }
    if !facts.is_empty() {
        desc(ui, &facts.join(" · "));
    }
    for p in &s.problems {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("⚠ {p}")).color(col).size(12.0));
        });
    }
}
