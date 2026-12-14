//! Tarjeta gráfica: detección, monitor en vivo, límite de potencia y procesos.
//! NVIDIA vía `nvidia-smi`; AMD vía sysfs (amdgpu).

use crate::sys;

#[derive(Clone, Copy, PartialEq)]
pub enum Vendor {
    Nvidia,
    Amd,
}

#[derive(Clone, Default)]
pub struct Info {
    pub name: String,
    pub driver: String,
    pub temp: Option<f32>,
    pub util: Option<f32>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub power: Option<f32>,
    pub power_limit: Option<f32>,
    pub power_min: Option<f32>,
    pub power_max: Option<f32>,
    pub power_default: Option<f32>,
    pub clock: Option<f32>,
    pub clock_max: Option<f32>,
    pub fan: Option<f32>,
    pub pstate: String,
    /// AMD: auto | low | high | manual…
    pub perf_level: Option<String>,
}

#[derive(Clone)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub compute: bool,
    pub vram: u64,
    /// Tuyo y no es parte del escritorio: se puede cerrar.
    pub closable: bool,
}

// ───────────────────────── Detección ─────────────────────────

pub fn detect() -> Option<Vendor> {
    if sys::has("nvidia-smi")
        && sys::run("nvidia-smi", &["-L"])
            .map(|s| s.contains("GPU"))
            .unwrap_or(false)
    {
        return Some(Vendor::Nvidia);
    }
    amd_card().map(|_| Vendor::Amd)
}

fn amd_card() -> Option<std::path::PathBuf> {
    let rd = std::fs::read_dir("/sys/class/drm").ok()?;
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            n.starts_with("card") && !n.contains('-')
        })
        .find(|p| {
            std::fs::read_to_string(p.join("device/vendor"))
                .map(|v| v.trim() == "0x1002")
                .unwrap_or(false)
                && p.join("device/gpu_busy_percent").exists()
        })
}

// ───────────────────────── Lectura ─────────────────────────

fn num(s: &str) -> Option<f32> {
    let s = s.trim();
    if s.is_empty() || s.starts_with('[') || s.eq_ignore_ascii_case("n/a") {
        return None;
    }
    s.parse().ok()
}

pub fn read(v: Vendor) -> Option<Info> {
    match v {
        Vendor::Nvidia => read_nvidia(),
        Vendor::Amd => read_amd(),
    }
}

fn read_nvidia() -> Option<Info> {
    const Q: &str = "name,driver_version,temperature.gpu,utilization.gpu,memory.used,memory.total,\
power.draw,power.limit,power.min_limit,power.max_limit,power.default_limit,clocks.gr,clocks.max.gr,fan.speed,pstate";
    let out = sys::run(
        "nvidia-smi",
        &[&format!("--query-gpu={Q}"), "--format=csv,noheader,nounits"],
    )?;
    let f: Vec<&str> = out.lines().next()?.split(", ").collect();
    if f.len() < 15 {
        return None;
    }
    let mib = |s: &str| num(s).map(|v| (v * 1024.0 * 1024.0) as u64).unwrap_or(0);
    Some(Info {
        name: f[0].trim().to_string(),
        driver: f[1].trim().to_string(),
        temp: num(f[2]),
        util: num(f[3]),
        mem_used: mib(f[4]),
        mem_total: mib(f[5]),
        power: num(f[6]),
        power_limit: num(f[7]),
        power_min: num(f[8]),
        power_max: num(f[9]),
        power_default: num(f[10]),
        clock: num(f[11]),
        clock_max: num(f[12]),
        fan: num(f[13]),
        pstate: f[14].trim().to_string(),
        perf_level: None,
    })
}

fn read_amd() -> Option<Info> {
    let card = amd_card()?;
    let dev = card.join("device");
    let rd = |f: &str| {
        std::fs::read_to_string(dev.join(f))
            .ok()
            .map(|s| s.trim().to_string())
    };
    let hwmon = std::fs::read_dir(dev.join("hwmon"))
        .ok()?
        .flatten()
        .next()?
        .path();
    let hw = |f: &str| {
        std::fs::read_to_string(hwmon.join(f))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
    };
    // sclk actual: línea marcada con '*' en pp_dpm_sclk ("1: 1800Mhz *")
    let sclk = rd("pp_dpm_sclk").unwrap_or_default();
    let mhz = |l: &str| {
        l.split_whitespace()
            .nth(1)
            .and_then(|m| m.trim_end_matches("Mhz").parse::<f32>().ok())
    };
    let clock = sclk.lines().find(|l| l.ends_with('*')).and_then(mhz);
    let clock_max = sclk
        .lines()
        .filter_map(mhz)
        .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.max(b))));
    let name = sys::run(
        "lspci",
        &[
            "-s",
            &rd("uevent")
                .unwrap_or_default()
                .lines()
                .find_map(|l| l.strip_prefix("PCI_SLOT_NAME=").map(str::to_string))
                .unwrap_or_default(),
        ],
    )
    .and_then(|s| s.split(": ").nth(1).map(|n| n.trim().to_string()))
    .unwrap_or_else(|| "GPU AMD".into());
    Some(Info {
        name,
        driver: "amdgpu".into(),
        temp: hw("temp1_input").map(|t| (t / 1000.0) as f32),
        util: rd("gpu_busy_percent").and_then(|s| num(&s)),
        mem_used: rd("mem_info_vram_used")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        mem_total: rd("mem_info_vram_total")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        power: hw("power1_average")
            .or_else(|| hw("power1_input"))
            .map(|p| (p / 1e6) as f32),
        power_limit: None,
        power_min: None,
        power_max: None,
        power_default: None,
        clock,
        clock_max,
        fan: None,
        pstate: String::new(),
        perf_level: rd("power_dpm_force_performance_level"),
    })
}

