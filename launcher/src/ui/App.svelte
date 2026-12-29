<!-- SPDX-License-Identifier: LGPL-3.0-only -->
<script>
  import { onMount } from "svelte";
  import { call, errorText, listen } from "./lib/api.js";
  import Dialog from "./lib/Dialog.svelte";
  import Login from "./lib/Login.svelte";
  import Mods from "./lib/Mods.svelte";
  import ProfilePanel from "./lib/ProfilePanel.svelte";
  import Report from "./lib/Report.svelte";

  let status = $state(null);
  let profiles = $state([]);
  let versions = $state([]);
  let selectedName = $state(null);
  let tab = $state("perfil");
  let busy = $state(false);
  let progress = $state(null);
  let game = $state({ state: "idle" });
  let error = $state("");
  let dialog = $state(null);
  let draft = $state("");
  let update = $state(null);

  let selected = $derived(profiles.find((p) => p.name === selectedName));
  let playing = $derived(game.state === "starting" || game.state === "running");
  let percent = $derived(
    progress?.total ? Math.min(100, Math.floor((progress.done / progress.total) * 100)) : null,
  );
  let message = $derived.by(() => {
    if (error) return error;
    if (busy) return progress?.stage ?? "Preparando…";
    if (game.state === "starting") {
      return selected?.loader === "forge"
        ? "Abriendo Minecraft… La primera vez con Forge puede tardar varios minutos."
        : "Abriendo Minecraft…";
    }
    if (game.state === "running") return "Minecraft está abierto";
    if (game.state === "crashed") return `Minecraft se ha cerrado por un error: ${game.reason}`;
    if (game.state === "stopped" && game.code !== 0) return `Minecraft se ha cerrado con el código ${game.code}`;
    return "Listo";
  });
  let failed = $derived(!!error || game.state === "crashed");

  const fail = (e) => (error = errorText(e));

  onMount(() => {
    const listeners = [
      listen("download-progress", (event) => (progress = event.payload)),
      listen("game-state", (event) => (game = event.payload)),
      listen("update-failed", (event) => fail(event.payload)),
    ];
    Promise.all([call("app_status"), call("list_profiles")])
      .then(([s, list]) => {
        status = s;
        game = s.game;
        profiles = list;
        selectedName = list[0]?.name ?? null;
        if (!playing) findUpdate();
      })
      .catch(fail);
    call("list_versions").then((list) => (versions = list)).catch(fail);
    return () => listeners.forEach((l) => l.then((stop) => stop()));
  });

  async function run(action) {
    error = "";
    try {
      return await action();
    } catch (e) {
      fail(e);
    }
  }

  async function work(command, args) {
    busy = true;
    progress = null;
    const result = await run(() => call(command, args));
    busy = false;
    return result;
  }

  /** Sin Internet se puede seguir jugando: aquí un fallo solo queda en el log. */
  async function findUpdate() {
    busy = true;
    try {
      update = await call("prepare_update");
      if (update && !dialog) dialog = "update";
    } catch (e) {
      console.warn(e);
    }
    busy = false;
  }

  function replace(updated, oldName = updated.name) {
    profiles = profiles.map((p) => (p.name === oldName ? updated : p));
  }

  function open(kind) {
    draft = kind === "rename" ? selected.name : "";
    dialog = kind;
  }

  async function confirm() {
    const [kind, name, current] = [dialog, draft, selectedName];
    dialog = null;
    await run(async () => {
      if (kind === "update") {
        await call("install_update");
      } else if (kind === "create") {
        const created = await call("create_profile", { name });
        profiles = [...profiles, created];
        selectedName = created.name;
      } else if (kind === "rename") {
        const renamed = await call("rename_profile", { name: current, newName: name });
        replace(renamed, current);
        selectedName = renamed.name;
      } else {
        await call("delete_profile", { name: current });
        profiles = profiles.filter((p) => p.name !== current);
        selectedName = profiles[0]?.name ?? null;
      }
    });
  }

  const logout = () =>
    run(async () => {
      await call("logout");
      status.account = null;
    });
</script>

