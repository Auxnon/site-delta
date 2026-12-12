<script lang="ts">
  // /edit?p=<edit id>: the web studio. The app's files on the left, edited
  // here and saved to the project's folder on the server; the engine on the
  // right runs the app, and each save reloads it with the engine's own
  // `reload`. The engine's `new` lands on /new, which makes another app.
  //
  // The engine's own tools (Ctrl+E/P/M/T) don't run on the web yet, so
  // editing happens on this page for now.
  import { onMount } from "svelte";
  import { loadEngine, moduleUrl, projectId, rememberEdit } from "../lib/engine";

  type FileInfo = { path: string; size: number };

  const id = projectId();
  const api = `/api/edit/${id}`;

  let name = "";
  let play = "";
  let files: FileInfo[] = [];
  let current = "";
  let text = "";
  let saved = "";
  let preview = "";
  let note = "";
  let error = "";
  let ready = false;
  let el: any;
  let upload: HTMLInputElement;

  $: dirty = isText(current) && text !== saved;
  $: playLink = play ? `${location.origin}/play?p=${play}` : "";

  const isText = (p: string) => p.endsWith(".lua");

  function say(s: string) {
    note = s;
    setTimeout(() => {
      if (note === s) note = "";
    }, 3000);
  }

  async function list() {
    const r = await fetch(api);
    if (!r.ok) throw new Error(r.status === 404 ? "no such app" : await r.text());
    const l = await r.json();
    name = l.name;
    play = l.play;
    files = l.files;
    rememberEdit(id, play, name);
  }

  async function open(path: string) {
    if (dirty && !confirm(`${current} isn't saved. Leave it?`)) return;
    if (preview) URL.revokeObjectURL(preview);
    preview = "";
    current = path;
    const r = await fetch(`${api}/file/${path}`);
    if (!r.ok) {
      say(`couldn't open ${path}`);
      return;
    }
    if (isText(path)) {
      text = await r.text();
      saved = text;
    } else {
      text = saved = "";
      if (path.endsWith(".png")) preview = URL.createObjectURL(await r.blob());
    }
  }

  async function put(path: string, body: BodyInit): Promise<boolean> {
    const r = await fetch(`${api}/file/${path}`, { method: "PUT", body });
    if (!r.ok) {
      say(`${path}: ${await r.text()}`);
      return false;
    }
    return true;
  }

  /** Save, then reload the app the way Ctrl+R does. */
  async function save() {
    if (!dirty) return;
    const body = text;
    if (await put(current, body)) {
      saved = body;
      await list();
      el?.command("reload");
      say(`saved ${current}`);
    }
  }

  async function remove() {
    if (!current || !confirm(`Delete ${current}?`)) return;
    const r = await fetch(`${api}/file/${current}`, { method: "DELETE" });
    if (r.ok) {
      say(`deleted ${current}`);
      current = text = saved = "";
      await list();
      el?.command("reload");
    }
  }

  async function newScript() {
    const n = prompt("script name (letters, numbers, - and _)", "thing");
    if (!n) return;
    const path = `scripts/${n.replace(/\.lua$/, "")}.lua`;
    if (files.some((f) => f.path === path)) return open(path);
    if (await put(path, "-- " + n + "\n")) {
      await list();
      await open(path);
    }
  }

  /** Files go where the engine looks for their kind. */
  function folderFor(file: string): string | null {
    const ext = file.split(".").pop()?.toLowerCase();
    if (ext === "lua") return "scripts";
    if (ext === "png" || ext === "glb" || ext === "chunk") return "assets";
    if (ext === "ogg") return "sounds";
    return null;
  }

  async function uploaded() {
    for (const f of Array.from(upload.files ?? [])) {
      const folder = folderFor(f.name);
      if (!folder) {
        say(`${f.name}: not a file an app takes (lua, png, glb, chunk, ogg)`);
        continue;
      }
      if (await put(`${folder}/${f.name}`, f)) say(`added ${f.name}`);
    }
    upload.value = "";
    await list();
    el?.command("reload");
  }

  function keys(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key === "s") {
      e.preventDefault();
      save();
    } else if (e.key === "Tab" && e.target instanceof HTMLTextAreaElement) {
      e.preventDefault();
      const t = e.target;
      const a = t.selectionStart;
      text = text.slice(0, a) + "\t" + text.slice(t.selectionEnd);
      requestAnimationFrame(() => (t.selectionStart = t.selectionEnd = a + 1));
    }
  }

  function copyPlay() {
    navigator.clipboard?.writeText(playLink);
    say("play link copied");
  }

  // The engine's `new`: no folder to make in a browser, so make a project.
  function onNew(e: CustomEvent) {
    location.href = `/new?name=${encodeURIComponent(e.detail ?? "")}`;
  }

  $: if (el) el.addEventListener("new", onNew);

  onMount(async () => {
    window.addEventListener("beforeunload", (e) => {
      if (dirty) e.preventDefault();
    });
    if (!id) {
      error = "no app named: /edit?p=<id>, or make one at /new";
      return;
    }
    try {
      await list();
      await loadEngine("studio");
      ready = true;
      const main = files.find((f) => f.path === "scripts/main.lua");
      if (main) await open(main.path);
    } catch (e) {
      error = e.message;
    }
  });
