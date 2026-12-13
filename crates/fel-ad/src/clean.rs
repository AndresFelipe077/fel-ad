//! Elementos de limpieza: cada uno sabe medirse y limpiarse.

use crate::sys::{self, dir_size, empty_dir, home};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq)]
pub enum Tag {
    /// Se regenera solo, sin coste apreciable.
    Safe,
    /// Se vuelve a descargar o compilar cuando haga falta (cuesta tiempo/red).
    Redo,
    /// Requiere contraseña de administrador.
    Root,
}

#[derive(Clone)]
pub enum Kind {
    Dirs(Vec<PathBuf>),
    FlatpakCaches,
    RustTargets,
    DockerBuild,
    DockerImages,
    Apt,
    Journal,
    Crash,
}

#[derive(Clone)]
pub struct Def {
    pub name: &'static str,
    pub desc: &'static str,
    pub tag: Tag,
    pub kind: Kind,
    /// Proceso que debe estar cerrado para limpiar sin romper nada.
    pub needs_closed: Option<(&'static str, &'static str)>,
    pub default_on: bool,
}

pub fn defs() -> Vec<Def> {
    let h = home();
    let c = h.join(".cache");
    let mut v = vec![
        Def {
            name: "Paquetes descargados de APT",
            desc: "Instaladores .deb de actualizaciones ya aplicadas. No se usan más.",
            tag: Tag::Root,
            kind: Kind::Apt,
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Docker: caché de compilación",
            desc: "Capas intermedias de `docker build`. Solo hace más lento el próximo build.",
            tag: Tag::Redo,
            kind: Kind::DockerBuild,
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Docker: imágenes sin usar",
            desc: "Imágenes que ningún contenedor usa (versiones viejas de Supabase, etc.). Tus contenedores y datos no se tocan.",
            tag: Tag::Redo,
            kind: Kind::DockerImages,
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Compilaciones de Rust (target/)",
            desc: "Archivos intermedios de `cargo build`. Los programas instalados siguen funcionando.",
            tag: Tag::Redo,
            kind: Kind::RustTargets,
            needs_closed: None,
            default_on: false,
        },
        Def {
            name: "Caché de Brave",
            desc: "Páginas e imágenes guardadas. No borra contraseñas, historial ni sesiones.",
            tag: Tag::Safe,
            kind: Kind::Dirs(vec![c.join("BraveSoftware")]),
            needs_closed: Some(("brave", "Cierra Brave para limpiarla")),
            default_on: true,
        },
        Def {
            name: "Cachés de apps Flatpak",
            desc: "Chrome, Android Studio, ZapZap… Se omiten las apps que estén abiertas.",
            tag: Tag::Safe,
            kind: Kind::FlatpakCaches,
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Cachés de Python (uv) y JavaScript (npm, pnpm)",
            desc: "Paquetes descargados. Se vuelven a bajar al instalar dependencias.",
            tag: Tag::Redo,
            kind: Kind::Dirs(vec![
                c.join("uv"),
                c.join("pnpm"),
                h.join(".npm/_cacache"),
                h.join(".npm/_npx"),
            ]),
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Caché de Gradle",
            desc: "Dependencias de Android/Java. Se vuelven a bajar en el próximo build.",
            tag: Tag::Redo,
            kind: Kind::Dirs(vec![h.join(".gradle/caches")]),
            needs_closed: Some(("java", "Cierra Android Studio / Gradle")),
            default_on: false,
        },
        Def {
            name: "Miniaturas y caché de la tienda",
            desc: "Vistas previas de imágenes y datos de COSMIC Store. Se regeneran solos.",
            tag: Tag::Safe,
            kind: Kind::Dirs(vec![c.join("thumbnails"), c.join("cosmic-store")]),
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Registros del sistema (journal)",
            desc: "Deja solo los últimos 200 MB de registros.",
            tag: Tag::Root,
            kind: Kind::Journal,
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Informes de fallos",
            desc: "Volcados de programas que se cerraron mal (/var/crash).",
            tag: Tag::Root,
            kind: Kind::Crash,
            needs_closed: None,
            default_on: true,
        },
        Def {
            name: "Papelera",
            desc: "Archivos que ya mandaste a la papelera. Esto sí es definitivo.",
            tag: Tag::Safe,
            kind: Kind::Dirs(vec![
                h.join(".local/share/Trash/files"),
                h.join(".local/share/Trash/info"),
            ]),
            needs_closed: None,
            default_on: false,
        },
    ];
    // Solo mostramos lo que existe en este equipo.
    let docker = sys::has("docker");
    v.retain(|d| match &d.kind {
        Kind::DockerBuild | Kind::DockerImages => docker,
        _ => true,
    });
    v
}