{#if !status}
  <main class="grid h-full place-items-center p-6">
    <p class={error ? "text-bad" : "text-muted"}>{error || "Cargando…"}</p>
  </main>
{:else if !status.account}
  <Login microsoftReady={status.microsoft_ready} onlogin={(account) => (status.account = account)} />
{:else}
  <div class="flex h-full flex-col">
    <header class="flex items-center gap-4 border-b border-line px-5 py-3">
      <h1 class="text-lg font-semibold">OpenForge VR</h1>
      {#if status.mock}<span class="rounded bg-raised px-2 py-1 text-sm text-muted">Juego simulado</span>{/if}
      <span class="text-sm text-muted">{status.version}</span>
      {#if update}<button class="btn btn-main" disabled={busy || playing} onclick={() => open("update")}>Actualizar</button>{/if}
      <p class="ml-auto truncate">
        {status.account.username}
        <span class="text-muted">{status.account.kind === "offline" ? "sin conexión" : "Microsoft"}</span>
      </p>
      <button class="btn shrink-0" onclick={() => (dialog = "report")}>Informar de un fallo</button>
      <button class="btn" disabled={busy || playing} onclick={logout}>Salir</button>
    </header>

    <div class="flex min-h-0 flex-1">
      <nav class="flex w-60 shrink-0 flex-col border-r border-line p-3" aria-label="Perfiles">
        <ul class="min-h-0 flex-1 space-y-1 overflow-y-auto">
          {#each profiles as profile (profile.name)}
            <li>
              <button
                class="min-h-14 w-full cursor-pointer rounded-lg px-3 text-left hover:bg-panel aria-[current=true]:bg-raised"
                aria-current={profile.name === selectedName}
                onclick={() => (selectedName = profile.name)}
              >
                <span class="block truncate font-medium">{profile.name}</span>
                <span class="text-sm text-muted">{profile.mc_version}, {profile.loader === "forge" ? "Forge" : "Fabric"}</span>
              </button>
            </li>
          {/each}
        </ul>
        <button class="btn mt-3" onclick={() => open("create")}>Nuevo perfil</button>
      </nav>

      <main class="min-w-0 flex-1 overflow-y-auto p-6">
        {#if selected}
          <div class="flex flex-wrap items-center gap-3">
            <h2 class="mr-auto truncate text-2xl font-semibold">{selected.name}</h2>
            <button class="btn" disabled={busy || playing} onclick={() => open("rename")}>Renombrar</button>
            <button class="btn" disabled={busy || playing} onclick={() => open("delete")}>Eliminar</button>
          </div>
          <div class="mt-4 mb-6 flex gap-2 border-b border-line" role="tablist">
            {#each [["perfil", "Perfil"], ["mods", "Mods"]] as [id, label] (id)}
              <button
                role="tab"
                aria-selected={tab === id}
                class="min-h-11 cursor-pointer border-b-2 border-transparent px-4 text-muted aria-selected:border-ember aria-selected:text-ink"
                onclick={() => (tab = id)}>{label}</button
              >
            {/each}
          </div>
          {#if tab === "perfil"}
            <ProfilePanel
              profile={selected}
              {versions}
              forgeVersions={status.forge_versions}
              device={status.device}
              {busy}
              {playing}
              onchange={replace}
              oninstall={() => work("install_game", { name: selected.name })}
              onplay={() => run(() => call("launch_game", { name: selected.name }))}
              onstop={() => run(() => call("stop_game"))}
              onerror={fail}
            />
          {:else}
            <Mods
              profile={selected}
              {busy}
              {playing}
              oninstall={(projectId) => work("install_mod", { name: selected.name, projectId })}
              onerror={fail}
            />
          {/if}
        {:else}
          <div class="grid h-full place-items-center text-center">
            <div>
              <p class="text-lg">Aún no hay perfiles.</p>
              <button class="btn btn-main mt-4" onclick={() => open("create")}>Crear el primero</button>
            </div>
          </div>
        {/if}
      </main>
    </div>

    <footer class="relative flex min-h-12 items-center gap-4 border-t border-line bg-panel px-5" aria-live="polite">
      {#if busy && percent !== null}
        <div class="absolute inset-x-0 top-0 h-1 bg-ember" style:width="{percent}%"></div>
      {/if}
      <p class={["min-w-0 flex-1 truncate select-text", failed && "text-bad"]} title={message}>{message}</p>
      {#if busy && percent !== null}<span class="tabular-nums">{percent} %</span>{/if}
      {#if error}<button class="btn" onclick={() => (error = "")}>Cerrar</button>{/if}
    </footer>
  </div>
{/if}

{#if dialog === "report"}
  <Report profile={selectedName} onclose={() => (dialog = null)} />
{:else if dialog === "update"}
  <Dialog title="OpenForge VR {update}" action="Actualizar" cancel="Más tarde" onconfirm={confirm} onclose={() => (dialog = null)}>
    <p>Hay una versión nueva y ya está descargada. La app se cerrará para instalarla; después, vuelve a abrirla. Tus perfiles y mundos se conservan.</p>
  </Dialog>
{:else if dialog === "delete"}
  <Dialog title="Eliminar «{selected.name}»" action="Eliminar" onconfirm={confirm} onclose={() => (dialog = null)}>
    <p>Se borrarán sus mods, ajustes y mundos guardados. No se puede deshacer.</p>
  </Dialog>
{:else if dialog}
  <Dialog
    title={dialog === "create" ? "Nuevo perfil" : "Renombrar perfil"}
    action={dialog === "create" ? "Crear" : "Guardar"}
    valid={draft.trim().length > 0}
    onconfirm={confirm}
    onclose={() => (dialog = null)}
  >
    <label for="profile-name">Nombre</label>
    <input id="profile-name" class="field mt-2" maxlength="16" autocomplete="off" bind:value={draft} />
  </Dialog>
{/if}
