<script lang="ts">
  // /new: make a project on the server and open it for editing. Also where
  // the engine's `new <name>` lands on the web (the studio page sends it
  // here), so `?name=` names it.
  import { onMount } from "svelte";
  import { rememberEdit } from "../lib/engine";

  let status = "making a new app...";
  let failed = false;

  async function make() {
    failed = false;
    status = "making a new app...";
    const name = new URLSearchParams(location.search).get("name") ?? "";
    try {
      const r = await fetch("/api/new", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ name }),
      });
      if (!r.ok) throw new Error(await r.text());
      const made = await r.json();
      rememberEdit(made.edit, made.play, made.name);
      location.replace(`/edit?p=${encodeURIComponent(made.edit)}`);
    } catch (e) {
      failed = true;
      status = `couldn't make one: ${e.message || e}`;
    }
  }

  onMount(make);
</script>

<div class="page">
  <p>{status}</p>
  {#if failed}
    <button on:click={make}>try again</button>
    <a href="/">back</a>
  {/if}
</div>

<style>
  .page {
    font-family: dafont, monospace;
    color: #cde;
    background: #0b1e2b;
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 1em;
  }
  button,
  a {
    font: inherit;
    color: #9fd;
  }
</style>
