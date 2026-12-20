//! Servicios en segundo plano: estado, RAM y control (encendido ahora / al arrancar).

use crate::sys;

#[derive(Clone, Copy, PartialEq)]
pub enum Ctl {
    /// Servicio systemd normal.
    Systemd(&'static str),
    /// Servicio de un snap.
    Snap(&'static str, &'static str), // (snap, unidad systemd)
    /// Motor de Docker: "siempre" o "bajo demanda" (activación por socket).
    Docker,
    /// Esperar a la red durante el arranque (solo ajuste de arranque).
    WaitOnline,
}

#[derive(Clone)]
pub struct Def {
    pub name: &'static str,
    pub desc: &'static str,
    pub ctl: Ctl,
}

#[derive(Clone, Default)]
pub struct State {
    pub active: bool,
    pub at_boot: bool,
    pub mem: u64,
    pub present: bool,
}

pub fn defs() -> Vec<Def> {
    vec![
        Def {
            name: "Docker (motor)",
            desc: "Motor de contenedores. «Bajo demanda» arranca Docker solo cuando lo usas y acelera el inicio del sistema ~8 s. Los contenedores se controlan en la pestaña Docker.",
            ctl: Ctl::Docker,
        },
        Def {
            name: "Whisper (dictado por voz)",
            desc: "Reconocimiento de voz local. Ocupa ~1 GB de RAM aunque no dictes.",
            ctl: Ctl::Snap("whisper-stt", "snap.whisper-stt.whisper-stt.service"),
        },
        Def {
            name: "MySQL",
            desc: "Base de datos local.",
            ctl: Ctl::Systemd("mysql.service"),
        },
        Def {
            name: "PostgreSQL",
            desc: "Base de datos local.",
            ctl: Ctl::Systemd("postgresql.service"),
        },
        Def {
            name: "Apache",
            desc: "Servidor web local (puerto 80).",
            ctl: Ctl::Systemd("apache2.service"),
        },
        Def {
            name: "Nginx",
            desc: "Servidor web local.",
            ctl: Ctl::Systemd("nginx.service"),
        },
        Def {
            name: "Redis",
            desc: "Base de datos en memoria.",
            ctl: Ctl::Systemd("redis-server.service"),
        },
        Def {
            name: "TeamViewer",
            desc: "Escucha conexiones remotas todo el tiempo.",
            ctl: Ctl::Systemd("teamviewerd.service"),
        },
        Def {
            name: "Máquinas virtuales (libvirt)",
            desc: "Gestor de máquinas virtuales.",
            ctl: Ctl::Systemd("libvirtd.service"),
        },
        Def {
            name: "Esperar a la red al arrancar",
            desc: "El inicio se detiene ~6 s hasta tener internet. Desactivado, la red conecta igual, en paralelo.",
            ctl: Ctl::WaitOnline,
        },
    ]
}

/// Unidades que se pueden encender/apagar (para la regla de polkit).
pub fn units() -> Vec<&'static str> {
    let mut v = vec!["docker.service", "docker.socket", "containerd.service"];
    for d in defs() {
        if let Ctl::Systemd(u) | Ctl::Snap(_, u) = d.ctl {
            v.push(u);
        }
    }
    v
}

fn is_active(u: &str) -> bool {
    sys::run("systemctl", &["is-active", u])
        .map(|s| s.trim() == "active")
        .unwrap_or(false)
}

fn is_enabled(u: &str) -> Option<bool> {
    let out = std::process::Command::new("systemctl")
        .args(["is-enabled", u])
        .output()
        .ok()?;
    match String::from_utf8_lossy(&out.stdout).trim() {
        "enabled" | "enabled-runtime" | "static" | "alias" => Some(true),
        "disabled" | "masked" | "indirect" => Some(false),
        _ => None,
    }
}

