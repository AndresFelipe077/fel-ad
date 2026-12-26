---
name: verificar-ui
description: Comprueba visualmente la interfaz de fel-ad (egui) a 400, 720 y 1600 px y que todos los símbolos se puedan dibujar. Úsala después de cualquier cambio visual en fel-ad y antes de decir que está listo o hacer commit.
---

# Verificar la interfaz de fel-ad

No se puede hacer una captura de la ventana real (el portal de capturas de COSMIC no funciona sin interacción). En su lugar, una prueba con `egui_kittest` dibuja la app de verdad (GPU, datos reales del sistema, solo lectura) y guarda PNG.

## Pasos

1. **Símbolos**: comprueba que el texto nuevo se puede dibujar:
   ```bash
   .claude/skills/verificar-ui/glifos.sh            # todos los literales del código
   .claude/skills/verificar-ui/glifos.sh "texto ✔"  # o un texto concreto
   ```
   Si falta alguno, cámbialo por uno que exista (🎤 ✔ ✖ ⚠ 🗑 🐳 ↻ funcionan) o dibújalo con el `painter` (ver `chevron()` en `main.rs`). El texto que no dibuja egui (p. ej. `notify-send`) se marca con un comentario `// glifos-ok` en la misma línea.

2. **Capturas** (unos 35 s más la compilación, los tres anchos en paralelo; cada pestaña espera 4,5 s a que los hilos lean datos):
   ```bash
   cargo test -p fel-ad --release -- --ignored capturas
   .claude/skills/verificar-ui/hoja.sh
   ```
   Si añadiste una pestaña, agrégala a la lista `tabs` de la prueba `capturas` en `main.rs`.

3. **Mira las imágenes** con Read: `target/capturas/hojas/todas-400.png`, `todas-720.png` y la de 1600 px de la pestaña que cambiaste. Revisa:
   - [ ] Nada se sale por la derecha ni queda cortado (interruptores, botones, cifras).
   - [ ] A 400 px las rejillas bajan a 1–2 columnas y los botones pasan a otra línea.
   - [ ] A 1600 px el contenido está centrado (máx. 920 px) y no estirado.
   - [ ] Las pestañas caben (a 400 px se abrevian: «Serv.», «HW», «Limpiar»).
   - [ ] No hay recuadros vacíos en lugar de símbolos.
   - [ ] Números con coma decimal y unidades con espacio («3,6 GHz», «52 °C»).
   - [ ] Los textos largos se ajustan o se truncan con «…», nunca empujan el diseño.

4. Si algo falla, corrige y repite desde el paso 2. **No digas que está listo sin haber visto las capturas.**

## Errores frecuentes de diseño en egui
- `horizontal_wrapped` + `Frame` con `set_width` fijo → se desborda y ensancha todas las tarjetas de debajo. Usa `grid(ui, &items, ancho_min, max_cols, |ui, item| ...)`.
- Un `Frame` dentro de `horizontal_wrapped` coloca sus hijos en horizontal: si necesitas apilar, usa `grid` o `ui.vertical`.
- `Sides` sin `.shrink_left().truncate()` → el lado derecho (interruptor) se sale de la ventana.
- Recuerda: lo que no ves en la captura, no lo des por bueno.
