//! Utilidades: tamaños en disco, comandos, memoria, arranque.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/root".into()))
}

/// Tamaño real en disco (bloques), sin seguir enlaces simbólicos y contando
/// cada archivo con hardlinks una sola vez (uv, pnpm y cargo los usan mucho).
pub fn dir_size(p: &Path) -> u64 {
    fn walk(p: &Path, seen: &mut std::collections::HashSet<(u64, u64)>) -> u64 {
        let Ok(md) = std::fs::symlink_metadata(p) else {
            return 0;
        };
        if md.nlink() > 1 && !md.is_dir() && !seen.insert((md.dev(), md.ino())) {
            return 0;
        }
        let mut total = md.blocks() * 512;
        if md.is_dir()
            && let Ok(rd) = std::fs::read_dir(p)
        {
            for e in rd.flatten() {
                total += walk(&e.path(), seen);
            }
        }
        total
    }
    walk(p, &mut Default::default())
}

/// Borra el contenido de una carpeta (no la carpeta). Nunca sigue enlaces.
pub fn empty_dir(p: &Path) {
    let Ok(rd) = std::fs::read_dir(p) else { return };
    for e in rd.flatten() {
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                let _ = std::fs::remove_dir_all(&path);
            }
            _ => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

pub fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn run_ok(cmd: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(cmd)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(match out.status.code() {
            Some(126) | Some(127) if cmd == "pkexec" => "Autorización cancelada".into(),
            _ if err.is_empty() => format!("{cmd} falló"),
            _ => err.lines().last().unwrap_or("").to_string(),
        })
    }
}

/// Ejecuta comandos fijos como root con una sola petición de contraseña.
pub fn as_root(script: &str) -> Result<(), String> {
    run_ok("pkexec", &["/bin/sh", "-c", script])
}

/// Como `as_root`, pero devuelve lo que el script escribe en la salida.
pub fn as_root_output(script: &str) -> Result<String, String> {
    let out = Command::new("pkexec")
        .args(["/bin/sh", "-c", script])
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    match out.status.code() {
        Some(126) | Some(127) => Err("Autorización cancelada".into()),
        _ if !out.status.success() => Err(String::from_utf8_lossy(&out.stderr)
            .lines()
            .last()
            .unwrap_or("Falló")
            .to_string()),
        _ => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
    }
}

pub fn has(cmd: &str) -> bool {
    run("sh", &["-c", &format!("command -v {cmd}")]).is_some()
}

pub fn proc_running(name: &str) -> bool {
    run("pgrep", &["-x", name]).is_some()
}

pub fn flatpak_running() -> Vec<String> {
    run("flatpak", &["ps", "--columns=application"])
        .map(|s| {
            s.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// "27.67GB (64%)" → bytes
pub fn parse_human(s: &str) -> u64 {
    let s = s.split_whitespace().next().unwrap_or("");
    let idx = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(idx);
    let n: f64 = num.parse().unwrap_or(0.0);
    let mul = match unit.to_ascii_uppercase().as_str() {
        "B" | "" => 1.0,
        "KB" | "K" => 1e3,
        "MB" | "M" => 1e6,
        "GB" | "G" => 1e9,
        "TB" | "T" => 1e12,
        "KIB" => 1024.0,
        "MIB" => 1024.0 * 1024.0,
        "GIB" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (n * mul) as u64
}

pub fn fmt_bytes(b: u64) -> String {
    let b = b as f64;
    if b >= 1e12 {
        format!("{:.1} TB", b / 1e12)
    } else if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{b:.0} B")
    }
    .replace('.', ",")
}

#[derive(Clone, Default)]
pub struct Mem {
    pub total: u64,
    pub available: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

pub fn meminfo() -> Mem {
    let mut m = Mem::default();
    let txt = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mut swap_free = 0;
    for l in txt.lines() {
        let mut it = l.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else {
            continue;
        };
        let v: u64 = v.parse::<u64>().unwrap_or(0) * 1024;
        match k {
            "MemTotal:" => m.total = v,
            "MemAvailable:" => m.available = v,
            "Cached:" | "Buffers:" | "SReclaimable:" => m.cached += v,
            "SwapTotal:" => m.swap_total = v,
            "SwapFree:" => swap_free = v,
            _ => {}
        }
    }
    m.swap_used = m.swap_total.saturating_sub(swap_free);
    m
}

#[derive(Clone)]
pub struct Disk {
    pub mount: String,
    pub total: u64,
    pub used: u64,
}

pub fn disks() -> Vec<Disk> {
    let out = run(
        "df",
        &["-B1", "--output=target,size,used", "/", "/media/datos"],
    )
    .unwrap_or_default();
    out.lines()
        .skip(1)
        .filter_map(|l| {
            let v: Vec<_> = l.split_whitespace().collect();
            (v.len() == 3).then(|| Disk {
                mount: v[0].to_string(),
                total: v[1].parse().unwrap_or(0),
                used: v[2].parse().unwrap_or(0),
            })
        })
        .collect()
}

/// (total, espacio de usuario) en segundos, de systemd-analyze.
pub fn boot_time() -> Option<(f32, f32)> {
    let s = run("systemd-analyze", &[])?;
    let line = s.lines().next()?;
    let secs = |part: &str| -> Option<f32> {
        // "12.319s (userspace)" o "1min 3.2s"
        let mut t = 0.0;
        for tok in part.split_whitespace() {
            if let Some(m) = tok.strip_suffix("min") {
                t += m.parse::<f32>().ok()? * 60.0;
            } else if let Some(ms) = tok.strip_suffix("ms") {
                t += ms.parse::<f32>().ok()? / 1000.0;
            } else if let Some(x) = tok.strip_suffix('s') {
                t += x.parse::<f32>().ok()?;
            }
        }
        Some(t)
    };
    let total = line.split(" = ").nth(1).and_then(&secs)?;
    let user = line
        .split(" + ")
        .find(|p| p.contains("(userspace)"))
        .and_then(|p| secs(p.split('(').next().unwrap_or("")))
        .unwrap_or(0.0);
    Some((total, user))
}