fn mem_of(u: &str) -> u64 {
    sys::run("systemctl", &["show", u, "-p", "MemoryCurrent", "--value"])
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

pub fn read(d: &Def) -> State {
    match d.ctl {
        Ctl::Systemd(u) | Ctl::Snap(_, u) => {
            let Some(en) = is_enabled(u) else {
                return State::default();
            };
            State {
                active: is_active(u),
                at_boot: en,
                mem: mem_of(u),
                present: true,
            }
        }
        Ctl::Docker => {
            let Some(en) = is_enabled("docker.service") else {
                return State::default();
            };
            let active = is_active("docker.service");
            // Motor + contenedores (todo cuelga de system.slice/docker-*.scope).
            let mut mem = mem_of("docker.service") + mem_of("containerd.service");
            if active && let Ok(rd) = std::fs::read_dir("/sys/fs/cgroup/system.slice") {
                for e in rd.flatten() {
                    let n = e.file_name();
                    if n.to_string_lossy().starts_with("docker-") {
                        mem += std::fs::read_to_string(e.path().join("memory.current"))
                            .ok()
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .unwrap_or(0);
                    }
                }
            }
            State {
                active,
                at_boot: en,
                mem,
                present: true,
            }
        }
        Ctl::WaitOnline => {
            let Some(en) = is_enabled("NetworkManager-wait-online.service") else {
                return State::default();
            };
            State {
                active: en,
                at_boot: en,
                mem: 0,
                present: true,
            }
        }
    }
}

/// systemctl start/stop/restart de unidades del sistema, pidiendo la contraseña
/// **una sola vez** para todas.
///
/// Solo se llama a `systemctl` directamente si la regla «sin contraseña» está
/// instalada y cubre todas las unidades: si no, en COSMIC `systemctl` abre una
/// ventana de contraseña **por cada unidad** (incluso con `--no-ask-password`).
/// En ese caso va todo junto en un único `pkexec`.
pub fn unit_ctl(verb: &str, units: &[&str]) -> Result<(), String> {
    if units.is_empty() {
        return Ok(());
    }
    if direct_ok(verb, units, nopass_installed()) {
        let mut args = vec!["--no-ask-password", verb];
        args.extend_from_slice(units);
        if sys::run_ok("systemctl", &args).is_ok() {
            return Ok(());
        }
    }
    sys::as_root(&root_script(verb, units))
}

/// ¿Se puede llamar a `systemctl` sin que pida contraseña?
fn direct_ok(verb: &str, list: &[&str], nopass: bool) -> bool {
    let covered = units();
    nopass
        && matches!(verb, "start" | "stop" | "restart")
        && list.iter().all(|u| covered.contains(u))
}

/// Orden para `pkexec`: todas las unidades en un solo `systemctl`, entre comillas.
fn root_script(verb: &str, units: &[&str]) -> String {
    let quoted: Vec<String> = units
        .iter()
        .map(|u| format!("'{}'", u.replace('\'', "")))
        .collect();
    format!("systemctl {verb} {}", quoted.join(" "))
}

/// Unidades systemd que hay que encender/apagar para un servicio.
fn run_units(d: &Def) -> Vec<&'static str> {
    match d.ctl {
        Ctl::Systemd(u) | Ctl::Snap(_, u) => vec![u],
        // Parar también el socket: si no, cualquier `docker …` lo reencendería.
        Ctl::Docker => vec!["docker.socket", "docker.service"],
        Ctl::WaitOnline => vec![],
    }
}

/// Encender/apagar ahora.
pub fn set_running(d: &Def, on: bool) -> Result<(), String> {
    set_running_many(std::slice::from_ref(d), on)
}

/// Encender/apagar varios servicios a la vez, con una sola orden
/// (como mucho una contraseña).
pub fn set_running_many(defs: &[Def], on: bool) -> Result<(), String> {
    let units: Vec<&str> = defs.iter().flat_map(run_units).collect();
    if units.is_empty() {
        return Ok(());
    }
    unit_ctl(if on { "start" } else { "stop" }, &units)
}

/// Activar/desactivar en el arranque.
pub fn set_boot(d: &Def, on: bool) -> Result<(), String> {
    match d.ctl {
        Ctl::Systemd(u) => sys::as_root(&format!(
            "systemctl {} {u}",
            if on { "enable" } else { "disable" }
        )),
        Ctl::Snap(s, _) => sys::as_root(&format!(
            "snap {} {s}",
            if on {
                "start --enable"
            } else {
                "stop --disable"
            }
        )),
        Ctl::Docker => sys::as_root(if on {
            "systemctl enable docker.service docker.socket"
        } else {
            "systemctl disable docker.service && systemctl enable docker.socket"
        }),
        Ctl::WaitOnline => sys::as_root(&format!(
            "systemctl {} NetworkManager-wait-online.service",
            if on { "enable" } else { "disable" }
        )),
    }
}

// ───────────────────────── Sin contraseña (polkit) ─────────────────────────

const RULE_PATH: &str = "/etc/polkit-1/rules.d/49-fel-ad.rules";
/// Marca legible por el usuario: la carpeta de reglas de polkit solo la puede leer root,
/// así que sin esta marca la app no sabría si la regla está instalada.
const MARK_PATH: &str = "/etc/fel-ad/sin-contrasena";