/// Procesos del escritorio que no conviene cerrar.
fn is_system(name: &str) -> bool {
    const SYS: [&str; 10] = [
        "cosmic-",
        "Xwayland",
        "Xorg",
        "xdg-desktop-portal",
        "gnome-shell",
        "kwin",
        "plasmashell",
        "mutter",
        "gdm",
        "sddm",
    ];
    SYS.iter()
        .any(|s| name.starts_with(s) || name.contains("xdg-desktop-portal"))
}

fn my_uid() -> Option<u32> {
    let st = std::fs::read_to_string("/proc/self/status").ok()?;
    st.lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|l| l.split_whitespace().next()?.parse().ok())
}

fn uid_of(pid: u32) -> Option<u32> {
    let st = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    st.lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|l| l.split_whitespace().next()?.parse().ok())
}

fn tag<'a>(block: &'a str, t: &str) -> Option<&'a str> {
    let open = format!("<{t}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&format!("</{t}>"))? + start;
    Some(&block[start..end])
}

/// Procesos que usan la gráfica (NVIDIA: gráficos y cómputo), de más a menos VRAM.
pub fn procs(v: Vendor) -> Vec<Proc> {
    if v != Vendor::Nvidia {
        return vec![];
    }
    let xml = sys::run("nvidia-smi", &["-q", "-x"]).unwrap_or_default();
    let me = my_uid();
    let mut out: Vec<Proc> = xml
        .split("<process_info>")
        .skip(1)
        .filter_map(|b| {
            let pid: u32 = tag(b, "pid")?.trim().parse().ok()?;
            let compute = tag(b, "type").map(|t| t.contains('C')).unwrap_or(false);
            let vram = tag(b, "used_memory")
                .and_then(|m| num(m.trim_end_matches("MiB")))
                .unwrap_or(0.0);
            // Nombre corto y legible: /proc/<pid>/comm; si no, el del XML.
            let name = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| {
                    let n = tag(b, "process_name").unwrap_or("?");
                    n.split_whitespace()
                        .next()
                        .unwrap_or(n)
                        .rsplit('/')
                        .next()
                        .unwrap_or(n)
                        .to_string()
                });
            let closable = !is_system(&name) && me.is_some() && uid_of(pid) == me;
            Some(Proc {
                pid,
                name,
                compute,
                vram: (vram * 1024.0 * 1024.0) as u64,
                closable,
            })
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.vram));
    out
}

// ───────────────────────── Acciones ─────────────────────────

const UNIT: &str = "/etc/systemd/system/fel-ad-gpu-power.service";

/// Vatios guardados para aplicar al arrancar (si existe el servicio).
pub fn persisted_limit() -> Option<u32> {
    let s = std::fs::read_to_string(UNIT).ok()?;
    s.lines()
        .find_map(|l| l.strip_prefix("ExecStart="))
        .and_then(|l| l.split_whitespace().last())
        .and_then(|w| w.parse().ok())
}

/// Cambia el límite de potencia (NVIDIA). Con `persist`, lo reaplica en cada arranque.
pub fn set_power_limit(watts: u32, persist: bool) -> Result<(), String> {
    let smi = ["/usr/bin/nvidia-smi", "/bin/nvidia-smi"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .unwrap_or("nvidia-smi");
    let mut script = format!("{smi} -pl {watts}");
    if persist {
        script.push_str(&format!(
            " && printf '%s\\n' '[Unit]' 'Description=Felpil Admin: límite de potencia de la GPU' \
'After=nvidia-persistenced.service' '' '[Service]' 'Type=oneshot' 'ExecStart={smi} -pl {watts}' '' \
'[Install]' 'WantedBy=multi-user.target' > {UNIT} && systemctl daemon-reload && systemctl enable fel-ad-gpu-power.service"
        ));
    } else if std::path::Path::new(UNIT).exists() {
        script.push_str(&format!(
            " ; systemctl disable fel-ad-gpu-power.service ; rm -f {UNIT} ; systemctl daemon-reload"
        ));
    }
    sys::as_root(&script)
}

/// AMD: nivel de rendimiento forzado (auto | low | high).
pub fn set_amd_perf(level: &str) -> Result<(), String> {
    if !["auto", "low", "high"].contains(&level) {
        return Err("Nivel no válido".into());
    }
    let card = amd_card().ok_or("No encuentro la GPU AMD")?;
    let path = card.join("device/power_dpm_force_performance_level");
    sys::as_root(&format!("echo {level} > '{}'", path.display()))
}

/// Cierra un proceso tuyo (SIGTERM: le deja guardar y salir limpio).
pub fn close(pid: u32) -> Result<(), String> {
    sys::run_ok("kill", &["-TERM", &pid.to_string()])
}

pub fn tool(cmd: &str) -> bool {
    sys::has(cmd)
}

pub fn open(cmd: &str, args: &[&str]) -> Result<(), String> {
    std::process::Command::new(cmd)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut c| {
            std::thread::spawn(move || c.wait());
        })
        .map_err(|e| e.to_string())
}
