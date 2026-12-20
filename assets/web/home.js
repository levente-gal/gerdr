// The home page's and Add a project's presses (ADR 0027). The server draws
// them; this asks what a press asks, posts it to `/home?do=…` and says what
// gerdr said. The list comes back by its event stream. The home setup
// pages (setup_page.rs) are drawn the same way.
import { say, sheet } from "/feature.js";

const HEADERS = { "Content-Type": "application/json", "Datastar-Request": "true" };
const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

// A note sent before the web was drawn on the server names the old
// page's `#/go/<pane>`, `#/f/<project>/<slug>`, `#/run/<project>/<id>` or
// `#/settings/<project>`: sent on to `/go`.
{
  const [kind, a, b] = location.hash.slice(2).split("/");
  if (kind === "go" && a) location.replace(`/go?pane=${a}`);
  else if (kind === "f" && a && b) location.replace(`/go?p=${a}&s=${b}`);
  else if (kind === "run" && a && b) location.replace(`/go?p=${a}&run=${b}`);
  else if (kind === "settings" && a) location.replace(`/go?p=${a}`);
}

async function post(what, body = {}) {
  try {
    const res = await fetch(`/home?do=${what}`, { method: "POST", headers: HEADERS, body: JSON.stringify(body) });
    const a = await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
    return res.ok || a.error ? a : { error: `Bad answer (${res.status})` };
  } catch {
    return { error: "Can't reach gerdr" };
  }
}

function told(a) {
  if (a.error) say([{ text: a.error }], true);
  else say(a.said?.length ? a.said : [{ text: "Done", level: "success" }]);
  return !a.error;
}

// gerdr's live hooks: Undo and No ask first.
const HOOKS = {
  undo: { title: "Put back what gerdr changed?", body: "Each file gets back what it held before. gerdr adds no hooks after this, in a window either.", go: "Put back" },
  decline: { title: "Add no hooks?", body: "Agent chats then hear their agents only every few seconds. gerdr asks no more, in a window either.", go: "Add none" },
};
async function hooks(what) {
  if (HOOKS[what] && !(await sheet(HOOKS[what]))) return;
  told(await post("hooks", { what }));
}

// Notifications: the service worker shows what gerdr pushes. iOS has
// push only once the page is on the home screen.
const sw = "serviceWorker" in navigator ? navigator.serviceWorker.register("/sw.js").catch(() => null) : Promise.resolve(null);
const keyBytes = (b64) => Uint8Array.from(atob(b64.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));

async function pushCard() {
  const box = document.getElementById("push-card");
  if (!box) return;
  const reg = await sw;
  let sub = reg?.pushManager ? await reg.pushManager.getSubscription().catch(() => null) : undefined;
  // gerdr may have turned this phone's notifications off: then it's off here too.
  if (sub && !(await post("push-look", { e: sub.endpoint })).on) sub = null;
  let html;
  if (sub === undefined) {
    html = `<div class="quiet small">This browser can't get notifications here. On an iPhone, add gerdr to the home screen and open it from there.</div>`;
  } else if (Notification.permission === "denied") {
    html = `<div class="quiet small">Notifications are blocked for this page. Allow them in the phone's settings.</div>`;
  } else if (sub) {
    html = `<div class="small">On. While you're away from the desk, agents that need you, stage files ready for review and CI results come here.</div>
      <div class="buttons"><button type="button" data-push="test">Send a test</button><button type="button" data-push="off">Turn off</button></div>`;
  } else {
    html = `<div class="small quiet">Get a notification when an agent needs you or a stage file is ready, while you're away from the desk.</div>
      <div class="buttons"><button type="button" class="primary" data-push="on">Turn on</button></div>`;
  }
  box.innerHTML = `<h2>Notifications</h2><div class="card">${html}</div>`;
}

async function push(what) {
  if (what === "test") return told(await post("push-test"));
  // Asked before any wait: iOS allows it only straight from the tap.
  if (what === "on" && await Notification.requestPermission() !== "granted") {
    return say([{ text: "Notifications weren't allowed" }], true);
  }
  const reg = await sw;
  let sub = await reg.pushManager.getSubscription();
  if (what === "on") {
    const { key, error } = await post("push-look", { e: "" });
    if (error) return say([{ text: error }], true);
    sub = sub || await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(key) });
  }
  if (!sub) return;
  const a = await post("push", { subscription: sub.toJSON(), on: what === "on" });
  if (what === "off") await sub.unsubscribe();
  if (a.error) say([{ text: a.error }], true);
  else say([{ text: what === "on" ? "Notifications on" : "Notifications off", level: "success" }]);
  pushCard();
}

