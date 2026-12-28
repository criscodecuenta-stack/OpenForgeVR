<!-- SPDX-License-Identifier: LGPL-3.0-only -->
<script>
  import { call } from "./api.js";
  import Dialog from "./Dialog.svelte";

  let { profile, versions, forgeVersions, device, busy, playing, onchange, oninstall, onplay, onstop, onerror } = $props();
  let installed = $state(false);
  let recommended = $state(null);
  let asking = $state(false);
  let ram = $derived((profile.custom ?? recommended)?.ram_mb);
  let distance = $derived((profile.custom ?? recommended)?.render_distance);
  let hasForge = $derived(forgeVersions.includes(profile.mc_version));
  let headset = $derived(device.model.startsWith("Quest") ? device.model : "este dispositivo");
  // La versión guardada se muestra aunque no haya Internet para pedir la lista.
  let options = $derived(
    versions.includes(profile.mc_version) ? versions : [profile.mc_version, ...versions],
  );

  $effect(() => {
    // Se vuelve a mirar al cambiar de versión y al terminar una descarga.
    const { name } = profile;
    if (busy) return;
    let current = true;
    call("is_installed", { name })
      .then((value) => current && (installed = value))
      .catch(onerror);
    return () => (current = false);
  });

  $effect(() => {
    const { mc_version: mcVersion, loader } = profile;
    let current = true;
    call("recommended", { mcVersion, loader })
      .then((value) => current && (recommended = value))
      .catch(onerror);
    return () => (current = false);
  });

  async function save(changes) {
    const next = { ...profile, ...changes };
    // Forge no está en todas las versiones. Manda lo último que se haya elegido.
    if (next.loader === "forge" && !forgeVersions.includes(next.mc_version)) {
      if (changes.loader) next.mc_version = forgeVersions[0];
      else next.loader = "fabric";
    }
    try {
      onchange(await call("update_profile", {
        name: profile.name,
        mcVersion: next.mc_version,
        loader: next.loader,
        custom: next.custom ?? null,
      }));
    } catch (e) {
      onerror(e);
    }
  }
</script>

<div class="max-w-md">
  <label class="font-medium" for="version">Versión de Minecraft</label>
  <select
    id="version"
    class="select-field mt-2"
    value={profile.mc_version}
    disabled={busy || playing}
    onchange={(e) => save({ mc_version: e.currentTarget.value })}
  >
    {#each options as version (version)}<option>{version}</option>{/each}
  </select>

  <label class="mt-6 block font-medium" for="loader">Cargador de mods</label>
  <select
    id="loader"
    class="select-field mt-2"
    value={profile.loader}
    disabled={busy || playing}
    onchange={(e) => save({ loader: e.currentTarget.value })}
  >
    <option value="fabric">Fabric (recomendado)</option>
    <option value="forge">Forge{hasForge ? "" : ` (cambia a la ${forgeVersions[0]})`}</option>
  </select>
  {#if profile.loader === "forge"}
    <p class="mt-1 text-sm text-ember">
      {#if profile.mc_version === forgeVersions[0]}
        Experimental. Instala también Vivecraft, Embeddium y otros mods de optimización.
      {:else}
        Experimental y más lento: Embeddium no existe para esta versión.
      {/if}
    </p>
    {#if profile.mc_version !== forgeVersions[0]}
      <button class="btn mt-2" disabled={busy || playing} onclick={() => save({ mc_version: forgeVersions[0] })}>
        Cambiar a la {forgeVersions[0]} con Embeddium
      </button>
    {/if}
    <p class="mt-1 text-sm text-muted select-text">Forge es gratuito. Puedes apoyarlo en patreon.com/LexManos.</p>
  {:else}
    <p class="mt-1 text-sm text-muted">Instala también Vivecraft y mods de optimización para Quest.</p>
  {/if}

  <div class="mt-6 flex items-center justify-between gap-3">
    <h3 class="font-medium">Rendimiento</h3>
    {#if profile.custom}
      <button class="btn" disabled={busy || playing} onclick={() => save({ custom: null })}>Volver a lo recomendado</button>
    {:else}
      <button class="btn" disabled={busy || playing || !recommended} onclick={() => (asking = true)}>Modificar</button>
    {/if}
  </div>
  {#if profile.custom}
    <p class="mt-2 text-sm text-ember">
      Has cambiado lo recomendado para {headset}: podría ir lento o cerrarse solo.
    </p>
    {@render slider("ram", "Memoria RAM", `${ram} MB`, 2048, device.memory_mb > 11000 ? 8192 : 4096, 256, ram, (v) => (ram = v))}
    {@render slider("distance", "Distancia de dibujado", `${distance} chunks`, 2, 16, 1, distance, (v) => (distance = v))}
  {:else if recommended}
    <p class="mt-2 text-sm text-muted">
      Recomendado para {headset}: {ram} MB de memoria y {distance} chunks de distancia.
    </p>
  {/if}

  <div class="mt-8 flex gap-3">
    {#if playing}
      <button class="btn btn-main flex-1" onclick={onstop}>Cerrar juego</button>
    {:else}
      <button class={["btn flex-1", !installed && "btn-main"]} disabled={busy} onclick={oninstall}>
        {installed ? "Comprobar archivos" : "Instalar"}
      </button>
      <button class={["btn flex-1", installed && "btn-main"]} disabled={busy || !installed} onclick={onplay}>
        Jugar
      </button>
    {/if}
  </div>
</div>

{#snippet slider(id, label, text, min, max, step, value, set)}
  <div class="mt-4 flex justify-between">
    <label class="font-medium" for={id}>{label}</label>
    <span class="tabular-nums">{text}</span>
  </div>
  <input
    {id}
    class="slider mt-2"
    type="range"
    {min}
    {max}
    {step}
    {value}
    disabled={busy || playing}
    oninput={(e) => set(e.currentTarget.valueAsNumber)}
    onchange={() => save({ custom: { ram_mb: ram, render_distance: distance } })}
  />
{/snippet}

{#if asking}
  <Dialog
    title="Cambiar lo recomendado"
    action="Modificar"
    onconfirm={() => {
      asking = false;
      save({ custom: { ...recommended } });
    }}
    onclose={() => (asking = false)}
  >
    <p>
      Estos valores están elegidos para {headset}. Si los cambias, el juego podría no funcionar, ir lento o cerrarse solo.
      Siempre puedes volver a lo recomendado.
    </p>
  </Dialog>
{/if}
