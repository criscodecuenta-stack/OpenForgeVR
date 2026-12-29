<!-- SPDX-License-Identifier: LGPL-3.0-only -->
<script>
  import { onMount } from "svelte";
  import { call, errorText } from "./api.js";
  import Dialog from "./Dialog.svelte";

  let { profile, onclose } = $props();
  let description = $state("");
  let report = $state("");
  let error = $state("");

  onMount(() => {
    call("bug_report", { name: profile })
      .then((text) => (report = text))
      .catch((e) => (error = errorText(e)));
  });

  async function send() {
    error = "";
    try {
      await call("send_report", { description, report });
      onclose();
    } catch (e) {
      error = errorText(e);
    }
  }
</script>

<Dialog title="Informar de un fallo" action="Abrir GitHub" wide valid={description.trim().length > 0} onconfirm={send} {onclose}>
  <label for="report-text">¿Qué ha pasado?</label>
  <textarea
    id="report-text"
    class="field mt-2 min-h-24 py-2"
    maxlength="600"
    placeholder="Qué estabas haciendo y qué esperabas que pasara"
    bind:value={description}
  ></textarea>
  <p class="mt-3 text-sm text-muted">
    Se abrirá GitHub con el informe escrito. Allí entras con tu cuenta y pulsas para publicarlo. Será público.
  </p>
  <details class="mt-3">
    <summary class="flex min-h-11 cursor-pointer items-center font-medium">Ver los datos que se añaden</summary>
    <pre class="max-h-48 overflow-auto rounded-lg bg-base p-3 text-sm whitespace-pre-wrap select-text">{report}</pre>
  </details>
  {#if error}<p class="mt-3 text-bad" role="alert">{error}</p>{/if}
</Dialog>
