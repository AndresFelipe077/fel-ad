//! Hardware: procesador, sensores de la placa, ventiladores y discos.
//!
//! Todo se lee de /proc y /sys sin permisos. La salud de los discos (SMART)
//! necesita acceso directo al dispositivo, así que se pide con pkexec solo
//! cuando el usuario pulsa «Revisar salud», y el resultado se guarda en
//! ~/.cache/fel-ad/smart.json para mostrarlo sin volver a pedir contraseña.

use crate::sys;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Default)]
pub struct Cpu {
    pub model: String,
    pub threads: usize,
    pub usage: Option<f32>,
    pub freq: Option<f32>,
    pub freq_max: Option<f32>,
    pub temp: Option<f32>,
    pub governor: Option<String>,
    pub load1: Option<f32>,
}

#[derive(Clone)]
pub struct Reading {
    pub label: String,
    pub value: f32,
}

#[derive(Clone, Default)]
pub struct DiskLive {
    pub name: String,
    pub model: String,
    pub kind: &'static str,
    pub size: u64,
    pub temp: Option<f32>,
    pub read_bps: Option<f64>,
    pub write_bps: Option<f64>,
    pub mounts: Vec<String>,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub cpu: Cpu,
    /// Temperaturas de la placa base (°C).
    pub board: Vec<Reading>,
    /// Ventiladores girando (RPM).
    pub fans: Vec<Reading>,
    /// Conectores de ventilador a 0 RPM (vacíos o parados).
    pub fans_idle: usize,
    pub disks: Vec<DiskLive>,
}

fn read(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn read_f(p: impl AsRef<Path>) -> Option<f32> {
    read(p)?.parse().ok()
}

fn hwmons() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir("/sys/class/hwmon")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((read(e.path().join("name"))?, e.path())))
        .collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

