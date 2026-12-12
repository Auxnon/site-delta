// The engine's web builds, served by the site under /engine/: the studio
// (tools built in) for /edit, the smaller player for /play. Each is
// `just web-site <site>/petrichor-dist/engine` in the engine repo.
export type Build = "studio" | "player";

const loaded: Partial<Record<Build, Promise<void>>> = {};

/** The build's `<petrichor-64>` element, defined once per page. */
export function loadEngine(build: Build): Promise<void> {
  if (!loaded[build]) {
    loaded[build] = new Promise((resolve, reject) => {
      const s = document.createElement("script");
      s.type = "module";
      s.src = `/engine/${build}/petrichor64-element.js`;
      s.onload = () => resolve();
      s.onerror = () => reject(new Error(`couldn't load the ${build} engine`));
      document.head.appendChild(s);
    });
  }
  return loaded[build];
}

export function moduleUrl(build: Build): string {
  return `/engine/${build}/Petrichor64.js`;
}

/** The `p` in the page's query: a project id. */
export function projectId(): string {
  const p = new URLSearchParams(location.search).get("p") ?? "";
  return /^[A-Za-z0-9]{1,40}$/.test(p) ? p : "";
}

/** The edit links this browser has made, newest first, so /new can list them. */
export function rememberEdit(edit: string, play: string, name: string) {
  const key = "p64-projects";
  let list: { edit: string; play: string; name: string }[] = [];
  try {
    list = JSON.parse(localStorage.getItem(key) ?? "[]");
  } catch {}
  list = [{ edit, play, name }, ...list.filter((x) => x.edit !== edit)].slice(0, 50);
  localStorage.setItem(key, JSON.stringify(list));
}
