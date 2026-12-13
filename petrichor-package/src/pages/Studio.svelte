<script lang="ts">
  // /edit?p=<edit id>: the web studio. The engine runs the app, and its own
  // tools edit it (Ctrl+E code, Ctrl+P images, Ctrl+M models, Ctrl+T tiles,
  // Ctrl+N sound, or the strip under the console). Whatever a tool writes
  // comes out of the engine as a `file` event, which this page saves to the
  // project's folder on the server. The side bar lists the files, adds new
  // ones and deletes them. The engine's `new` lands on /new.
  //
  // The tools wait on the page through shared memory, so this page and the
  // studio build are served cross-origin isolated (COOP/COEP); the site's
  // server sends the headers.
  import { onMount } from "svelte";
  import { loadEngine, moduleUrl, projectId, rememberEdit } from "../lib/engine";

  type FileInfo = { path: string; size: number };

  const id = projectId();
  const api = `/api/edit/${id}`;
  const isolated = typeof crossOriginIsolated !== "undefined" && crossOriginIsolated;

  let name = "";
  let play = "";
  let files: FileInfo[] = [];
  let note = "";
  let error = "";
  let ready = false;
  // bumped to start the engine again, after a change it didn't make itself
  let run = 0;
  let pending = 0;
  let upload: HTMLInputElement;

  $: playLink = play ? `${location.origin}/play?p=${play}` : "";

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

  // The server's own rule (projects.rs `app_path`): icon.png, or one known
  // folder and one plain name. Checked here too, since the path goes into a
  // URL and a browser resolves `..` (and `%2e%2e`) in one before sending it.
  const appPath = /^(icon\.png|(scripts|assets|sounds)\/[A-Za-z0-9][A-Za-z0-9_.-]{0,63})$/;
  const fileUrl = (path: string) =>
    `${api}/file/${path.split("/").map(encodeURIComponent).join("/")}`;

  // One request at a time, in the order the engine wrote, so two saves of
  // one file can't land out of order.
  let queue: Promise<unknown> = Promise.resolve();
  function send(path: string, init: RequestInit): Promise<boolean> {
    if (!appPath.test(path) || path.includes("..")) {
      say(`${path}: not a file an app keeps`);
      return Promise.resolve(false);
    }
    pending++;
    const done = queue.then(async () => {
      try {
        const r = await fetch(fileUrl(path), init);
        if (!r.ok) say(`${path}: ${await r.text()}`);
        return r.ok;
      } catch {
        say(`${path}: couldn't reach the server`);
        return false;
      } finally {
        pending--;
      }
    });
    queue = done;
    return done;
  }

  let relist: ReturnType<typeof setTimeout> | undefined;
  function listSoon() {
    clearTimeout(relist);
    relist = setTimeout(() => list().catch(() => {}), 300);
  }

  /** A tool wrote a file (or removed one, `data` null): keep it. */
  async function onFile(e: CustomEvent) {
    const { path, data } = e.detail ?? {};
    if (typeof path !== "string") return;
    const ok = data
      ? await send(path, { method: "PUT", body: data })
      : await send(path, { method: "DELETE" });
    if (ok) say(data ? `saved ${path}` : `deleted ${path}`);
    listSoon();
  }

  // The engine's `new`: no folder to make in a browser, so make a project.
  function onNew(e: CustomEvent) {
    location.href = `/new?name=${encodeURIComponent(e.detail ?? "")}`;
  }

  function engine(el: HTMLElement) {
    el.addEventListener("file", onFile);
    el.addEventListener("new", onNew);
    return {
      destroy() {
        el.removeEventListener("file", onFile);
        el.removeEventListener("new", onNew);
      },
    };
  }

  /** Files go where the engine looks for their kind. */
  function folderFor(file: string): string | null {
    const ext = file.split(".").pop()?.toLowerCase();
    if (ext === "lua") return "scripts";
    if (ext === "png" || ext === "glb" || ext === "chunk") return "assets";
    if (ext === "ogg") return "sounds";
    return null;
  }

  // The engine holds the app's files in memory and only learns of its own
  // writes, so a change made here starts it again from the server's copy.
  async function uploaded() {
    let added = false;
    for (const f of Array.from(upload.files ?? [])) {
      const folder = folderFor(f.name);
      if (!folder) {
        say(`${f.name}: not a file an app takes (lua, png, glb, chunk, ogg)`);
        continue;
      }
      if (await send(`${folder}/${f.name}`, { method: "PUT", body: f })) {
        say(`added ${f.name}`);
        added = true;
      }
    }
    upload.value = "";
    await list();
    if (added) run++;
  }

  async function remove(path: string) {
    if (!confirm(`Delete ${path}?`)) return;
    if (await send(path, { method: "DELETE" })) {
      say(`deleted ${path}`);
      await list();
      run++;
    }
  }

  function copyPlay() {
    navigator.clipboard?.writeText(playLink);
    say("play link copied");
  }

  onMount(async () => {
    window.addEventListener("beforeunload", (e) => {
      if (pending > 0) e.preventDefault();
    });
    if (!id) {
      error = "no app named: /edit?p=<id>, or make one at /new";
      return;
    }
    try {
      await list();
      await loadEngine("studio");
      ready = true;
    } catch (e) {
      error = e.message;
    }
  });
</script>

{#if error}
  <p class="note big">{error}</p>
{:else}
  <div class="studio">
    <aside>
      <div class="bar">
        <b>{name}</b>
        <span class="tools">
          <button on:click={() => upload.click()} title="add png, glb, chunk, ogg or lua">add</button>
          <input type="file" multiple hidden bind:this={upload} on:change={uploaded} />
        </span>
      </div>
      <ul>
        {#each files as f}
          <li>
            <span>{f.path}</span>
            {#if f.path !== "scripts/main.lua"}
              <button class="x" on:click={() => remove(f.path)} title="delete {f.path}">×</button>
            {/if}
          </li>
        {/each}
      </ul>
      <p class="note">{pending > 0 ? "saving…" : note}</p>
      {#if !isolated}
        <p class="note">
          This page isn't cross-origin isolated, so the tools can't read or
          save the app here.
        </p>
      {/if}
      <p class="hint">
        Ctrl+E code, Ctrl+P images, Ctrl+M models, Ctrl+T tiles, Ctrl+N
        sound; Ctrl+R runs what's saved. What the tools save is kept here.
      </p>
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
    <section class="run">
      {#if ready}
        {#key run}
          <petrichor-64
            use:engine
            module={moduleUrl("studio")}
            cart={`${api}/cart`}
            policy={'{"files":null}'}
          />
        {/key}
      {/if}
    </section>
  </div>
{/if}

<style>
  .studio {
    position: fixed;
    inset: 0;
    display: grid;
    grid-template-columns: 16em 1fr;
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
  li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0.2em 0.6em;
    word-break: break-all;
  }
  .x {
    border: 0;
    background: none;
    opacity: 0.5;
  }
  .x:hover {
    opacity: 1;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow: auto;
    flex: 1;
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
