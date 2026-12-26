# fel-ad · Felpil Admin + devcheck

Workspace de Rust con dos apps de escritorio para Linux (Pop!_OS 24.04 + COSMIC, Wayland):

- `crates/fel-ad`: panel de administración (servicios, Docker, gráfica, hardware, salud, tablet, limpieza).
- `crates/devcheck`: prueba automática de micrófonos y cámaras al conectarlos (daemon de usuario).

El README explica qué hace cada pestaña y cómo se instala. Este archivo recoge **cómo trabajar en el código**.

## Skills del proyecto (úsalas)

| Skill | Cuándo |
|---|---|
| `verificar-ui` | Después de **cualquier** cambio visual, antes de decir que está listo. |
| `nueva-funcion` | Al añadir un servicio, algo de limpieza, un aviso de salud, una acción o una pestaña. |
| `publicar` | Al terminar un cambio: comprobaciones, instalación, commit y push. |

## Comandos

```bash
cargo build --release                                   # compilar todo
cargo clippy --release --all-targets                    # debe dar 0 avisos
cargo test --release                                    # pruebas unitarias
cargo test -p fel-ad --release -- --ignored capturas    # capturas a 400/720/1600 px en target/capturas/
./target/release/fel-ad --scan                          # resumen de solo lectura en la terminal
./install.sh                                            # instala en ~/.local/bin (lo que usa el usuario)
```

## Reglas que no se negocian

### Interfaz (egui 0.38)
- **Responsive de verdad.** El contenido va centrado con ancho máximo `MAX_W`. Para fichas o botones en varias columnas usa `grid()` (que usa `ui.columns`). **Nunca** pongas `horizontal_wrapped` con `Frame` de ancho fijo dentro: se desborda y ensancha todo lo de debajo. Para filas «izquierda ↔ derecha» usa `egui::Sides::new().shrink_left().truncate()`.
- **Antes de decir que la interfaz está bien, mírala**: ejecuta la prueba `capturas` y abre los PNG (skill `verificar-ui`). El usuario ha tenido que señalar dos veces que «no era responsive»; no se vuelve a entregar sin ver las capturas.
- **Solo símbolos que existan en las fuentes incluidas** (Ubuntu-Light, NotoEmoji y emoji-icon-font de egui). SF Pro o Inter se cargan si están en el equipo, pero no se puede contar con ellas. Por ejemplo, 🎙 ✕ ✓ ▸ ▾ → **no** existen: usa 🎤 ✖ ✔ o dibuja la forma (ver `chevron()`). Comprueba los símbolos con `.claude/skills/verificar-ui/glifos.sh`. Si falta uno, la prueba `capturas` se detiene con «No glyph».
- API de egui 0.38: `eframe::App::ui` (no `update`), `Frame::new()`, `CornerRadius`, `Margin` con `i8`, `egui::Panel`, `ui.scope_id()` (no `ui.id()`), `Id::unique`.
- **Todo el texto visible va en español**, cercano y claro (sin jerga si se puede evitar), con **coma decimal** (`fmt_bytes`, `dec()`), y el °C con espacio («52 °C»).
- Colores y piezas compartidas en `main.rs`: `card`, `stat`, `pill`, `dot`, `switch`, `chip`, `grid`, `history`, `primary`, `title`, `desc`. Reutilízalas antes de crear otras.

### Arquitectura
- **La interfaz nunca se bloquea.** Cualquier lectura del sistema (comandos, /sys, red) va en un hilo. El estado compartido es `Arc<Mutex<Model>>`: se lee **fuera** del lock y se toma el lock solo para escribir (ver `refresh()`).
- La interfaz no ejecuta nada: pide cosas con `Act` y `App::act` las lanza en hilos. Al terminar, mensaje en `g.toast` y `ctx.request_repaint()`.
- Las lecturas que solo hacen falta en una pestaña se hacen a menos frecuencia si no está visible (`gpu_visible`, `hw_visible`, `tablet_visible`).
- Un módulo de datos por tema (`services.rs`, `docker.rs`, `gpu.rs`, `hw.rs`, `health.rs`, `clean.rs`, `tablet.rs`, `sys.rs`) y vistas grandes en su propio archivo (`view_hw.rs`). **No hagas crecer más `main.rs`**: las vistas nuevas van en `view_*.rs`.
- Todo lo que muestra la interfaz debería verse también en `fel-ad --scan` (sirve para comprobar datos reales sin ventana).

### Seguridad y sistema del usuario
- Permisos de administrador **solo con `pkexec` y comandos fijos** (`sys::as_root`, `sys::as_root_output`), y agrupados para pedir **una sola contraseña**. Nunca `sudo` desde la app. Para servicios del sistema usa `services::unit_ctl` (todas las unidades en un `pkexec`): llamar a `systemctl` del usuario sin la regla «sin contraseña» abre en COSMIC **una ventana de contraseña por unidad**, aunque lleve `--no-ask-password`.
- Nada destructivo por defecto: confirmación para cerrar procesos, nunca borrar volúmenes de Docker, no vaciar la caché de RAM, no tocar kernels ni paquetes, nada de overclock.
- Desde «Salud del sistema» **no se desactivan servicios del sistema** (solo reintentar u ocultar aviso). Desactivar solo para cosas del usuario y siempre reversible (`Hidden=true` en `~/.config/autostart`).
- Si Docker está en modo «bajo demanda» y apagado, **no llames a `docker`** (lo despertaría): consulta `docker::daemon_active()` antes.
- **No pruebes acciones que cambian el sistema real** (limpiar, apagar servicios, límite de potencia, cerrar procesos, pantalla de la tablet, SMART con contraseña) sin que el usuario lo pida. Prueba con `--scan`, con pruebas unitarias o con datos de ejemplo, y dile qué no pudiste probar.
- Al cambiar archivos del usuario fuera del repo, guarda antes una copia `.bak` y díselo.

### Calidad
- `cargo fmt --all` y **0 avisos de clippy** antes de cada commit.
- La lógica que interpreta datos externos (JSON de smartctl, nvidia-smi, pactl, docker) lleva una prueba unitaria con un ejemplo (ver `hw::tests`).
- Si cambia algo que el usuario ve o usa, actualiza el README (tabla de pestañas, «Uso», «Seguridad», árbol de archivos).

## Git y GitHub
- Remoto: `git@github.com:AndresFelipe077/fel-ad.git`, rama `main`. Al terminar una función completa, el usuario espera que esté **commiteada y subida** (skill `publicar`).
- Mensajes de commit en español: título corto y lista de cambios. Terminan con:
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`
- Nunca subas datos personales (correo, rutas con nombres que no sean del proyecto, tokens).

## Contexto del equipo del usuario
Ryzen 5 5500, RTX 5060 (NVIDIA, 123–145 W), placa con sensor nct6798, NVMe ADATA LEGEND 860 (sistema, LUKS + LVM) y SSD WD Green 480 GB (`/media/datos`), webcam Lombo KWC-950 (micro con ganancia 0 al arrancar, de ahí devcheck), casco USB C-Media 0d8c:0012. El WD Green no está en la base de datos de smartctl 7.4: su atributo 241 viene en GiB y sus horas encendido no son fiables (ver `hw::tests::wd_green_real`). Los datos SMART reales están en `~/.cache/fel-ad/smart.json`: úsalos para probar el análisis sin pedir contraseña. El usuario escribe en español y no es experto en Linux: explica en lenguaje claro.
