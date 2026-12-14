---
name: publicar
description: Lista de comprobación para cerrar un cambio en fel-ad - formato, clippy sin avisos, pruebas, capturas, instalación local, README, commit en español y push a GitHub. Úsala al terminar una función o arreglo en fel-ad.
---

# Publicar un cambio de fel-ad

Ejecuta todo desde la raíz del repo. Si un paso falla, arréglalo antes de seguir; no lo saltes en silencio.

1. **Formato y clippy** (debe dar 0 avisos):
   ```bash
   cargo fmt --all
   cargo clippy --release --all-targets 2>&1 | grep -cE '^(warning|error)'   # → 0
   ```
2. **Pruebas**:
   ```bash
   cargo test --release
   ```
3. **Interfaz**: si cambió algo visible → skill `verificar-ui` (capturas revisadas con tus propios ojos).
4. **Datos reales**: `./target/release/fel-ad --scan` y revisa que lo nuevo tenga sentido.
5. **Instalar** lo que usa el usuario y comprobar que abre:
   ```bash
   ./install.sh
   ~/.local/bin/fel-ad & P=$!; sleep 5; kill -0 $P && echo "abre bien"; kill $P
   ```
6. **README** al día (pestañas, uso, seguridad, árbol de archivos). Si cambian las reglas de trabajo, actualiza también `CLAUDE.md` o las skills.
7. **Revisa qué se sube**: `git status --short` y `git diff --stat`. Nada de `target/`, archivos `.bak`, datos personales ni secretos.
8. **Commit** en español con este formato:
   ```
   Título corto en imperativo o descriptivo

   - Qué cambia para el usuario.
   - Detalles técnicos relevantes.

   Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
   ```
9. **Push**: `git push` a `origin main`. Comprueba con `git log --oneline -1 origin/main`.
10. **Cuéntale al usuario**, en español claro: qué cambió, qué verificaste, **qué no pudiste probar** (por ejemplo, acciones que piden contraseña o cambian el sistema) y si tiene que hacer algo (cerrar y volver a abrir fel-ad, pulsar un botón, ejecutar un `sudo`).
