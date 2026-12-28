<!-- SPDX-License-Identifier: LGPL-3.0-only -->
<script>
  import { onDestroy } from "svelte";
  import { call, errorText, listen } from "./api.js";

  let { microsoftReady, onlogin } = $props();
  let name = $state("");
  let code = $state(null);
  let waiting = $state(false);
  let error = $state("");

  const unlisten = listen("device-code", (event) => (code = event.payload));
  onDestroy(() => unlisten.then((stop) => stop()));

  async function offline(event) {
    event.preventDefault();
    error = "";
    try {
      onlogin(await call("login_offline", { name }));
    } catch (e) {
      error = errorText(e);
    }
  }

  async function microsoft() {
    error = "";
    waiting = true;
    try {
      onlogin(await call("login_microsoft"));
    } catch (e) {
      error = errorText(e);
    } finally {
      waiting = false;
      code = null;
    }
  }
</script>

<main class="grid h-full place-items-center overflow-y-auto p-6">
  <div class="w-full max-w-sm">
    <h1 class="text-3xl font-semibold">OpenForge VR</h1>
    <p class="mt-2 text-muted">Entra para jugar a Minecraft: Java Edition.</p>

    {#if waiting}
      <div class="mt-8 rounded-xl bg-panel p-5">
        {#if code}
          <p>Abre <strong class="select-text">{code.verification_uri}</strong> en el móvil o el PC y escribe:</p>
          <p class="my-4 text-center font-mono text-3xl tracking-widest select-text">{code.user_code}</p>
          <p class="text-sm text-muted">Esta pantalla avanzará sola.</p>
        {:else}
          <p>Pidiendo un código a Microsoft…</p>
        {/if}
        <button class="btn mt-5 w-full" onclick={() => call("cancel_login")}>Cancelar</button>
      </div>
    {:else}
      <button class="btn btn-main mt-8 w-full" disabled={!microsoftReady} onclick={microsoft}>
        Entrar con Microsoft
      </button>
      {#if !microsoftReady}
        <p class="mt-2 text-sm text-muted">Falta <code>microsoft_client_id</code> en config.json.</p>
      {/if}

      <form class="mt-8 border-t border-line pt-6" onsubmit={offline}>
        <label class="font-medium" for="player">Jugar sin conexión</label>
        <input
          id="player"
          class="field mt-2"
          placeholder="Nombre de jugador"
          maxlength="16"
          autocomplete="off"
          bind:value={name}
        />
        <button class="btn mt-3 w-full" disabled={name.trim().length < 3}>Entrar sin conexión</button>
        <p class="mt-2 text-sm text-muted">Los servidores online piden una cuenta de Microsoft.</p>
      </form>
    {/if}

    {#if error}<p class="mt-4 text-bad" role="alert">{error}</p>{/if}
  </div>
</main>
