//! Salud del sistema: servicios que fallan, discos llenos o con problemas,
//! temperatura y reinicios pendientes. Cada aviso trae su explicación en
//! lenguaje claro y, cuando se puede, un arreglo de un clic.

use crate::{hw, sys};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Level {
    Info,
    Warn,
    Bad,
}

#[derive(Clone, Debug)]
pub enum Fix {
    /// Reiniciar la unidad.
    Retry { unit: String, user: bool },
    /// Desactivar una unidad de usuario (no del sistema).
    DisableUser { unit: String },
    /// Ocultar una entrada de arranque automático (XDG `Hidden=true`).
    HideAutostart { unit: String, desktop: String },
    /// Olvidar el fallo (`reset-failed`): vuelve a avisar si falla otra vez.
    Dismiss { unit: String, user: bool },
    /// Ir a una pestaña.
    Goto(&'static str),
}

#[derive(Clone)]
pub struct Issue {
    pub key: String,
    pub level: Level,
    pub title: String,
    pub detail: String,
    pub fixes: Vec<(&'static str, Fix)>,
}

/// Datos que ya tiene la app y la revisión reutiliza.
pub struct Inputs<'a> {
    pub disks: &'a [sys::Disk],
    pub cpu_temp: Option<f32>,
    pub smart: Option<&'a hw::SmartCache>,
}

pub fn check(i: &Inputs) -> Vec<Issue> {
    let mut v = vec![];
    for user in [false, true] {
        for (unit, desc) in failed_units(user) {
            v.push(unit_issue(&unit, &desc, user));
        }
    }
    for d in i.disks {
        let f = d.used as f32 / d.total.max(1) as f32;
        if f > 0.9 {
            let name = if d.mount == "/" {
                "del sistema"
            } else {
                &d.mount
            };
            v.push(Issue {
                key: format!("disk:{}", d.mount),
                level: if f > 0.95 { Level::Bad } else { Level::Warn },
                title: format!("Disco {name} casi lleno ({:.0} %)", f * 100.0),
                detail: "Con poco espacio libre el sistema se vuelve lento y las actualizaciones pueden fallar.".into(),
                fixes: vec![("Liberar espacio", Fix::Goto("limpieza"))],
            });
        }
    }
    match i.smart {
        Some(c) => {
            for d in c.disks.iter().filter(|d| d.level() > 0) {
                v.push(Issue {
                    key: format!("smart:{}", d.name),
                    level: if d.level() > 1 { Level::Bad } else { Level::Warn },
                    title: format!("{}: revisa su salud", d.model),
                    detail: d.problems.join(" · "),
                    fixes: vec![("Ver discos", Fix::Goto("hardware"))],
                });
            }
            let days = hw::now_unix().saturating_sub(c.when) / 86_400;
            if days > 30 {
                v.push(Issue {
                    key: "smart:old".into(),
                    level: Level::Info,
                    title: format!("Hace {days} días que no revisas los discos"),
                    detail: "Una revisión al mes avisa a tiempo si un disco empieza a fallar.".into(),
                    fixes: vec![("Revisar", Fix::Goto("hardware"))],
                });
            }
        }
        None => v.push(Issue {
            key: "smart:never".into(),
            level: Level::Info,
            title: "Aún no has revisado la salud de los discos".into(),
            detail: "Cada disco guarda su propio diagnóstico (SMART). Revisarlo avisa a tiempo si empieza a fallar.".into(),
            fixes: vec![("Revisar", Fix::Goto("hardware"))],
        }),
    }
    if let Some(t) = i.cpu_temp.filter(|t| *t >= 90.0) {
        v.push(Issue {
            key: "cpu:temp".into(),
            level: Level::Bad,
            title: format!("Procesador muy caliente ({t:.0} °C)"),
            detail: "Revisa que el ventilador del procesador gire y que no haya polvo.".into(),
            fixes: vec![("Ver hardware", Fix::Goto("hardware"))],
        });
    }
    if Path::new("/var/run/reboot-required").exists() {
        let pkgs = std::fs::read_to_string("/var/run/reboot-required.pkgs").unwrap_or_default();
        let list: Vec<&str> = pkgs.lines().take(3).collect();
        v.push(Issue {
            key: "reboot".into(),
            level: Level::Info,
            title: "Reinicio pendiente".into(),
            detail: if list.is_empty() {
                "Hay actualizaciones que se aplican al reiniciar.".into()
            } else {
                format!(
                    "Actualizaciones que se aplican al reiniciar: {}.",
                    list.join(", ")
                )
            },
            fixes: vec![],
        });
    }
    v.sort_by(|a, b| b.level.partial_cmp(&a.level).unwrap());
    v
}

fn ctl(user: bool) -> Vec<&'static str> {
    if user { vec!["--user"] } else { vec![] }
}

fn failed_units(user: bool) -> Vec<(String, String)> {
    let mut args = ctl(user);
    args.extend(["list-units", "--failed", "--plain", "--no-legend", "--full"]);
    sys::run("systemctl", &args)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let unit = it.next()?.to_string();
            let desc: Vec<&str> = it.skip(3).collect();
            Some((unit, desc.join(" ")))
        })
        .collect()
}

