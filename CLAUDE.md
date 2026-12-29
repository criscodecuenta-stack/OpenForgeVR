# OpenForge VR

Launcher open source de Minecraft: Java Edition para Meta Quest: instala el juego,
gestiona mods y lo lanza en VR estereoscópica. Repo: `openforgevr`. Licencia: LGPL-3.0.

**Estado:** launcher, Pojlib, Vivecraft y Forge integrados en un APK firmado (`out/`). Probado en unas Quest 3S: 11 minutos en un mundo en VR con Fabric 1.20.1. Forge y la instalación de actualizaciones, aún sin probar en gafas.
Gafas admitidas: Quest 2, Pro, 3 y 3S.

## Mapa del proyecto

| Ruta | Qué es | Produce |
|---|---|---|
| `launcher/` | Launcher en Rust (Tauri v2, Android) | APK |
| `launcher/tauri.conf.json` | Nombre, package name, ventana, minSdk | |
| `launcher/config.json` | client_id, versiones, URL y hash del JRE, clase de GameActivity, logs | |
| `launcher/src/lib.rs`, `commands.rs` | Arranque, estado y órdenes para la interfaz | |
| `launcher/src/paths.rs`, `config.rs` | Carpetas de datos y configuración | |
| `launcher/src/auth/` | Login Microsoft (device code), offline y almacén seguro de tokens | |
| `launcher/src/profiles/` | Perfiles en `profiles.json` | |
| `launcher/src/mod_manager/` | Mods: API de Modrinth, con dependencias obligatorias | |
| `launcher/src/downloader/` | Juego, Fabric, librerías, recursos y JRE, con hashes | |
| `launcher/src/java_bridge/` | JNI con Pojlib (`android.rs`); juego simulado en escritorio (`mock.rs`) | |
| `launcher/src/ui/` | Interfaz (Svelte 5 + Tailwind 4, tema oscuro) | |
| `launcher/gen/android/` | Proyecto Android generado: no editar a mano, usar `scripts/android-init.sh` | |
| `launcher/android/pojlib.gradle` | Añade el AAR de Pojlib y sus dependencias a la app | |
| `launcher/quest_mods.json` | Vivecraft y mods de optimización por versión, con hash. Lo genera `scripts/update-quest-mods.py` desde `Pojlib/mods.json` | |
| `launcher/src/device.rs` | Modelo de las gafas y ajustes recomendados (memoria y distancia) | |
| `launcher/src/updater.rs` | Busca y descarga versiones nuevas de la app en GitHub | |
| `launcher/src/report.rs` | Informes de fallos: limpia el registro y crea el enlace a GitHub | |
| `launcher/src/voice.rs` | Chat de voz: permiso del micrófono y ajustes de Simple Voice Chat | |
| `launcher/bundled/` | Vivecraft para Forge, compilado aquí; va dentro de la app | |
| `patches/`, `scripts/sources.txt` | Nuestros cambios en Pojlib y Vivecraft. En git no van los forks: los crea `scripts/fetch-sources.sh` | |
| `scripts/export-patches.sh` | Actualiza `patches/` tras cambiar un fork | |
| `scripts/publish.sh` | Publica en GitHub el APK de `out/` | |
| `scripts/env.sh` | Variables de las herramientas: `source scripts/env.sh` | |
| `scripts/android-init.sh` | Regenera `gen/android` (tras cambiar el package name o actualizar Tauri) | |
| `Pojlib/` | Fork de `QuestCraftPlusPlus/Pojlib`: rama local `openforge`, desde `QuestCraft-6.0.1` | AAR |
| `Pojlib/src/main/aidl/pojlib/game/` | `IGameService`, `IGameCallback`, `GameConfig` | |
| `Pojlib/src/main/java/pojlib/game/` | `GameClient` (launcher), `GameService` y `GameSession` (proceso `:game`) | |
| `Pojlib/src/main/java/pojlib/GameActivity.java` | Pantalla del juego; sustituye a `UnityPlayerActivity` | |
| `Vivecraft-1.20.1/` | Como `Vivecraft/`, desde la rama `OpenXR-1.20` | JAR |
| `Vivecraft/` | Fork de `QuestCraftPlusPlus/VivecraftMod`: rama local `openforge`, desde `OpenXR-1.21.11` | JAR |

## Stack (no cambiar sin permiso del usuario)

| Componente | Versión |
|---|---|
| Tauri | 2.13+, target Android aarch64 |
| Rust | 1.95+ |
| Crates | oauth2, reqwest, serde, tokio, uuid, log + flexi_logger (rotación), keyring en escritorio, android-native-keyring-store en Android |
| Frontend | Svelte + Tailwind |
| JDK | 17 (Pojlib), 21 (Vivecraft) |
| Gradle / AGP de Pojlib | 8.9 / 8.7.3 (el 7.5 / 7.4.2 original no admite el SDK 35) |
| Android SDK / NDK | platform 35 (el launcher compila con 36 por Tauri), targetSdk 35, minSdk 33 / 26.1.10909125 |
| JRE embebido | OpenJDK 21 aarch64 (`JRE-21.zip` de QuestCraft, fijado por SHA-256) |
| Minecraft | 1.21.11 con Fabric |
| Fabric Loader | 0.20.1 (algún mod de `quest_mods.json` exige 0.19.1 o superior) |
| OpenXR | Runtime de Meta Quest |

