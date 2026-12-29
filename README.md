# OpenForge VR

Launcher libre de **Minecraft: Java Edition** para **Meta Quest 2, Pro, 3 y 3S**. Instala el juego con
Fabric o Forge, añade Vivecraft y los mods de optimización de cada versión, y lo abre en realidad virtual.

> No es un producto oficial de Minecraft ni tiene relación con Mojang, Microsoft o Meta.

## Instalar

1. Activa el **modo desarrollador** de las gafas en la app Meta Horizon del móvil.
2. Descarga el APK de la [última versión](../../releases/latest).
3. Instálalo con [SideQuest](https://sidequestvr.com) o con `adb install -r OpenForgeVR-X.Y.Z.apk`.
4. En las gafas: **Biblioteca → Orígenes desconocidos → OpenForge VR**.

Las siguientes versiones las descarga la propia app al abrirse.

## Qué hace

- Perfiles separados, cada uno con su versión, sus mods y sus mundos.
- **Fabric** (recomendado): de la 1.19.2 a la 1.21.11, con Sodium, Lithium y otros.
- **Forge** (experimental): 1.20.1 con Embeddium, y 1.21.11 con menos mods.
- Buscador de mods de Modrinth.
- **Chat de voz** con Simple Voice Chat: la app pide permiso para el micrófono y lo deja listo para hablar. El servidor también necesita el mod. Probado en unas gafas.
- Botón **Informar de un fallo**: abre GitHub con el error de la última partida, sin datos personales.
- Memoria y distancia de dibujado recomendadas para tus gafas. Se pueden cambiar, pero el juego podría fallar.

El acceso con cuenta de Microsoft todavía no está disponible: solo hay modo sin conexión.

## Compilar

Hace falta Linux con Rust 1.95, Node, JDK 17 y 21, y el SDK y NDK de Android. Más detalles en [CLAUDE.md](CLAUDE.md).

```sh
scripts/fetch-sources.sh   # Pojlib y Vivecraft, con nuestros cambios (patches/)
scripts/build-release.sh   # deja el APK en out/
```

## Créditos y licencia

Código propio: [LGPL-3.0](LICENSE). Está construido sobre
[Pojlib](https://github.com/QuestCraftPlusPlus/Pojlib) y
[Vivecraft para Quest](https://github.com/QuestCraftPlusPlus/VivecraftMod), de QuestCraft, y
[Vivecraft](https://github.com/Vivecraft/VivecraftMod); cada uno conserva su licencia.
Los cambios que les hacemos están en `patches/`.

Forge es gratuito y se mantiene con donaciones: puedes apoyarlo en [patreon.com/LexManos](https://www.patreon.com/LexManos).
