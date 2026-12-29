<!-- SPDX-License-Identifier: LGPL-3.0-only -->
<script>
  let { title, action, cancel = "Cancelar", onconfirm, onclose, valid = true, wide = false, children } = $props();
  let dialog;

  $effect(() => dialog.showModal());

  function submit(event) {
    event.preventDefault();
    onconfirm();
  }
</script>

<dialog
  bind:this={dialog}
  {onclose}
  class="m-auto w-full {wide ? 'max-w-2xl' : 'max-w-sm'} rounded-xl bg-panel p-6 text-ink backdrop:bg-black/60"
>
  <form onsubmit={submit}>
    <h2 class="text-xl font-semibold">{title}</h2>
    <div class="mt-3">{@render children()}</div>
    <div class="mt-6 flex justify-end gap-3">
      <button type="button" class="btn" onclick={() => dialog.close()}>{cancel}</button>
      <button class="btn btn-main" disabled={!valid}>{action}</button>
    </div>
  </form>
</dialog>