// Add a project: the folder typed, or a repository cloned into the one shown.
async function addProject(form) {
  const button = form.querySelector("button.primary");
  const clone = form.id === "clonef", was = button.textContent;
  const f = form.elements;
  button.disabled = true;
  if (clone) button.textContent = "Cloning…";
  const a = clone
    ? await post("project-clone", { url: f.url.value, into: f.into.value, name: f.name.value })
    : await post("project-add", { folder: f.folder.value, name: f.name.value });
  button.disabled = false;
  button.textContent = was;
  if (!told(a)) return;
  location.assign(`/p/${encodeURIComponent(a.id)}`);
}

// The folders in the one typed.
async function look(form) {
  const d = await post("folders", { d: form.elements.folder.value.trim() });
  if (d.error) return say([{ text: d.error }], true);
  location.assign(`/add?d=${encodeURIComponent(d.path)}`);
}

// A new project with its home repository: the flow daemon looks at the
// folder first, and nothing is written until Start on the setup page.
async function homeLook(form) {
  const button = form.querySelector("button.primary");
  const f = form.elements;
  button.disabled = true;
  const a = await post("home-look", { name: f.name.value, folder: f.folder.value, repos: f.repos.value });
  button.disabled = false;
  if (a.error) return say([{ text: a.error }], true);
  location.assign(`/setup/${encodeURIComponent(a.id)}`);
}

const setupId = () => document.getElementById("setup")?.dataset.project;

async function homeStart(form) {
  const button = form.querySelector("button.primary");
  const f = form.elements;
  const commit = [...form.querySelectorAll("input[name=commit]")].map((c) => c.checked);
  button.disabled = true;
  const a = await post("home-start", { p: setupId(), toml: f.toml.value, agents: f.agents.value, commit,
    author_name: f.author_name.value, author_email: f.author_email.value, github: f.github.checked,
    owner: Number(f.owner?.value || 0), github_name: f.github_name.value });
  button.disabled = false;
  if (a.error) say([{ text: a.error }], true);
}

// The setup's other presses: go on, copy, skip, open the project, dismiss.
async function setupPress(b) {
  const p = setupId(), what = b.dataset.home;
  if (what === "dismiss" && !(await sheet({ title: "Dismiss this setup?", body: "What it already made stays on disk.", go: "Dismiss" }))) return;
  const body = { p, what: what === "skip" ? "copy" : what };
  if (what === "continue") body.url = document.querySelector("#homeurl input")?.value || "";
  if (what === "copy") body.ticked = [...document.querySelectorAll("#homecopy input[name=copy]")].map((c) => c.checked);
  b.disabled = true;
  const a = await post("home", body);
  b.disabled = false;
  if (a.error) return say([{ text: a.error }], true);
  if (what === "finish") return location.assign(`/p/${encodeURIComponent(p)}`);
  if (what === "dismiss") location.assign("/");
}

document.addEventListener("click", (e) => {
  const b = e.target.closest?.("button");
  if (!b) return;
  if (b.dataset.hooks) hooks(b.dataset.hooks);
  else if (b.dataset.push) push(b.dataset.push);
  else if (b.dataset.home) { e.preventDefault(); setupPress(b); }
  else if (b.dataset.look !== undefined) look(b.form);
});

document.addEventListener("submit", (e) => {
  const form = e.target;
  if (form.matches("#homenf")) { e.preventDefault(); return homeLook(form); }
  if (form.matches(".homef")) { e.preventDefault(); return homeStart(form); }
  if (form.matches("#homeurl")) { e.preventDefault(); return; }
  if (!form.matches("#addf, #clonef")) return;
  e.preventDefault();
  addProject(form);
});

// Enter in the folder field shows its folders: only Add project adds it.
document.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || !e.target.matches?.("#addf input[name=folder]")) return;
  e.preventDefault();
  look(e.target.form);
});

pushCard();