/// Lecturas `<pre>N_input` de un hwmon: (N, etiqueta, valor crudo).
fn inputs(dir: &Path, pre: &str) -> Vec<(u32, Option<String>, f32)> {
    let mut v = vec![];
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let f = e.file_name().to_string_lossy().into_owned();
        let Some(n) = f
            .strip_prefix(pre)
            .and_then(|r| r.strip_suffix("_input"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if let Some(val) = read_f(e.path()) {
            v.push((n, read(dir.join(format!("{pre}{n}_label"))), val));
        }
    }
    v.sort_by_key(|x| x.0);
    v
}

/// Toma muestras: el uso de CPU y la velocidad de disco se calculan entre dos lecturas.
pub struct Sampler {
    cpu_prev: Option<(u64, u64)>,
    io_prev: HashMap<String, (u64, u64, Instant)>,
    mounts: HashMap<String, Vec<String>>,
    tick: u32,
    model: String,
}

impl Sampler {
    pub fn new() -> Self {
        let model = read("/proc/cpuinfo")
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("model name"))
                    .and_then(|l| l.split(':').nth(1))
                    .map(|m| m.trim().to_string())
            })
            .unwrap_or_else(|| "Procesador".into());
        Sampler {
            cpu_prev: None,
            io_prev: HashMap::new(),
            mounts: HashMap::new(),
            tick: 0,
            model,
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        if self.tick.is_multiple_of(15) {
            self.mounts = mounts();
        }
        self.tick += 1;
        let mons = hwmons();
        let (fans, fans_idle) = fans(&mons);
        Snapshot {
            cpu: self.cpu(&mons),
            board: board(&mons),
            fans,
            fans_idle,
            disks: self.disks(&mons),
        }
    }

    fn cpu(&mut self, mons: &[(String, PathBuf)]) -> Cpu {
        // /proc/stat: cpu user nice system idle iowait irq softirq steal
        let usage = read("/proc/stat").and_then(|s| {
            let v: Vec<u64> = s
                .lines()
                .next()?
                .split_whitespace()
                .skip(1)
                .take(8)
                .filter_map(|x| x.parse().ok())
                .collect();
            if v.len() < 5 {
                return None;
            }
            let idle = v[3] + v[4];
            let total: u64 = v.iter().sum();
            let prev = self.cpu_prev.replace((idle, total))?;
            let dt = total.saturating_sub(prev.1);
            (dt > 0).then(|| 100.0 * (1.0 - idle.saturating_sub(prev.0) as f32 / dt as f32))
        });
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let mut freqs = vec![];
        for i in 0..threads {
            if let Some(f) = read_f(format!(
                "/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq"
            )) {
                freqs.push(f / 1000.0);
            }
        }
        let freq = (!freqs.is_empty()).then(|| freqs.iter().sum::<f32>() / freqs.len() as f32);
        let freq_max =
            read_f("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq").map(|f| f / 1000.0);
        // Temperatura: AMD (k10temp/zenpower: Tdie > Tctl) o Intel (coretemp: Package).
        let mut temp = None;
        for (name, dir) in mons {
            let ins = inputs(dir, "temp");
            let pick = |want: &[&str]| {
                want.iter().find_map(|w| {
                    ins.iter()
                        .find(|(_, l, _)| l.as_deref() == Some(*w))
                        .map(|x| x.2 / 1000.0)
                })
            };
            temp = match name.as_str() {
                "k10temp" | "zenpower" => {
                    pick(&["Tdie", "Tctl"]).or(ins.first().map(|x| x.2 / 1000.0))
                }
                "coretemp" => pick(&["Package id 0"]).or(ins.first().map(|x| x.2 / 1000.0)),
                _ => continue,
            };
            break;
        }
        let load1 = read("/proc/loadavg").and_then(|s| s.split_whitespace().next()?.parse().ok());
        Cpu {
            model: self.model.clone(),
            threads,
            usage,
            freq,
            freq_max,
            temp,
            governor: read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
            load1,
        }
    }

    fn disks(&mut self, mons: &[(String, PathBuf)]) -> Vec<DiskLive> {
        // Sensor de temperatura de cada disco (nvme / drivetemp), por su dispositivo.
        let mut temps: HashMap<PathBuf, f32> = HashMap::new();
        for (name, dir) in mons {
            if (name == "nvme" || name == "drivetemp")
                && let (Ok(dev), Some(t)) = (
                    fs::canonicalize(dir.join("device")),
                    inputs(dir, "temp").first(),
                )
            {
                temps.insert(dev, t.2 / 1000.0);
            }
        }
        let now = Instant::now();
        let mut out = vec![];
        for name in block_disks() {
            let b = PathBuf::from("/sys/block").join(&name);
            let dev = fs::canonicalize(b.join("device")).ok();
            let path = fs::canonicalize(&b).unwrap_or_default();
            let rota = read(b.join("queue/rotational")).as_deref() == Some("1");
            let kind = if name.starts_with("nvme") {
                "NVMe"
            } else if path.to_string_lossy().contains("/usb") {
                "USB"
            } else if rota {
                "Disco duro"
            } else {
                "SSD SATA"
            };
            // /sys/block/X/stat: campo 3 = sectores leídos, 7 = escritos (512 B).
            let (rd, wr) = read(b.join("stat"))
                .map(|s| {
                    let v: Vec<u64> = s
                        .split_whitespace()
                        .filter_map(|x| x.parse().ok())
                        .collect();
                    (
                        v.get(2).copied().unwrap_or(0),
                        v.get(6).copied().unwrap_or(0),
                    )
                })
                .unwrap_or((0, 0));
            let (read_bps, write_bps) = match self.io_prev.insert(name.clone(), (rd, wr, now)) {
                Some((prd, pwr, t)) => {
                    let dt = now.duration_since(t).as_secs_f64().max(0.001);
                    (
                        Some(rd.saturating_sub(prd) as f64 * 512.0 / dt),
                        Some(wr.saturating_sub(pwr) as f64 * 512.0 / dt),
                    )
                }
                None => (None, None),
            };
            out.push(DiskLive {
                model: read(b.join("device/model")).unwrap_or_else(|| name.clone()),
                kind,
                size: read(b.join("size"))
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0)
                    * 512,
                temp: dev.and_then(|d| temps.get(&d).copied()),
                read_bps,
                write_bps,
                mounts: self.mounts.get(&name).cloned().unwrap_or_default(),
                name,
            });
        }
        out
    }
}

/// Discos físicos (sin loop, zram, device-mapper, lectoras…).
pub fn block_disks() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir("/sys/block")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            !["loop", "zram", "ram", "dm-", "sr", "md", "fd", "nbd"]
                .iter()
                .any(|p| n.starts_with(p))
        })
        .filter(|n| read(format!("/sys/block/{n}/size")).is_some_and(|s| s != "0"))
        .collect();
    v.sort();
    v
}

