<p align="center">
  <img src="assets/icons/png/128x128/fel-ad.png" width="96" alt="Ícono de Felpil Admin">
  &nbsp;&nbsp;
  <img src="assets/icons/png/128x128/devcheck.png" width="96" alt="Ícono de devcheck">
</p>

# fel-ad · Felpil Admin

Panel de control para Linux escrito en Rust: **enciende y apaga servicios y contenedores Docker, libera espacio y revisa el estado del sistema** desde una sola ventana. Incluye **devcheck**, que prueba automáticamente cada micrófono, altavoz o cámara que conectes.

Ligero, nativo (egui + OpenGL), sin Electron y con un diseño oscuro tipo macOS.

> Principio de diseño: **nada se borra, apaga ni cambia sin que lo pidas.** Todo muestra primero lo que va a hacer.

---

## Qué incluye

### Felpil Admin (`fel-ad`)

| Pestaña | Qué hace |
|---|---|
| **Inicio** | **Salud del sistema**: servicios o programas de inicio de sesión que fallan (con la explicación en español y arreglo de un clic), discos casi llenos o con problemas, procesador demasiado caliente y reinicios pendientes. Acciones rápidas (interruptor «Apagar todo» / «Encender todo» y uno por cada cosa: Whisper, MySQL, Docker, todos los contenedores…), uso de RAM y disco, tiempo de arranque y qué se puede mejorar. |
| **Servicios** | Cada servicio con su interruptor **Encendido/Apagado** (ahora mismo) y otro de **Iniciar con el sistema**. Perfil de energía (Ahorro / Equilibrado / Rendimiento). |
| **Gráfica** | Aparece si tienes NVIDIA o AMD. Monitor en vivo (temperatura, uso, VRAM, consumo, reloj, ventilador) con historial de 2 min, **límite de potencia** (Silencioso / Equilibrado / Máximo, opcionalmente permanente), procesos que usan la gráfica con botón para **cerrar los tuyos**, y accesos al panel de NVIDIA y a CoolerControl. |
| **Hardware** | Procesador (temperatura, uso, frecuencia, modo) con historial de 2 min, sensores de la placa base y ventiladores, y cada disco con su temperatura, velocidad de lectura/escritura y qué contiene. **Revisar salud** lee el autodiagnóstico SMART de todos los discos (vida útil usada, total escrito, horas encendido, sectores dañados) con una sola contraseña. |
| **Docker** | Contenedores **agrupados por proyecto** (Docker Compose, Supabase CLI o sueltos), con RAM por grupo y por contenedor. Apaga o enciende **uno, un grupo o todos de golpe**. |
| **Tablet** | Usa una tablet como **segunda pantalla por WiFi**, sin cables: un solo interruptor crea la pantalla virtual (1280x720), abre el firewall a tu red local y arranca Sunshine. Muestra si la tablet está conectada, los dispositivos emparejados, la IP y la banda WiFi, y deja elegir si el audio suena en el PC o en la tablet. |
| **Limpieza** | Mide lo que se puede liberar y te deja elegir: APT, imágenes y caché de Docker, carpetas `target/` de Rust, cachés de navegador, Flatpak, uv/npm/pnpm, Gradle, registros del sistema… |

Servicios que reconoce (solo muestra los que tengas instalados): Docker, Whisper STT (snap), MySQL, PostgreSQL, Apache, Nginx, Redis, TeamViewer, libvirt y la espera de red del arranque (`NetworkManager-wait-online`).

### devcheck

Un vigilante en segundo plano (~2 MB de RAM, 0 % de CPU en espera). Cuando conectas un dispositivo de audio (USB o Bluetooth) o una cámara, abre una ventana que lo prueba:

- **Micrófono**: ganancia de hardware, silencio, volumen, si es el predeterminado, detección de *silencio absoluto* y **medidor de nivel en vivo**.
- **Altavoz/auriculares**: volumen, silencio, predeterminado y **sonido de prueba**.
- **Cámara**: resolución máxima, **fps reales**, **vista previa** y aviso de imagen negra (¿tapa puesta?).
- Botones para corregir cada problema. Si todo está bien, **se cierra sola a los 8 s**; si algo falla, se queda abierta.
- Te avisa con una notificación cuando un dispositivo **se desconecta**.