## Arquitectura

- El launcher solo dibuja su interfaz 2D. **No gestiona OpenXR:** Vivecraft abre su
  propia sesión al lanzar el juego.
- Dos procesos Android de la misma app: el principal (launcher) y `:game` (Minecraft).
  Rust → JNI → `GameClient` → AIDL → `GameService` → `GameActivity` → JNI → JVM (`JLI_Launch`).
- El juego dibuja en memoria y Vivecraft envía cada ojo a OpenXR. El `SurfaceView` de
  `GameActivity` queda negro: solo da a OpenXR una actividad visible.
- «Juego abierto» = `API.gameReady`, que activa Vivecraft. Sin Vivecraft se queda en «Abriendo».
- Minecraft sale con `exit()`, sin avisar: `GameClient` mira el motivo en `ApplicationExitInfo`.
- Para cerrar se envía SIGTERM (la JVM guarda el mundo) y a los 20 s se mata el proceso.
- No se modifica la lógica de ejecución de Pojlib.
- Prioridad Rust: si algo se puede hacer en Rust, no se hace en Java ni en C#.
  Java queda para Pojlib, Vivecraft y lo mínimo que exija Android.

## Orden de build

1. **Vivecraft** (JDK 21, unos 20 min la primera vez): `JAVA_HOME=$OPENFORGE_TOOLS/jdk21 ./gradlew
   :forge:build -x javadoc -x test` en `Vivecraft/` y `Vivecraft-1.20.1/`; copiar cada JAR de Forge a
   `launcher/bundled/vivecraft-forge-<Minecraft>.jar` y ejecutar `scripts/update-quest-mods.py`.
2. **Todo lo demás**: `scripts/build-release.sh` → `out/OpenForgeVR-<versión>.apk`, firmado.
   La clave está en `$OPENFORGE_TOOLS/keys`, fuera del proyecto. No perderla ni subirla.
3. Instalar con `adb install -r out/OpenForgeVR-<versión>.apk`.
4. **Publicar**: subir la versión en `tauri.conf.json`, `Cargo.toml` y `package.json`, compilar, `git push` y
   `scripts/publish.sh "cambios"`. Llega a todas las gafas: solo con permiso del usuario.

Todo con `source scripts/env.sh`. Comprobar solo el launcher (en `launcher/`):

- `cargo build --target aarch64-linux-android`
- `cargo test --lib`; con `-- --ignored` prueba Modrinth y una instalación real (unos 550 MB)
- `npm run tauri dev`: interfaz en escritorio con el juego simulado. Necesita el paquete
  `webkit2gtk4.1-devel`.

Pojlib guarda sus `.so` en Git LFS. Si el enlazador dice `unknown directive: version`, falta
`git lfs pull` (`git-lfs` está en las herramientas de `env.sh`). Compilar Pojlib reescribe
`src/main/assets/lwjgl/version`: es normal.

## Reglas

- No hardcodear rutas, package name ni client_id: van en la configuración. La carpeta de datos
  se pide a Android/Tauri; no se escribe `/sdcard/Android/data/...` en el código.
- Tokens, keystores y contraseñas: nunca en el repo ni en los logs.
- Logs a archivo con rotación.
- Cabecera `SPDX-License-Identifier: LGPL-3.0-only` en los archivos propios; en los forks se
  conservan las cabeceras y licencias originales.
- No inventar APIs: comprobarlas en el código de upstream o preguntar.
- Si algo no compila: error completo y fix mínimo, sin reescribir el módulo.
- Al cerrar cada fase: actualizar este archivo y resumir qué se hizo y qué falta.
- Solo JNI para invocar Pojlib. Nunca ejecutar Java como binario aparte: Android lo bloquea.
- Modrinth: filtro `categories:fabric`.

## Mods automáticos (`mod_manager/quest.rs`)

- «Instalar» añade Vivecraft, Fabric API y los mods de optimización de esa versión. Los dos primeros
  no se pueden quitar; los demás sí, y no vuelven solos.
- Solo se ofrecen versiones de Minecraft con Vivecraft para Quest. El de Modrinth es para PC: no sirve.
- Tras regenerar la lista hay que revisar qué Fabric Loader piden los mods (`fabric.mod.json`).
- `Profile::target()` (`1.21.11` o `1.21.11-forge`) decide qué lista se usa y qué mods sobran.

## Forge (`downloader/forge.rs`, `Pojlib/forge_launcher`)

- 1.20.1 (la recomendada: tiene Embeddium, Radium y otros) y 1.21.11 (sin ellos, más lenta). Son las
  ramas de Vivecraft para Quest que se compilan aquí. Versión y hash del instalador, en `config.json`.
