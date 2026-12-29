<!-- SPDX-License-Identifier: LGPL-3.0-only -->
<script>
  import { call, compact } from "./api.js";

  let { profile, busy, playing, oninstall, onerror } = $props();
  let installed = $state([]);
  let query = $state("");
  let results = $state(null);
  let searching = $state(false);
  let loaderName = $derived(profile.loader === "forge" ? "Forge" : "Fabric");
  let ids = $derived(new Set(installed.map((m) => m.project_id)));

  async function refresh(name) {
    try {
      const mods = await call("list_mods", { name });
      if (name === profile.name) installed = mods;
    } catch (e) {
      onerror(e);
    }
  }

  $effect(() => {
    if (!busy) refresh(profile.name);
  });
  $effect(() => {
    // Los resultados son de una versión concreta: al cambiarla dejan de valer.
    void profile.name, profile.mc_version, profile.loader;
    results = null;
  });

  async function search(event) {
    event.preventDefault();
    searching = true;
    try {
      results = await call("search_mods", {
        query,
        mcVersion: profile.mc_version,
        loader: profile.loader,
      });
    } catch (e) {
      onerror(e);
    } finally {
      searching = false;
    }
  }

  async function remove(mod) {
    try {
      await call("remove_mod", { name: profile.name, fileName: mod.file_name });
    } catch (e) {
      onerror(e);
    }
    refresh(profile.name);
  }
</script>

<form class="flex gap-3" onsubmit={search}>
  <input class="field" type="search" placeholder="Buscar mods en Modrinth" aria-label="Buscar mods" bind:value={query} />
  <button class="btn btn-main" disabled={searching}>{searching ? "Buscando…" : "Buscar"}</button>
</form>

{#if results}
  <div class="mt-6 flex items-center justify-between">
    <h3 class="font-medium">Resultados para {loaderName} {profile.mc_version}</h3>
    <button class="btn" onclick={() => (results = null)}>Cerrar</button>
  </div>
  <ul class="mt-2 divide-y divide-line">
    {#each results as mod (mod.project_id)}
      <li class="flex items-center gap-4 py-3">
        {#if mod.icon_url}
          <img class="size-11 shrink-0 rounded-lg bg-raised" src={mod.icon_url} alt="" loading="lazy" />
        {:else}
          <div class="size-11 shrink-0 rounded-lg bg-raised"></div>
        {/if}
        <div class="min-w-0 flex-1">
          <p class="truncate font-medium">{mod.title}</p>
          <p class="line-clamp-2 text-sm text-muted">{mod.description}</p>
          <p class="text-sm text-muted">{mod.author}, {compact(mod.downloads)} descargas</p>
        </div>
        <button
          class="btn shrink-0"
          disabled={busy || playing || ids.has(mod.project_id)}
          onclick={() => oninstall(mod.project_id)}
        >
          {ids.has(mod.project_id) ? "Instalado" : "Instalar"}
        </button>
      </li>
    {:else}
      <li class="py-6 text-muted">No hay mods de {loaderName} para {profile.mc_version} con esa búsqueda.</li>
    {/each}
  </ul>
{:else}
  <h3 class="mt-6 font-medium">Instalados</h3>
  <ul class="mt-2 divide-y divide-line">
    {#each installed as mod (mod.file_name)}
      <li class="flex items-center gap-4 py-3">
        <div class="min-w-0 flex-1">
          <p class="truncate font-medium">{mod.title}</p>
          <p class="truncate text-sm text-muted">{mod.version ?? "Añadido a mano"}</p>
          {#if mod.other_version}
            <p class="text-sm text-ember">Es para otra versión de Minecraft u otro cargador. Quítalo si el juego no arranca.</p>
          {/if}
          {#if mod.file_name.startsWith("voicechat-")}
            <p class="text-sm text-muted">El micrófono se activa solo al hablar. El servidor también necesita este mod.</p>
          {/if}
        </div>
        {#if mod.required}
          <span class="shrink-0 text-sm text-muted">Necesario para VR</span>
        {:else}
          <button class="btn shrink-0" disabled={busy || playing} onclick={() => remove(mod)}>Quitar</button>
        {/if}
      </li>
    {:else}
      <li class="py-6 text-muted">Al instalar el perfil se añaden Vivecraft y los mods de optimización.</li>
    {/each}
  </ul>
{/if}
