---
name: nueva-funcion
description: Recetas para ampliar fel-ad siguiendo su arquitectura (servicio, elemento de limpieza, aviso de salud, acción, pestaña nueva o dato de hardware). Úsala al añadir cualquier función a fel-ad.
---

# Añadir una función a fel-ad

Lee primero `CLAUDE.md` (reglas de interfaz, hilos y seguridad). Patrón general:

```
módulo de datos (lee/ejecuta, sin egui)  →  hilo que rellena Model  →  vista que lee Model y empuja Act  →  App::act lo ejecuta en un hilo  →  toast + repaint
```

## Un servicio (Servicios + Acciones rápidas)
1. `services.rs` → `defs()`: añade un `Def { name, desc, ctl: Ctl::Systemd("unidad.service") }` (o `Ctl::Snap(..)` para snaps). Solo se muestra si la unidad existe.
2. `units()` lo incluye solo en la regla de polkit (encender/apagar sin contraseña). Quien ya tenga la regla instalada debe reinstalarla desde la app para que lo cubra.
3. Nada más: la vista, `--scan` y los interruptores salen solos.

## Algo para la limpieza
1. `clean.rs`: nueva variante en `Kind` si hace falta, y un `Def` en `defs()` con `tag` (`Safe` = no se pierde nada; `Redo` = se vuelve a descargar o compilar; `Root` = pide contraseña), `needs_closed` si el programa debe estar cerrado y `default_on` (si sale marcado al abrir; solo para lo que no cuesta nada recuperar).
2. `measure()` debe ser **solo lectura** y rápido; `clean_user()` o `root_cmd()` hacen el borrado. Las rutas son fijas, sin seguir enlaces simbólicos.
3. Los comandos de root se agrupan solos en una sola contraseña.
4. Añade el elemento a «Seguridad: lo que NO hace» del README si aplica.

## Un aviso de «Salud del sistema»
1. `health.rs` → `check()`: crea un `Issue { key único, level, title, detail, fixes }`. `title` dice **qué pasa**; `detail` dice **por qué importa o qué significa**, en lenguaje claro.
2. Si hay arreglo: nueva variante en `Fix` + su caso en `apply()` (devuelve el mensaje del toast). Debe ser **reversible** y nunca desactivar servicios del sistema. Para llevar a una pestaña usa `Fix::Goto("nombre")` y mapea el nombre en `Act::HealthFix` (`main.rs`).
3. Si necesita datos que ya tiene la app, pásalos por `health::Inputs`.
4. Se ve también en `fel-ad --scan` (sección «Salud del sistema»).

## Un dato de hardware
1. `hw.rs`: léelo de `/sys` o `/proc` en `Sampler::sample()` (cada 2 s, sin permisos). Filtra valores absurdos (sondas sin conectar dan 99 °C o −21 °C).
2. Si necesita root, hazlo **bajo demanda** con un botón, `sys::as_root_output`, y guarda el resultado en `~/.cache/fel-ad/` (como SMART).
3. Muéstralo en `view_hw.rs` con `stat()` dentro de `grid()`.
4. Si interpretas JSON o texto de un programa externo, añade una prueba en `hw::tests` con un ejemplo real.

## Una acción nueva
1. Variante en `enum Act` (`main.rs`).
2. La vista hace `acts.push(Act::X(..))`; **nunca** ejecutes comandos desde la vista.
3. En `App::act`: marca `busy` en el `Model`, `std::thread::spawn`, ejecuta, guarda el resultado, `g.toast = Some((msg, GREEN|RED, Instant::now()))`, `ctx2.request_repaint()`.
4. Mientras está ocupada, la vista muestra `spinner()` en lugar del botón.

## Una pestaña nueva
1. Variante en `enum Tab`; entrada en `tabs()` con nombre largo y corto (≤ 7 letras, para 400 px).
2. Rama en el `match self.tab` de `draw()`.
3. La vista en un archivo nuevo `view_<nombre>.rs` (`use super::*;`, `impl App { pub(crate) fn view_x(...) }`) y `mod view_<nombre>;` en `main.rs`.
4. Si lee datos caros, un `AtomicBool` de visibilidad como `hw_visible`.
5. Añádela a la lista de la prueba `capturas`.

## Al terminar
- Actualiza `scan_cli()` si hay datos nuevos y compruébalo con `./target/release/fel-ad --scan`.
- Skill `verificar-ui` si cambió algo visible.
- README: tabla de pestañas, «Uso», «Seguridad» y árbol de «Cómo está hecho».
- Skill `publicar`.