fn flatpak_cache_dirs() -> Vec<PathBuf> {
    let running = sys::flatpak_running();
    let base = home().join(".var/app");
    let Ok(rd) = std::fs::read_dir(&base) else {
        return vec![];
    };
    rd.flatten()
        .filter(|e| {
            !running
                .iter()
                .any(|r| *r == e.file_name().to_string_lossy())
        })
        .map(|e| e.path().join("cache"))
        .filter(|p| p.is_dir())
        .collect()
}

/// Proyectos Cargo bajo ~ (hasta 4 niveles) con carpeta target/.
pub fn rust_targets() -> Vec<PathBuf> {
    fn walk(dir: &std::path::Path, depth: u32, out: &mut Vec<PathBuf>) {
        if depth > 4 {
            return;
        }
        if dir.join("Cargo.toml").is_file() && dir.join("target").is_dir() {
            out.push(dir.join("target"));
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name();
            let n = name.to_string_lossy();
            if n.starts_with('.') || n == "node_modules" || n == "target" {
                continue;
            }
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                walk(&e.path(), depth + 1, out);
            }
        }
    }
    let mut out = vec![];
    walk(&home(), 0, &mut out);
    out
}

fn docker_df(kind: &str) -> u64 {
    sys::run("docker", &["system", "df", "--format", "{{json .}}"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v["Type"] == kind)
        .map(|v| sys::parse_human(v["Reclaimable"].as_str().unwrap_or("")))
        .unwrap_or(0)
}

fn journal_size() -> u64 {
    // "Archived and active journals take up 805.4M in the file system."
    sys::run("journalctl", &["--disk-usage"])
        .and_then(|s| s.split("take up ").nth(1).map(|r| sys::parse_human(r)))
        .unwrap_or(0)
}

/// Lo que se puede recuperar (bytes).
pub fn measure(k: &Kind) -> u64 {
    match k {
        Kind::Dirs(ps) => ps.iter().map(|p| dir_size(p).saturating_sub(4096)).sum(),
        Kind::FlatpakCaches => flatpak_cache_dirs().iter().map(|p| dir_size(p)).sum(),
        Kind::RustTargets => rust_targets().iter().map(|p| dir_size(p)).sum(),
        // Si Docker está apagado no lo despertamos (activación por socket).
        Kind::DockerBuild | Kind::DockerImages if !crate::docker::daemon_active() => 0,
        Kind::DockerBuild => docker_df("Build Cache"),
        Kind::DockerImages => docker_df("Images"),
        Kind::Apt => {
            let base = std::path::Path::new("/var/cache/apt");
            let mut s = dir_size(&base.join("archives"));
            for f in ["pkgcache.bin", "srcpkgcache.bin"] {
                s += dir_size(&base.join(f));
            }
            s.saturating_sub(8192)
        }
        Kind::Journal => journal_size().saturating_sub(200_000_000),
        Kind::Crash => dir_size(std::path::Path::new("/var/crash")).saturating_sub(4096),
    }
}

/// Comando root (se agrupan todos en una sola contraseña).
pub fn root_cmd(k: &Kind) -> Option<&'static str> {
    match k {
        Kind::Apt => Some("apt-get clean"),
        Kind::Journal => Some("journalctl --vacuum-size=200M"),
        Kind::Crash => Some("find /var/crash -mindepth 1 -maxdepth 1 -type f -delete"),
        _ => None,
    }
}

pub fn clean_user(k: &Kind) -> Result<(), String> {
    match k {
        Kind::Dirs(ps) => {
            ps.iter().for_each(|p| empty_dir(p));
            Ok(())
        }
        Kind::FlatpakCaches => {
            flatpak_cache_dirs().iter().for_each(|p| empty_dir(p));
            Ok(())
        }
        Kind::RustTargets => {
            for t in rust_targets() {
                let _ = std::fs::remove_dir_all(t);
            }
            Ok(())
        }
        Kind::DockerBuild => sys::run_ok("docker", &["builder", "prune", "-af"]),
        Kind::DockerImages => sys::run_ok("docker", &["image", "prune", "-af"]),
        _ => Ok(()),
    }
}
