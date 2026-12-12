<script lang="ts">
  // /play?p=<play id>: an app, locked. The player build (no tools, no strip)
  // under the sandbox policy: no console, no loading other apps, no files, no
  // network, nothing but drawing, sound and input.
  import { onMount } from "svelte";
  import { loadEngine, moduleUrl, projectId } from "../lib/engine";

  const id = projectId();
  let ready = false;
  let error = "";

  onMount(async () => {
    if (!id) {
      error = "no app named: /play?p=<id>";
      return;
    }
    try {
      await loadEngine("player");
      ready = true;
    } catch (e) {
      error = e.message;
    }
  });
</script>

<div class="stage">
  {#if error}
    <p class="note">{error}</p>
  {:else if ready}
    <petrichor-64
      module={moduleUrl("player")}
      cart={`/api/play/${id}/cart`}
      policy="sandbox"
    />
  {/if}
</div>

<style>
  .stage {
    position: fixed;
    inset: 0;
    background: #111;
  }
  petrichor-64 {
    display: block;
    width: 100%;
    height: 100%;
  }
  .note {
    font-family: dafont, monospace;
    color: #cde;
    text-align: center;
    margin-top: 40vh;
  }
</style>
