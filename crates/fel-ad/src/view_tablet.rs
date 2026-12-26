//! Pestaña Tablet: usar una tablet como segunda pantalla por WiFi.

use super::*;

fn status(ui: &mut egui::Ui, ok: bool, name: &str, value: &str) {
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            dot(ui, if ok { GREEN } else { DIM });
            ui.add(egui::Label::new(RichText::new(name).size(13.0)).truncate());
        },
        |ui| {
            ui.label(RichText::new(value).color(DIM).size(12.5));
        },
    );
}

impl App {
    pub(crate) fn view_tablet(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let g = self.m.lock().unwrap();
        let busy = g.tablet_busy;
        let Some(t) = g.tablet.clone() else {
            ui.horizontal(|ui| {
                spinner(ui, 18.0);
                ui.label("Buscando Sunshine…");
            });
            return;
        };
        drop(g);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !t.installed {
                    card(ui, |ui| {
                        title(ui, "Falta instalar Sunshine", 15.0);
                        desc(ui, "Sunshine envía la imagen del PC a la tablet por WiFi. Descarga el paquete .deb para Ubuntu 24.04, instálalo y vuelve aquí.");
                        if ui.add(primary("Descargar Sunshine")).clicked() {
                            acts.push(Act::Open(
                                "xdg-open",
                                &["https://github.com/LizardByte/Sunshine/releases/latest"],
                            ));
                        }
                    });
                    return;
                }

                // ── Interruptor general ──
                card(ui, |ui| {
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| title(ui, "Tablet como segunda pantalla", 15.0),
                        |ui| {
                            if busy {
                                spinner(ui, 20.0);
                            } else if (t.on() || t.screen.is_some() || t.free_port)
                                && switch(ui, t.on(), false)
                            {
                                acts.push(Act::Tablet(!t.on()));
                            }
                        },
                    );
                    desc(ui, "Crea una pantalla extra de 1280x720 y la envía por WiFi, sin cables. Al reiniciar el PC se apaga sola.");
                    if t.screen.is_none() && !t.free_port {
                        ui.label(RichText::new("No hay ningún puerto de vídeo libre para crearla.").color(ORANGE));
                    }
                    ui.add_space(4.0);
                    status(ui, t.screen.is_some(), "Pantalla virtual", t.screen.as_deref().unwrap_or("Apagada"));
                    status(ui, t.running, "Sunshine", if t.running { "En marcha" } else { "Apagado" });
                    status(ui, t.streaming, "Tablet", if t.streaming { "Conectada" } else { "Sin conectar" });
                    if t.screen.is_some() && !t.running && !busy {
                        ui.add_space(4.0);
                        if ui.button("Quitar la pantalla virtual").clicked() {
                            acts.push(Act::Tablet(false));
                        }
                    }
                });

                // ── Conexión ──
                card(ui, |ui| {
                    title(ui, "Conectar la tablet", 14.5);
                    if t.devices.is_empty() {
                        desc(ui, "La primera vez: instala Moonlight en la tablet, toca tu PC y escribe aquí, en «Emparejar», el número que te muestre.");
                    } else {
                        desc(ui, &format!("Abre Moonlight en la tablet, toca «{}» y entra a Desktop.", t.host));
                        desc(ui, &format!("Ya emparejados: {}.", t.devices.join(", ")));
                    }
                    if let Some(ip) = &t.ip {
                        ui.add_space(2.0);
                        egui::Sides::new().shrink_left().truncate().show(
                            ui,
                            |ui| {
                                ui.label(RichText::new("Si tu PC no aparece, añade esta IP:").color(DIM).size(12.5));
                            },
                            |ui| {
                                ui.label(RichText::new(ip).font(bold(13.5)));
                            },
                        );
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let b = ui.add_enabled(t.running, egui::Button::new("Emparejar una tablet"));
                        if b.on_disabled_hover_text("Enciende primero la pantalla").clicked() {
                            acts.push(Act::Open("xdg-open", &["https://localhost:47990/pin"]));
                        }
                        if t.cosmic_settings && ui.button("Ordenar pantallas").clicked() {
                            acts.push(Act::Open("cosmic-settings", &["displays"]));
                        }
                    });
                });

                // ── Sonido ──
                card(ui, |ui| {
                    title(ui, "Dónde suena el audio", 14.5);
                    ui.horizontal_wrapped(|ui| {
                        for (pc, name) in [(true, "En el PC"), (false, "En la tablet")] {
                            let sel = t.audio_pc == pc;
                            let b = egui::Button::new(
                                RichText::new(name).color(if sel { Color32::WHITE } else { TEXT }),
                            )
                            .fill(if sel { BLUE } else { CARD2 });
                            if ui.add_enabled(!busy, b).clicked() && !sel {
                                acts.push(Act::TabletAudio(pc));
                            }
                        }
                    });
                    if t.audio_reconnect {
                        desc(ui, "La primera vez que lo pases a la tablet tendrás que volver a entrar desde Moonlight. Después, el cambio es al instante.");
                    } else {
                        desc(ui, "Cambia al instante, sin desconectar la tablet.");
                    }
                });

                // ── Calidad ──
                card(ui, |ui| {
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| title(ui, "Para que vaya fluido", 14.5),
                        |ui| match t.wifi_mhz {
                            Some(f) if f < 3000 => pill(ui, "WiFi 2,4 GHz", ORANGE),
                            Some(f) if f < 5925 => pill(ui, "WiFi 5 GHz", GREEN),
                            Some(_) => pill(ui, "WiFi 6 GHz", GREEN),
                            None => {}
                        },
                    );
                    if t.wifi_mhz.is_some_and(|f| f < 3000) {
                        desc(ui, "El PC está en la banda de 2,4 GHz, la más lenta y con más interferencias. Si tu router tiene red de 5 GHz, conéctalo a ella.");
                    }
                    desc(ui, "En los ajustes de Moonlight: 720p, 60 FPS, 5–8 Mbps y códec H.264. Si se traba, baja a 30 FPS.");
                });
            });
    }
}