---

## Instalación

Probado en **Pop!_OS 24.04 (COSMIC)**. Debería funcionar en cualquier Ubuntu/Debian reciente con systemd y PipeWire.

```bash
# Dependencias de compilación
sudo apt install build-essential pkg-config libudev-dev libclang-dev pulseaudio-utils alsa-utils smartmontools
# Rust (si no lo tienes)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

git clone git@github.com:AndresFelipe077/fel-ad.git
cd fel-ad
./install.sh              # o ./install.sh --no-daemon para no activar devcheck en segundo plano
```

El instalador:

- compila en modo release (`cargo build --release`);
- copia `fel-ad` y `devcheck` a `~/.local/bin`;
- añade **Felpil Admin** y **Chequeo de audio y cámara** al menú de aplicaciones;
- activa el servicio de usuario `devcheck.service` (el vigilante de dispositivos).

No necesita `sudo` para instalarse: todo va en tu carpeta personal.

### Desinstalar

```bash
./uninstall.sh
```

Quita los binarios, los accesos del menú y el servicio. Si activaste «sin contraseña», también borra esa regla (te pedirá la contraseña).

---

## Uso

### Felpil Admin

Ábrelo desde el menú (**Felpil Admin**) o con:

```bash
fel-ad            # abre la ventana
fel-ad --scan     # resumen de SOLO LECTURA en la terminal (no cambia nada)
```

Ejemplos:

- **Apagar Whisper y luego encenderlo**: *Inicio → Acciones rápidas →* interruptor de Whisper. O en *Servicios*, que además permite decidir si arranca con el sistema.
- **Apagar un proyecto de Supabase entero**: *Docker →* interruptor del grupo. Para uno solo, despliega el grupo (▸) y usa el interruptor del contenedor.
- **Apagar todo lo que corre en segundo plano de golpe**: *Inicio → Acciones rápidas →* «Apagar todo». Apaga primero los contenedores y luego los servicios, con **una sola contraseña** para todos (un único `pkexec`), nunca una ventana por servicio. Con todo apagado, el mismo interruptor pasa a «Encender todo».
- **Apagar todos los contenedores de golpe**: *Docker → Apagar todos* (o el interruptor «Contenedores» en Inicio).
- **Arrancar el PC más rápido**: *Servicios → Docker (motor) →* «Arranque: bajo demanda». Docker arrancará solo la primera vez que lo uses (`docker ps`, `supabase start`…). También puedes desactivar «Esperar a la red al arrancar».
- **Bajar el calor y ruido de la gráfica**: *Gráfica → Límite de potencia → Silencioso*. Activa «Mantener al reiniciar» para que se aplique siempre (crea `fel-ad-gpu-power.service`; se quita al volver a desactivarlo).
- **Arreglar un fallo de inicio de sesión**: *Inicio → Salud del sistema →* «Desactivar». Para los programas de inicio automático crea `~/.config/autostart/<nombre>.desktop` con `Hidden=true`, que lo anula solo para tu usuario. **Para deshacerlo, borra ese archivo.**
- **Revisar los discos**: *Hardware → Discos →* «Revisar salud». El resultado se guarda en `~/.cache/fel-ad/smart.json` y se sigue mostrando sin volver a pedir contraseña. Inicio te recuerda revisarlos si pasa más de un mes.
- **Liberar VRAM**: *Gráfica → Qué está usando la gráfica →* «Cerrar» en el programa que quieras (pide confirmación; los procesos del escritorio no se pueden cerrar desde aquí).
- **Usar la tablet como segunda pantalla**: *Tablet →* interruptor. Luego abre Moonlight en la tablet, toca tu PC y entra a Desktop. Necesita [Sunshine](https://github.com/LizardByte/Sunshine) en el PC y Moonlight en la tablet; la primera vez, pulsa «Emparejar una tablet» y escribe el número que muestre Moonlight. El audio se pasa del PC a la tablet y al revés **sin cortar la conexión**: se cambia la salida de sonido de Linux, y un vigilante mínimo (`fel-ad --tablet-audio`, que termina junto con Sunshine) lo mantiene en el PC si así lo elegiste. La pantalla virtual se apaga sola al reiniciar. Probado con NVIDIA (driver 580) en COSMIC.
- **Liberar espacio**: *Limpieza →* marca lo que quieras → **Limpiar** → confirmar.

#### Contraseñas

Encender o apagar un servicio del sistema requiere permisos de administrador, así que por defecto se te pide la contraseña (diálogo gráfico de polkit). Para no tener que escribirla cada vez, activa en *Servicios* **«Encender y apagar sin contraseña»**. Esto instala `/etc/polkit-1/rules.d/49-fel-ad.rules` (y la marca `/etc/fel-ad/sin-contrasena`, para que la app sepa que está puesta), que permite **solo a tu usuario, en tu sesión local**, hacer `start`/`stop`/`restart` de **solo los servicios de la lista**. Cambiar qué arranca con el sistema sigue pidiendo la contraseña. Se quita desde el mismo interruptor. Sin la regla, cada acción pide la contraseña una sola vez, aunque afecte a varios servicios.

Los contenedores de Docker no piden contraseña si tu usuario está en el grupo `docker`.

### devcheck

Funciona solo: conecta un dispositivo y aparece la ventana. También puedes lanzarlo a mano antes de grabar:

```bash
devcheck          # prueba el micro y la salida predeterminados y todas las cámaras
devcheck daemon   # el vigilante (lo lanza el servicio de usuario)
journalctl --user -u devcheck -f    # ver el registro de pruebas
```

Si OBS está abierto, devcheck no abre la imagen de la cámara para no quitársela a OBS (sí prueba el micrófono).

---

## Seguridad: lo que NO hace

- **No vacía la caché de RAM.** La memoria en caché es lo que hace rápido Linux y el kernel la libera sola cuando hace falta. Vaciarla haría el sistema *más lento*.
- **No borra volúmenes de Docker** (ahí están los datos de tus bases de datos). Solo imágenes sin usar y caché de compilación.
- **No limpia la caché de un navegador abierto** (te pide cerrarlo) y se salta las apps Flatpak en ejecución.
- **No sigue enlaces simbólicos** al borrar, y solo borra rutas fijas y conocidas.
- **No toca kernels** ni paquetes instalados.
- **No desactiva servicios del sistema** desde Salud del sistema: solo reintenta u oculta el aviso. Desactivar solo se ofrece para cosas de tu usuario, y es reversible.
- **La pantalla de la tablet no toca el arranque**: solo usa un puerto de vídeo libre y desaparece al reiniciar o apagarla. Los puertos de Sunshine se abren en `ufw` únicamente para tu red local (las reglas se quedan al apagarla), y antes del primer cambio se guarda `~/.config/sunshine/sunshine.conf.bak`.
- **SMART es solo lectura**: no lanza autotests ni cambia nada en el disco.
- **No hace overclock** ni toca voltajes: el límite de potencia solo se mueve dentro del rango que permite el fabricante.
- Solo deja cerrar procesos **tuyos** que no sean parte del escritorio, y con `SIGTERM` (el programa puede guardar y salir limpio).
- Si Docker está en modo *bajo demanda* y apagado, **no lo despierta** al medir ni al mostrar el estado.
- Las tareas de administrador se ejecutan con `pkexec` y comandos fijos. Todas las de la limpieza van juntas: **una sola contraseña**.

---

## Cómo está hecho

```
fel-ad/
├── crates/
│   ├── fel-ad/          Felpil Admin
│   │   └── src/
│   │       ├── main.rs      interfaz (egui): pestañas, tarjetas, acciones
│   │       ├── services.rs  servicios systemd/snap, arranque, polkit, energía
│   │       ├── docker.rs    contenedores agrupados por proyecto
│   │       ├── gpu.rs       gráfica: NVIDIA (nvidia-smi) y AMD (sysfs)
│   │       ├── hw.rs        procesador, sensores, ventiladores, discos y SMART
│   │       ├── health.rs    salud del sistema: avisos y arreglos
│   │       ├── view_hw.rs   interfaz de Salud del sistema y Hardware
│   │       ├── tablet.rs    tablet como segunda pantalla: pantalla virtual y Sunshine
│   │       ├── view_tablet.rs  interfaz de Tablet
│   │       ├── clean.rs     qué se puede limpiar, cómo se mide y cómo se limpia
│   │       └── sys.rs       tamaños en disco, memoria, arranque, comandos
│   └── devcheck/        prueba de dispositivos
│       └── src/
│           ├── main.rs      CLI: daemon | check | manual
│           ├── daemon.rs    escucha udev (cámaras) y PipeWire (audio)
│           ├── audio.rs     PipeWire vía pactl, ganancia ALSA, medidor, tono
│           ├── video.rs     V4L2: formatos, captura, fps, brillo
│           └── ui.rs        ventana de resultados
├── assets/icons/        íconos: .svg + PNG en varios tamaños (render.py los regenera)
├── assets/tablet/       perfil (EDID) del monitor virtual
├── packaging/           .desktop y servicio systemd (plantillas)
├── install.sh
└── uninstall.sh
```

- **Interfaz**: [egui/eframe](https://github.com/emilk/egui) 0.38 con backend OpenGL (glow), Wayland y X11.
- **Rendimiento**: toda lectura del sistema ocurre en hilos de fondo; la interfaz nunca se bloquea. Estado de servicios y contenedores refrescado cada 5 s. La RAM de los contenedores se lee directamente de cgroups (instantáneo, sin `docker stats`).
- **Tamaños en disco**: bloques reales, contando una sola vez los archivos con *hardlinks* (uv, pnpm y cargo los usan mucho).
- **devcheck**: `udev` para cámaras, `pactl subscribe` para audio (cubre USB y Bluetooth), agrupación de eventos para que una webcam con micro salga en una sola ventana.

### Buenas prácticas y skills

Las reglas de trabajo del proyecto están en [`CLAUDE.md`](CLAUDE.md): diseño responsive, símbolos permitidos, hilos, seguridad, calidad y formato de commits. En `.claude/skills/` hay tres procedimientos paso a paso. Claude Code los carga solo, y una persona también puede seguirlos:

| Skill | Para qué |
|---|---|
| [`verificar-ui`](.claude/skills/verificar-ui/SKILL.md) | Capturas a 400/720/1600 px y comprobación de símbolos (`glifos.sh`, `hoja.sh`). |
| [`nueva-funcion`](.claude/skills/nueva-funcion/SKILL.md) | Cómo añadir un servicio, algo de limpieza, un aviso de salud, un dato de hardware, una acción o una pestaña. |
| [`publicar`](.claude/skills/publicar/SKILL.md) | Formato, clippy sin avisos, pruebas, instalación, README, commit y push. |

### Compilar a mano

```bash
cargo build --release
./target/release/fel-ad --scan
```

### Revisar el diseño (capturas automáticas)

Hay una prueba que renderiza cada pestaña a 400, 720 y 1600 px de ancho con [egui_kittest](https://crates.io/crates/egui_kittest) y guarda las imágenes en `target/capturas/`. Sirve para comprobar que nada se desborda después de cambiar la interfaz. Solo lee el estado del sistema, no pulsa nada:

```bash
cargo test -p fel-ad --release -- --ignored capturas
```

### Íconos

Los diseños están en `assets/icons/*.svg`. Si los cambias, regenera los PNG (necesita Python con Pillow):

```bash
python3 assets/icons/render.py
```

### Añadir un servicio

Edita `defs()` en `crates/fel-ad/src/services.rs`:

```rust
Def { name: "Mi servicio", desc: "Qué hace.", ctl: Ctl::Systemd("mi-servicio.service") },
```

Se muestra solo si la unidad existe en el sistema y entra automáticamente en la regla «sin contraseña» (reinstálala desde el interruptor).

### Añadir algo a la limpieza

Añade un `Def` en `defs()` de `crates/fel-ad/src/clean.rs`. Para carpetas basta con `Kind::Dirs(vec![ruta])`. Usa `needs_closed` si la app dueña de esa caché debe estar cerrada.