pub fn nopass_installed() -> bool {
    std::path::Path::new(MARK_PATH).exists() || std::path::Path::new(RULE_PATH).exists()
}

/// Regla polkit: el usuario actual, en sesión local activa, puede encender/apagar
/// (start/stop/restart) SOLO las unidades listadas, sin contraseña.
pub fn install_nopass() -> Result<(), String> {
    let user = std::env::var("USER").map_err(|_| "No sé qué usuario eres".to_string())?;
    if !user
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("Nombre de usuario no soportado".into());
    }
    let units = units()
        .iter()
        .map(|u| format!("\"{u}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let rule = format!(
        r#"// Felpil Admin (fel-ad): encender/apagar estos servicios sin contraseña.
// Para quitarlo: sudo rm {RULE_PATH} {MARK_PATH}
polkit.addRule(function(action, subject) {{
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "{user}" && subject.local && subject.active) {{
        var units = [{units}];
        var verb = action.lookup("verb");
        if (units.indexOf(action.lookup("unit")) >= 0 &&
            (verb == "start" || verb == "stop" || verb == "restart")) {{
            return polkit.Result.YES;
        }}
    }}
}});
"#
    );
    // Carpeta privada del usuario (0700), no /tmp compartido.
    let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "Falta XDG_RUNTIME_DIR".to_string())?;
    let tmp = std::path::Path::new(&dir).join("fel-ad.rules");
    std::fs::write(&tmp, rule).map_err(|e| e.to_string())?;
    sys::as_root(&format!(
        "install -m 644 -o root -g root '{}' {RULE_PATH} && install -D -m 644 /dev/null {MARK_PATH}",
        tmp.display()
    ))
}

pub fn remove_nopass() -> Result<(), String> {
    sys::as_root(&format!(
        "rm -f {RULE_PATH} {MARK_PATH}; rmdir /etc/fel-ad 2>/dev/null; true"
    ))
}

// ───────────────────────── Perfil de energía ─────────────────────────

pub fn power_profile() -> Option<String> {
    if let Some(s) = sys::run("system76-power", &["profile"]) {
        return Some(s.split(':').nth(1)?.trim().to_lowercase());
    }
    // Otras distros: power-profiles-daemon ("power-saver" | "balanced" | "performance")
    let s = sys::run("powerprofilesctl", &["get"])?;
    Some(match s.trim() {
        "power-saver" => "battery".into(),
        other => other.to_string(),
    })
}

pub fn set_power_profile(p: &str) -> Result<(), String> {
    if sys::has("system76-power") {
        return match sys::run_ok("system76-power", &["profile", p]) {
            // system76-power también intenta ahorrar energía en los puertos SATA, y algunos
            // chipsets (p. ej. AMD serie 400) rechazan ese ajuste en los puertos vacíos. Ese
            // paso es secundario: si el perfil quedó aplicado, no es un fallo.
            Err(e)
                if e.contains("link time power management")
                    && power_profile().as_deref() == Some(p) =>
            {
                Ok(())
            }
            r => r,
        };
    }
    let p = if p == "battery" { "power-saver" } else { p };
    sys::run_ok("powerprofilesctl", &["set", p])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unidades_para_encender_varios() {
        let d = defs();
        let pick = |n: &str| d.iter().find(|x| x.name.starts_with(n)).unwrap().clone();
        let units: Vec<&str> = [pick("Docker"), pick("MySQL"), pick("Whisper")]
            .iter()
            .flat_map(run_units)
            .collect();
        assert_eq!(
            units,
            [
                "docker.socket",
                "docker.service",
                "mysql.service",
                "snap.whisper-stt.whisper-stt.service"
            ]
        );
        let wait: Vec<Def> = d.into_iter().filter(|x| x.ctl == Ctl::WaitOnline).collect();
        assert!(wait.iter().flat_map(run_units).next().is_none());
    }

    #[test]
    fn una_sola_contrasena() {
        let all = ["docker.socket", "mysql.service", "apache2.service"];
        // Sin la regla: nunca systemctl directo (abriría una ventana por unidad).
        assert!(!direct_ok("stop", &all, false));
        // Con la regla: directo solo si la cubre.
        assert!(direct_ok("stop", &all, true));
        assert!(!direct_ok("stop", &["otra.service"], true));
        assert!(!direct_ok("enable", &all, true));
        // Todo en una sola orden de root.
        assert_eq!(
            root_script("stop", &all),
            "systemctl stop 'docker.socket' 'mysql.service' 'apache2.service'"
        );
        assert_eq!(
            root_script("restart", &["a'b.service"]),
            "systemctl restart 'ab.service'"
        );
    }
}