</script>

<svelte:window on:keydown={keys} />

{#if error}
  <p class="note big">{error}</p>
{:else}
  <div class="studio">
    <aside>
      <div class="bar">
        <b>{name}</b>
        <span class="tools">
          <button on:click={newScript} title="new script">+lua</button>
          <button on:click={() => upload.click()} title="add png, glb, chunk, ogg or lua">add</button>
          <input type="file" multiple hidden bind:this={upload} on:change={uploaded} />
        </span>
      </div>
      <ul>
        {#each files as f}
          <li class:on={f.path === current}>
            <button on:click={() => open(f.path)}>{f.path}</button>
          </li>
        {/each}
      </ul>
      <div class="bar">
        {#if playLink}
          <button on:click={copyPlay} title={playLink}>copy play link</button>
          <a href={playLink} target="_blank" rel="noreferrer">play</a>
        {/if}
        <a href="/new">new app</a>
      </div>
      <p class="hint">
        Anyone with this page's link can edit the app. Share the play link
        to let people play it.
      </p>
    </aside>
    <section class="edit">
      <div class="bar">
        <span>{current}{dirty ? " *" : ""}</span>
        <span class="tools">
          {#if note}<span class="note">{note}</span>{/if}
          <button on:click={save} disabled={!dirty}>save</button>
          <button on:click={() => el?.command("reload")}>reload</button>
          {#if current && current !== "scripts/main.lua"}
            <button on:click={remove}>delete</button>
          {/if}
        </span>
      </div>
      {#if isText(current)}
        <textarea bind:value={text} spellcheck="false" />
      {:else if preview}
        <div class="preview"><img src={preview} alt={current} /></div>
      {:else if current}
        <p class="hint">{current} can't be edited here: add a new one to replace it.</p>
      {/if}
    </section>
    <section class="run">
      {#if ready}
        <petrichor-64
          bind:this={el}
          module={moduleUrl("studio")}
          cart={`${api}/cart`}
          policy={'{"files":null}'}
        />
      {/if}
    </section>
  </div>
{/if}

<style>
  .studio {
    position: fixed;
    inset: 0;
    display: grid;
    grid-template-columns: 14em minmax(20em, 1fr) minmax(20em, 1.2fr);
    background: #0b1e2b;
    color: #cde;
    font-family: dafont, monospace;
  }
  aside {
    display: flex;
    flex-direction: column;
    border-right: 1px solid #2e5566;
    min-height: 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow: auto;
    flex: 1;
  }
  li button {
    width: 100%;
    text-align: left;
    background: none;
    border: 0;
    color: inherit;
    padding: 0.2em 0.6em;
    font: inherit;
    cursor: pointer;
  }
  li.on button {
    background: #1f4a5a;
  }
  .bar {
    display: flex;
    gap: 0.5em;
    align-items: center;
    justify-content: space-between;
    padding: 0.4em 0.6em;
    background: #12303f;
    flex-wrap: wrap;
  }
  .tools {
    display: flex;
    gap: 0.4em;
    align-items: center;
  }
  button,
  a {
    font: inherit;
    color: #9fd;
  }
  button {
    background: #12293a;
    border: 1px solid #2e5566;
    cursor: pointer;
  }
  button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .edit {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border-right: 1px solid #2e5566;
  }
  textarea {
    flex: 1;
    background: #0b1e2b;
    color: #e6eee8;
    border: 0;
    padding: 0.6em;
    font-family: monospace;
    font-size: 14px;
    tab-size: 4;
    resize: none;
    outline: none;
  }
  .preview {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .preview img {
    image-rendering: pixelated;
    width: 50%;
    max-width: 512px;
  }
  .run {
    min-width: 0;
    background: #111;
  }
  petrichor-64 {
    display: block;
    width: 100%;
    height: 100%;
  }
  .hint {
    font-size: 0.8em;
    opacity: 0.7;
    padding: 0 0.6em;
  }
  .note {
    color: #fc9;
  }
  .big {
    text-align: center;
    margin-top: 40vh;
  }
</style>