- Rust descarga las librerías y escribe `versions/<Minecraft>/forge-steps.txt`. La primera partida,
  `ForgeLauncher` ejecuta los pasos del instalador en la misma JVM, comprueba los SHA-1 y abre Forge.
  Si cambia el formato de ese archivo hay que subir `STEPS_FORMAT`.
- En la 1.21.11 el Minecraft parcheado no va en el classpath: `ForgeLauncher` lo añade tras crearlo (de ahí el
  `--add-opens`). Java descarta lo que no existe al arrancar, y la primera partida fallaría.
- «Código 1» es un error de Java que sale de `main` antes de Minecraft (`JLI_Launch` devuelve 1). Se reproduce si
  falla la descarga de los nombres de Mojang (`DOWNLOAD_MOJMAPS`). Desde la 0.2.2 los baja Rust en la 1.20.1; en la
  1.21.11 Forge los modifica (`--sanitize`), así que `ForgeLauncher` los pide hasta tres veces, con límite de espera.
- Si una partida acaba con error, la interfaz enseña el motivo de `latestlog.txt` (`report::cause`).
- Forge no arranca si dos módulos contienen el mismo paquete. Por eso Vivecraft para Forge no
  incluye OpenVR (`Vivecraft/forge/build.gradle`): ya está en el LWJGL de Pojlib.
- Para Fabric se usa el Vivecraft publicado por QuestCraft, no el compilado aquí.
- Los autores de Forge piden no automatizar su instalación y, si se hace, apoyarlos: la interfaz
  muestra su enlace.

## Ajustes recomendados (`device.rs`)

- Un perfil sin `custom` usa siempre lo recomendado para sus gafas y su cargador. Cambiarlo pide
  confirmación y deja un aviso a la vista.
- En unas Quest 3S, con 4096 MB para Java el juego llegó a ocupar 4,8 GB y Android lo cerró
  (`LOW_MEMORY`). Por eso se recomiendan 3072 MB.
- La distancia se escribe en `options.txt` solo cuando cambia (`applied_distance`), para respetar la
  que el jugador ponga dentro del juego.

## Actualizaciones (`updater.rs`, `pojlib.game.AppUpdater`)

- Al abrirse, la app mira la última publicación de `update_repo` (`config.json`). El repositorio tiene
  que ser público. Descarga el APK, comprueba el hash que da GitHub y ofrece instalarlo.
- Android solo acepta un APK con la misma firma. La primera vez pide permiso para instalar aplicaciones.
- La etiqueta tiene que ser `vX.Y.Z`.

## Chat de voz (`voice.rs`, `pojlib.game.GameClient`)
- Si el perfil tiene un mod con «voice» en el nombre, `GameClient` pide `RECORD_AUDIO` antes de abrir el juego. Si se niega, se juega igual.
- Simple Voice Chat empieza silenciado y con pulsar para hablar. `voice::write_config` lo cambia una vez a activación por voz; después manda el jugador (`onboarding_finished=true`).
- Probado en unas gafas por el usuario con la 0.2.1 (2026-12-29): funciona.
- `config_version=1` es obligatorio: sin él, el mod migra el archivo y repite su asistente (comprobado en el PC con la 2.6.28).
- Sus librerías nativas son de glibc y no cargan en Android. Opus tiene versión en Java dentro del mod.

## Informes de fallos (`report.rs`, `Report.svelte`)
- La app no envía nada: abre `update_repo`/issues/new con el texto puesto. Nunca incluir un token de GitHub en la app.
- Todo pasa por `clean()` antes de recortarse. Si el registro gana un dato personal nuevo, añadirlo ahí y en su prueba.
- Límite: GitHub no acepta enlaces de más de 8 KB.

## Cambios del fork de Pojlib

- Fuera Unity: `UnityPlayerActivity` y `unity-classes.jar`.
- `qcxr`: misma librería que `vloader`, con el nombre que carga la rama `OpenXR-1.21.11` de Vivecraft.
- No se imprime en el log la lista de argumentos: contenía el token de acceso.
- El namespace del AAR sigue siendo `pojlib.android`: no puede ser igual al de la app. El package
  name (`org.openforgevr`) y las rutas de datos los pone la app; Pojlib usa `getExternalFilesDir()`.
- La descarga y el login de Pojlib no se usan: lo hace el launcher en Rust.

## Pendiente de probar en unas Quest

- Si los avisos `xrPathToString … hotbarNext` de Vivecraft (cientos por partida) afectan a los controles.
- Que `GameActivity` se abra inmersiva desde el panel 2D y que Horizon OS vuelva al launcher al salir.
- Que SIGTERM guarde el mundo; almacén seguro de tokens; permisos y arranque de la JVM.

- Que «Informar de un fallo» abra el navegador (0.2.1).

## Pendiente del usuario

- client_id de Microsoft con acceso a la API de Minecraft. El login de Microsoft no se ha probado.