/// Puntos de montaje de cada disco, incluidos los que van dentro de LUKS o LVM.
fn mounts() -> HashMap<String, Vec<String>> {
    fn walk(v: &Value, acc: &mut Vec<String>) {
        for m in v["mountpoints"].as_array().into_iter().flatten() {
            if let Some(m) = m.as_str() {
                let nice = match m {
                    "/" => "Sistema (/)".to_string(),
                    "[SWAP]" => "swap".to_string(),
                    m if m.starts_with("/boot") || m == "/recovery" => continue,
                    m => m.to_string(),
                };
                if !acc.contains(&nice) {
                    acc.push(nice);
                }
            }
        }
        for c in v["children"].as_array().into_iter().flatten() {
            walk(c, acc);
        }
    }
    let mut out = HashMap::new();
    let Some(s) = sys::run("lsblk", &["-J", "-o", "NAME,MOUNTPOINTS"]) else {
        return out;
    };
    let Ok(j) = serde_json::from_str::<Value>(&s) else {
        return out;
    };
    for d in j["blockdevices"].as_array().into_iter().flatten() {
        let mut acc = vec![];
        walk(d, &mut acc);
        if let Some(n) = d["name"].as_str() {
            out.insert(n.to_string(), acc);
        }
    }
    out
}

/// Chips de supervisión de placa base (Nuvoton, ITE, Fintek, Winbond…).
fn is_board_chip(name: &str) -> bool {
    [
        "nct", "it8", "it87", "f71", "w83", "asus", "gigabyte", "dell_smm", "thinkpad",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

fn board(mons: &[(String, PathBuf)]) -> Vec<Reading> {
    let mut v = vec![];
    for (_, dir) in mons.iter().filter(|(n, _)| is_board_chip(n)) {
        for (_, label, raw) in inputs(dir, "temp") {
            let t = raw / 1000.0;
            // Los conectores AUX sin sonda dan valores absurdos (99 °C, -21 °C).
            let nice = match label.as_deref() {
                Some("SYSTIN") | Some("Motherboard") | Some("MB Temperature") => "Placa base",
                Some("CPUTIN") => "Zócalo de la CPU",
                Some("Chipset") => "Chipset",
                _ => continue,
            };
            if (5.0..=105.0).contains(&t) {
                v.push(Reading {
                    label: nice.into(),
                    value: t,
                });
            }
        }
    }
    v
}

fn fans(mons: &[(String, PathBuf)]) -> (Vec<Reading>, usize) {
    let mut spinning = vec![];
    let mut idle = 0;
    // La gráfica tiene su propia pestaña.
    for (name, dir) in mons.iter().filter(|(n, _)| n != "amdgpu" && n != "nouveau") {
        for (n, label, rpm) in inputs(dir, "fan") {
            if rpm > 0.0 && rpm < 20_000.0 {
                spinning.push(Reading {
                    label: label.unwrap_or_else(|| format!("Ventilador {n}")),
                    value: rpm,
                });
            } else if is_board_chip(name) {
                idle += 1;
            }
        }
    }
    (spinning, idle)
}

// ───────────────────────── SMART ─────────────────────────

#[derive(Clone, Default, Debug)]
pub struct Health {
    pub name: String,
    pub model: String,
    pub passed: Option<bool>,
    /// Vida útil consumida (%), según el propio disco.
    pub life_used: Option<f32>,
    pub written: Option<u64>,
    pub hours: Option<u64>,
    pub temp: Option<f32>,
    /// Problemas encontrados, en lenguaje claro.
    pub problems: Vec<String>,
}

impl Health {
    /// 0 = bien, 1 = atención, 2 = mal.
    pub fn level(&self) -> u8 {
        if self.passed == Some(false) {
            2
        } else if !self.problems.is_empty() {
            1
        } else {
            0
        }
    }
}

pub struct SmartCache {
    pub when: u64,
    pub disks: Vec<Health>,
}

fn cache_path() -> PathBuf {
    sys::home().join(".cache/fel-ad/smart.json")
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Última revisión guardada (sin pedir contraseña).
pub fn smart_cached() -> Option<SmartCache> {
    let j: Value = serde_json::from_str(&fs::read_to_string(cache_path()).ok()?).ok()?;
    let when = j["when"].as_u64()?;
    let mut disks: Vec<Health> = j["disks"]
        .as_object()?
        .iter()
        .map(|(n, v)| parse_smart(n, v))
        .collect();
    disks.sort_by(|a, b| a.name.cmp(&b.name));
    Some(SmartCache { when, disks })
}

/// Lee SMART de todos los discos con una sola contraseña y lo guarda.
pub fn smart_check() -> Result<SmartCache, String> {
    let disks = block_disks();
    if disks.is_empty() {
        return Err("No encontré discos".into());
    }
    if !sys::has("smartctl") {
        return Err("Falta smartctl: instala el paquete smartmontools".into());
    }
    // smartctl usa el código de salida como máscara de avisos: se ignora y se lee el JSON.
    let script = disks
        .iter()
        .map(|d| format!("echo '### {d}'; smartctl -j -x /dev/{d}"))
        .collect::<Vec<_>>()
        .join("; ")
        + "; true";
    let out = sys::as_root_output(&script)?;
    let mut map = serde_json::Map::new();
    for part in out.split("### ").skip(1) {
        let (name, json) = part.split_once('\n').unwrap_or((part, ""));
        if let Ok(v) = serde_json::from_str::<Value>(json) {
            map.insert(name.trim().to_string(), v);
        }
    }
    if map.is_empty() {
        return Err("smartctl no devolvió datos".into());
    }
    let j = serde_json::json!({ "when": now_unix(), "disks": map });
    let p = cache_path();
    let _ = fs::create_dir_all(p.parent().unwrap());
    fs::write(&p, j.to_string()).map_err(|e| e.to_string())?;
    smart_cached().ok_or_else(|| "No se pudo leer el resultado".into())
}

fn parse_smart(name: &str, v: &Value) -> Health {
    let mut h = Health {
        name: name.to_string(),
        model: v["model_name"].as_str().unwrap_or(name).trim().to_string(),
        passed: v["smart_status"]["passed"].as_bool(),
        hours: v["power_on_time"]["hours"].as_u64(),
        temp: v["temperature"]["current"].as_f64().map(|t| t as f32),
        ..Default::default()
    };
    if let Some(msgs) = v["smartctl"]["messages"].as_array()
        && h.passed.is_none()
        && let Some(m) = msgs.iter().find(|m| m["severity"] == "error")
    {
        h.problems.push(format!(
            "No se pudo leer: {}",
            m["string"].as_str().unwrap_or("error")
        ));
    }
    let nv = &v["nvme_smart_health_information_log"];
    if nv.is_object() {
        h.life_used = nv["percentage_used"].as_f64().map(|x| x as f32);
        h.written = nv["data_units_written"].as_u64().map(|u| u * 512_000);
        let media = nv["media_errors"].as_u64().unwrap_or(0);
        if media > 0 {
            h.problems
                .push(format!("{media} errores de datos en el disco"));
        }
        if nv["critical_warning"].as_u64().unwrap_or(0) != 0 {
            h.problems.push("El disco reporta un aviso crítico".into());
        }
        if let (Some(s), Some(t)) = (
            nv["available_spare"].as_u64(),
            nv["available_spare_threshold"].as_u64(),
        ) && s <= t
        {
            h.problems.push(format!(
                "Le queda poca reserva para sustituir celdas ({s} %)"
            ));
        }
    } else {
        // SATA: primero las estadísticas del dispositivo (estándar), luego los atributos.
        h.life_used = v["endurance_used"]["current_percent"]
            .as_f64()
            .map(|x| x as f32);
        for page in v["ata_device_statistics"]["pages"]
            .as_array()
            .into_iter()
            .flatten()
        {
            for e in page["table"].as_array().into_iter().flatten() {
                match e["name"].as_str() {
                    Some("Logical Sectors Written") if h.written.is_none() => {
                        h.written = e["value"].as_u64().map(|s| s * 512);
                    }
                    Some("Percentage Used Endurance Indicator") if h.life_used.is_none() => {
                        h.life_used = e["value"].as_f64().map(|x| x as f32);
                    }
                    _ => {}
                }
            }
        }
        let attrs: Vec<&Value> = v["ata_smart_attributes"]["table"]
            .as_array()
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        let raw = |id: u64| {
            attrs
                .iter()
                .find(|a| a["id"].as_u64() == Some(id))
                .and_then(|a| a["raw"]["value"].as_u64())
        };
        for (id, what) in [
            (5, "sectores dañados ya sustituidos"),
            (197, "sectores dudosos pendientes"),
            (198, "sectores ilegibles"),
        ] {
            if let Some(n) = raw(id).filter(|n| *n > 0) {
                h.problems.push(format!("{n} {what}"));
            }
        }
        let cycles = v["power_cycle_count"].as_u64().unwrap_or(0);
        if h.written.is_none() {
            for a in &attrs {
                let n = a["name"].as_str().unwrap_or("");
                let id = a["id"].as_u64().unwrap_or(0);
                let r = a["raw"]["value"].as_u64().unwrap_or(0);
                if id == 241 || n.contains("Host_Writes") {
                    h.written = Some(if n.contains("GiB") {
                        r << 30
                    } else if n.contains("32MiB") {
                        r * (32 << 20)
                    } else if n.contains("MiB") {
                        r << 20
                    } else if r < (1 << 21) && cycles > 20 {
                        // Leído como sectores serían menos de 1 GiB: imposible en un disco
                        // encendido decenas de veces. Algunos SSD (p. ej. WD Green con
                        // controlador Silicon Motion) que smartctl no reconoce lo cuentan en GiB.
                        r << 30
                    } else {
                        r * 512
                    });
                    break;
                }
            }
        }
        if h.life_used.is_none() {
            // Atributos de vida restante (valor normalizado 100 = nuevo).
            for id in [231u64, 169, 233, 202, 177, 230] {
                if let Some(val) = attrs
                    .iter()
                    .find(|a| a["id"].as_u64() == Some(id))
                    .and_then(|a| a["value"].as_u64())
                    .filter(|v| (1..=100).contains(v))
                {
                    h.life_used = Some(100.0 - val as f32);
                    break;
                }
            }
        }
    }
    // Horas encendido poco creíbles: menos de 5 min por encendido de media (firmware que
    // no las cuenta bien). Mejor no mostrar un dato falso.
    let cycles = v["power_cycle_count"].as_u64().unwrap_or(0);
    if let Some(hrs) = h.hours
        && cycles > 20
        && hrs * 60 < cycles * 5
    {
        h.hours = None;
    }
    if let Some(l) = h.life_used
        && l >= 90.0
    {
        h.problems.push(format!(
            "Ha gastado el {l:.0} % de su vida útil: haz copia de seguridad"
        ));
    }
    if h.passed == Some(false) {
        h.problems.insert(
            0,
            "El autodiagnóstico del disco FALLA: copia tus datos cuanto antes".into(),
        );
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvme_y_sata() {
        let nvme: Value = serde_json::from_str(
            r#"{"model_name":"X","smart_status":{"passed":true},"power_on_time":{"hours":1200},
            "temperature":{"current":31},"nvme_smart_health_information_log":{"percentage_used":3,
            "data_units_written":20000000,"media_errors":0,"critical_warning":0,
            "available_spare":100,"available_spare_threshold":10}}"#,
        )
        .unwrap();
        let h = parse_smart("nvme0n1", &nvme);
        assert_eq!(h.life_used, Some(3.0));
        assert_eq!(h.written, Some(10_240_000_000_000));
        assert_eq!(h.level(), 0);

        let sata: Value = serde_json::from_str(
            r#"{"model_name":"WD","smart_status":{"passed":true},
            "ata_smart_attributes":{"table":[{"id":5,"name":"Reallocated_Sector_Ct","value":100,"raw":{"value":2}},
            {"id":241,"name":"Host_Writes_GiB","value":100,"raw":{"value":1000}},
            {"id":230,"name":"Media_Wearout_Indicator","value":97,"raw":{"value":5}}]}}"#,
        )
        .unwrap();
        let h = parse_smart("sda", &sata);
        assert_eq!(h.written, Some(1000 << 30));
        assert_eq!(h.life_used, Some(3.0));
        assert_eq!(h.level(), 1);
    }

    /// Muestra real: WD Green 2.5 480GB, que smartctl 7.4 no reconoce. El atributo 241 viene
    /// en GiB (aunque se llame Total_LBAs_Written) y las horas encendido no son creíbles.
    #[test]
    fn wd_green_real() {
        let v: Value = serde_json::from_str(
            r#"{"model_name":"WD Green 2.5 480GB","smart_status":{"passed":true},
            "power_on_time":{"hours":24},"power_cycle_count":461,"temperature":{"current":26},
            "ata_smart_attributes":{"table":[
            {"id":5,"name":"Reallocated_Sector_Ct","value":100,"raw":{"value":0}},
            {"id":169,"name":"Unknown_Attribute","value":100,"raw":{"value":147}},
            {"id":233,"name":"Media_Wearout_Indicator","value":100,"raw":{"value":1514}},
            {"id":241,"name":"Total_LBAs_Written","value":253,"raw":{"value":1288}}]}}"#,
        )
        .unwrap();
        let h = parse_smart("sda", &v);
        assert_eq!(h.written, Some(1288 << 30));
        assert_eq!(h.hours, None);
        assert_eq!(h.life_used, Some(0.0));
        assert_eq!(h.level(), 0);
    }
}