fn show(unit: &str, user: bool, prop: &str) -> Option<String> {
    let mut args = ctl(user);
    let p = format!("--property={prop}");
    args.extend(["show", "--value", p.as_str(), unit]);
    sys::run("systemctl", &args)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Última línea útil del registro (no las de systemd).
fn last_log(unit: &str, user: bool) -> Option<String> {
    let mut args = if user { vec!["--user"] } else { vec![] };
    args.extend([
        "-b",
        "-u",
        unit,
        "-n",
        "40",
        "-o",
        "cat",
        "--no-pager",
        "-q",
    ]);
    let out = sys::run("journalctl", &args)?;
    out.lines()
        .rev()
        .map(str::trim)
        .find(|l| {
            !l.is_empty()
                && !l.contains(unit)
                && ![
                    "Failed to start",
                    "Starting ",
                    "Started ",
                    "Stopped ",
                    "Finished ",
                ]
                .iter()
                .any(|p| l.starts_with(p))
        })
        .map(|l| {
            let mut s: String = l.chars().take(160).collect();
            if l.chars().count() > 160 {
                s.push('…');
            }
            s
        })
}

fn unit_issue(unit: &str, desc: &str, user: bool) -> Issue {
    let autostart = user && unit.starts_with("app-") && unit.ends_with("@autostart.service");
    let code = show(unit, user, "ExecMainStatus").and_then(|c| c.parse::<i32>().ok());
    let name = if desc.is_empty() {
        unit.to_string()
    } else {
        desc.to_string()
    };
    let detail = if unit.contains("hidpi") {
        "Es un ayudante de System76 hecho para GNOME. En COSMIC no hace nada y falla en cada \
         inicio de sesión: puedes desactivarlo sin problema."
            .to_string()
    } else if code == Some(127) {
        if autostart {
            "Intenta abrir un programa que ya no está instalado: quedó su arranque automático \
             después de desinstalarlo. Desactivarlo es seguro."
                .to_string()
        } else {
            "Intenta abrir un programa que ya no está instalado (código 127).".to_string()
        }
    } else {
        match last_log(unit, user) {
            Some(l) => format!("Último mensaje: «{l}»"),
            None => match code {
                Some(c) if c != 0 => format!("Terminó con error (código {c})."),
                _ => "Falló al arrancar.".to_string(),
            },
        }
    };
    let src = show(unit, user, "SourcePath");
    // Entradas de arranque automático: el nombre del archivo las distingue
    // (hidpi-daemon y hidpi-frontend comparten descripción).
    let name = match (&src, autostart) {
        (Some(p), true) => Path::new(p)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(name),
        _ => name,
    };
    let mut fixes = vec![];
    match (autostart, src) {
        (true, Some(src)) if src.ends_with(".desktop") => fixes.push((
            "Desactivar",
            Fix::HideAutostart {
                unit: unit.into(),
                desktop: src,
            },
        )),
        _ if user => fixes.push(("Desactivar", Fix::DisableUser { unit: unit.into() })),
        _ => {}
    }
    if code != Some(127) && !unit.contains("hidpi") {
        fixes.insert(
            0,
            (
                "Reintentar",
                Fix::Retry {
                    unit: unit.into(),
                    user,
                },
            ),
        );
    }
    fixes.push((
        "Ocultar aviso",
        Fix::Dismiss {
            unit: unit.into(),
            user,
        },
    ));
    Issue {
        key: format!("unit:{unit}"),
        level: Level::Warn,
        title: format!(
            "{} {}",
            if autostart {
                "Falla al iniciar sesión:"
            } else {
                "Servicio con fallos:"
            },
            name
        ),
        detail,
        fixes,
    }
}

fn systemctl(user: bool, a: &[&str]) -> Result<(), String> {
    if user {
        let mut args = vec!["--user"];
        args.extend_from_slice(a);
        return sys::run_ok("systemctl", &args);
    }
    let mut args = vec!["--no-ask-password"];
    args.extend_from_slice(a);
    if sys::run_ok("systemctl", &args).is_ok() {
        return Ok(());
    }
    let quoted: Vec<String> = a
        .iter()
        .map(|x| format!("'{}'", x.replace('\'', "")))
        .collect();
    sys::as_root(&format!("systemctl {}", quoted.join(" ")))
}

/// Aplica un arreglo. Devuelve el mensaje para el usuario.
pub fn apply(f: &Fix) -> Result<String, String> {
    match f {
        Fix::Retry { unit, user } => {
            systemctl(*user, &["restart", unit])?;
            let mut a = ctl(*user);
            a.extend(["is-failed", "--quiet", unit.as_str()]);
            if sys::run_ok("systemctl", &a).is_ok() {
                Err("Volvió a fallar".into())
            } else {
                Ok("Funciona de nuevo".into())
            }
        }
        Fix::DisableUser { unit } => {
            systemctl(true, &["disable", "--now", unit])?;
            let _ = systemctl(true, &["reset-failed", unit]);
            Ok("Desactivado".into())
        }
        Fix::HideAutostart { unit, desktop } => {
            let file = Path::new(desktop)
                .file_name()
                .ok_or("Entrada no válida")?
                .to_string_lossy()
                .into_owned();
            let dir = sys::home().join(".config/autostart");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            // Un archivo con el mismo nombre en ~/.config/autostart y Hidden=true anula el del
            // sistema solo para este usuario. Para deshacerlo basta con borrarlo.
            std::fs::write(
                dir.join(&file),
                format!(
                    "[Desktop Entry]\nType=Application\nName={file}\nHidden=true\n\
                     # Desactivado por Felpil Admin. Borra este archivo para reactivarlo.\n"
                ),
            )
            .map_err(|e| e.to_string())?;
            let _ = systemctl(true, &["reset-failed", unit]);
            Ok("No volverá a arrancar al iniciar sesión".into())
        }
        Fix::Dismiss { unit, user } => {
            systemctl(*user, &["reset-failed", unit])?;
            Ok("Aviso ocultado".into())
        }
        Fix::Goto(_) => Ok(String::new()),
    }
}
