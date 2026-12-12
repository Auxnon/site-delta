import "./app.scss";

import App from "./App.svelte";
import NewApp from "./pages/NewApp.svelte";
import Studio from "./pages/Studio.svelte";
import Player from "./pages/Player.svelte";

// One page per path: the docs at /, and the web studio's three. The server
// answers /new, /edit and /play with this same index.html.
const pages = { "/new": NewApp, "/edit": Studio, "/play": Player };
const Page = pages[location.pathname.replace(/\/+$/, "")] ?? App;

const app = new Page({
  target: document.getElementById("app"),
});

export default app;
