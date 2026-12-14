// The web view: features, their stages and agents, read from gerdr's
// `--web` server. It reads again what it shows when the server's event
// stream says the flow changed (slowly polling while that is down), and an
// agent's pane every 2 s. Its presses go back there: a new feature, a
// stage page's buttons and send-backs to gerdr, lines and keys to an
// agent's pane. Narrow, it is the phone's pages stacked; wide (900 px and
// more), the desktop's look: the features down the left (`sideRender`).

const main = document.getElementById("main");
const titleEl = document.getElementById("title");
const back = document.getElementById("back");
const seen = document.getElementById("seen");
const work = document.getElementById("work");
const headMenu = document.getElementById("headMenu");
const offline = document.getElementById("offline");
const note = document.getElementById("note");
const bar = document.getElementById("bar");
// On a pane's page scrolled up from its end, a button goes back to it.
const toEnd = document.getElementById("end");

// Colours an agent pane's output. Served from here: no outside script
// runs on a page that can type to agents.
import { AnsiUp } from "/ansi_up.js";

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) =>
  ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const q = (o) => new URLSearchParams(o).toString();

// As the desktop says it (clock.rs): "5m ago", "3h ago", "yesterday".
function ago(at, now) {
  const s = Math.max(0, now - at);
  const DAY = 86400;
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  if (s < DAY) return `${Math.floor(s / 3600)}h ago`;
  if (s < 2 * DAY) return "yesterday";
  if (s < 7 * DAY) return `${Math.floor(s / DAY)}d ago`;
  if (s < 35 * DAY) return `${Math.floor(s / (7 * DAY))}w ago`;
  return `${Math.floor(s / (30 * DAY))}mo ago`;
}

let lastOk = 0;
function showSeen() {
  seen.textContent = lastOk ? `updated ${ago(lastOk / 1000, Date.now() / 1000)}` : "";
}
setInterval(showSeen, 15000);

async function get(url) {
  let res;
  try {
    res = await fetch(url, { cache: "no-store" });
  } catch {
    offline.textContent = "Can't reach gerdr. Is Tailscale on, and the web view running?";
    offline.hidden = false;
    throw new Error("offline");
  }
  const body = await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
  if (!res.ok) throw new Error(body.error || `Error ${res.status}`);
  offline.hidden = true;
  lastOk = Date.now();
  showSeen();
  return body;
}

// Say what gerdr said, for a few seconds: a warning longer, an error
// longest, as the desktop's toasts. A tap puts it away.
let noteTimer = null;
function say(lines, bad) {
  if (!lines.length) return;
  const level = (l) => l.level || (bad ? "error" : "");
  note.innerHTML = lines.map((l) => `<div class="${esc(level(l))}">${esc(l.text)}${noteButton(l.button)}</div>`).join("");
  note.hidden = false;
  clearTimeout(noteTimer);
  const worst = lines.some((l) => level(l) === "error") ? 10000 : lines.some((l) => level(l) === "warning") ? 7000 : 6000;
  noteTimer = setTimeout(() => { note.hidden = true; }, worst);
}
note.addEventListener("click", async (e) => {
  note.hidden = true;
  const b = e.target.closest("[data-flow]");
  if (!b) return;
  const a = await post("/api/button", { button: JSON.parse(b.dataset.flow) });
  if (a.error) return say([{ text: a.error }], true);
  say(a.said || []);
  render(false, true);
});

// A toast's button: a link to what it shows, or what it does, pressed.
function noteButton(b) {
  if (!b) return "";
  if (b.href) return ` <a class="note-go" href="${esc(b.href)}">${esc(b.label)}</a>`;
  return ` <button class="note-go" data-flow="${esc(JSON.stringify(b.flow))}">${esc(b.label)}</button>`;
}

async function post(path, body) {
  let res;
  try {
    res = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Gerdr": "phone" },
      body: JSON.stringify(body),
    });
  } catch {
    return { error: "Can't reach gerdr" };
  }
  return res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
}

// Ask gerdr to do it; a confirm it asks is asked here, and on yes sent
// again to be answered there. True when it went.
async function ask(path, body) {
  let answer = await post(path, body);
  // The Ship sheet: its steps, and the squash's commit message to edit.
  if (answer.ship) {
    const sh = answer.ship;
    say(answer.said || []);
    const sheetArgs = { title: sh.title, body: sh.body, go: sh.go };
    const message = sh.message == null ? ""
      : await sheetAsk({ ...sheetArgs, field: true, label: sh.field, keep: true, value: sh.message, draft: `${location.hash} ship` });
    if (message === null || (sh.message == null && !(await sheetAsk(sheetArgs)))) { render(false, true); return false; }
    answer = await post("/api/ship", { p: body.p, s: body.s, asked: sh.asked, message });
  }
  // Again when what it asked about changed before the yes.
  while (answer.asks) {
    const a = answer.asks;
    const picked = await sheetAsk({ title: a.title, body: a.body, go: a.go || "Go", other: a.other });
    if (!picked) return false;
    answer = await post(path, { ...body, ...a.with, confirm: true, other: picked === "other" });
  }
  if (answer.error) { say([{ text: answer.error }], true); return false; }
  say(answer.said || []);
  if (!(answer.said || []).length) say([{ text: "Done", level: "success" }]);
  render(false, true);
  return true;
}

const STATUS = { "working": "working", "waiting for you": "waiting" };
// An agent: a dot that blinks while it works.
const chip = (a, text) => {
  const cls = STATUS[a.status] || a.status;
  return `<span class="chip ${esc(cls)}"><span class="sdot${cls === "working" ? " blink" : ""}"></span>${esc(text)}</span>`;
};
const chips = (agents) => agents.length
  ? `<div class="chips">${agents.map((a) => chip(a, `${a.label}: ${a.status}`)).join("")}</div>`
  : "";
const href = (...parts) => "#/" + parts.map(encodeURIComponent).join("/");

// Each stage's mark, as gerdr's rail reads it; from the stages alone when
// gerdr couldn't be asked.
const marks = (f) => f.card?.marks || f.stages.map((s) => s.done ? "done" : s.now ? "current" : "later");

// The stage dots of a sidebar card: the big one blinks while it runs.
function dots(f) {
  const big = f.card ? f.card.big : f.stages.findIndex((s) => s.now);
  return `<span class="dots">${marks(f).map((m, i) => {
    const run = i === big && (f.card ? f.card.running : toneOf(f) === "working") ? " blink" : "";
    return `<span class="dot ${esc(m)}${i === big ? " big" : ""}${run}" title="${esc(f.stages[i]?.label)}"></span>`;
  }).join("")}</span>`;
}

const toneOf = (f) => f.card?.tone ||
  (f.waits ? "waits" : f.agents.some((a) => a.status === "working") ? "working" : "idle");
// The stage it is at: gerdr's card says, else its file.
const atStage = (f) => f.card ? f.stages[f.card.big]?.label ?? f.stage : f.stage;

// What it waits for, from another stage's page: that stage, what to do and
// since when, a tap away. Its own page says it in full.
function waitsLink(f, p, s) {
  const w = f.waits;
  const at = f.card ? f.card.big : f.stages.findIndex((x) => x.now);
  if (!w || at < 0 || at === f.page.stage) return "";
  return `<a class="waits" href="${href("f", p, s, String(at))}"><span><b>${esc(f.stages[at].label)} waits</b> · ${esc(w.next)} · ${ago(w.since, f.now)}</span><span class="chev">›</span></a>`;
}

// A sidebar card: its line says what it waits for, its page says more;
// only agents at work or waiting show.
function card(f, now, here = false) {
  return `<a class="card tone-${esc(toneOf(f))}${here ? " here" : ""}" data-key="${esc(f.project)}/${esc(f.slug)}" href="${href("f", f.project, f.slug)}"${here ? ` aria-current="page"` : ""}>
    <div class="top"><span class="name">${esc(f.title)}</span><span class="ago">${ago(f.updated, now)}</span></div>
    <div class="meta">${esc(f.projectName)}</div>
    <div class="status">${dots(f)}<span class="line">${esc(f.card?.line || f.stage)}</span></div>
    ${chips(f.agents.filter((a) => !["idle", "unknown"].includes(a.status)))}
  </a>`;
}

// Notifications: the service worker shows what gerdr pushes. iOS has
// push only once the page is on the home screen.
const sw = "serviceWorker" in navigator ? navigator.serviceWorker.register("/sw.js").catch(() => null) : Promise.resolve(null);
navigator.serviceWorker?.addEventListener("message", (e) => { if (e.data?.go) location.hash = e.data.go; });

async function pushSub() {
  const reg = await sw;
  return reg?.pushManager ? reg.pushManager.getSubscription() : undefined;
}

async function pushCard() {
  let sub = await pushSub().catch(() => undefined);
  // gerdr may have turned this phone's notifications off: then it's off here too.
  if (sub && !(await get("/api/push?e=" + encodeURIComponent(sub.endpoint)).catch(() => ({}))).on) sub = null;
  let html = `<h2>Notifications</h2><div class="card">`;
  if (sub === undefined) {
    html += `<div class="quiet small">This browser can't get notifications here. On an iPhone, add gerdr to the home screen and open it from there.</div>`;
  } else if (Notification.permission === "denied") {
    html += `<div class="quiet small">Notifications are blocked for this page. Allow them in the phone's settings.</div>`;
  } else if (sub) {
    html += `<div class="small">On. While you're away from the desk, agents that need you, stage files ready for review and CI results come here.</div>
      <div class="buttons"><button data-push="test">Send a test</button><button data-push="off">Turn off</button></div>`;
  } else {
    html += `<div class="small quiet">Get a notification when an agent needs you or a stage file is ready, while you're away from the desk.</div>
      <div class="buttons"><button class="primary" data-push="on">Turn on</button></div>`;
  }
  return html + `</div>`;
}

const keyBytes = (b64) => Uint8Array.from(atob(b64.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));

async function push(what) {
  if (what === "test") {
    const a = await post("/api/push-test", {});
    return say(a.error ? [{ text: a.error }] : a.said, !!a.error);
  }
  // Asked before any wait: iOS allows it only straight from the tap.
  if (what === "on" && await Notification.requestPermission() !== "granted") {
    return say([{ text: "Notifications weren't allowed" }], true);
  }
  const reg = await sw;
  let sub = await reg.pushManager.getSubscription();
  if (what === "on") {
    const { key } = await get("/api/push");
    sub = sub || await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(key) });
  }
  if (!sub) return;
  const a = await post("/api/push", { subscription: sub.toJSON(), on: what === "on" });
  if (what === "off") await sub.unsubscribe();
  if (a.error) say([{ text: a.error }], true);
  else say([{ text: what === "on" ? "Notifications on" : "Notifications off", level: "success" }]);
  render(false, true);
}

// A note's tap on an agent: its feature's page of it.
async function go(pane) {
  const d = await features();
  const f = d.features.find((f) => f.agents.some((a) => a.pane === pane));
  const w = d.agents.find((w) => w.agents.some((a) => a.pane === pane));
  location.replace(f ? href("pane", f.project, f.slug, pane) : w ? href("agent", w.project, pane) : "#/");
  return { title: "gerdr", html: "" };
}

// The features, those waiting for you first, as cards; `at` the one shown.
function featureCards(d, at = "") {
  const waiting = d.features.filter((f) => f.waits);
  const rest = d.features.filter((f) => !f.waits);
  const group = (name, fs) => fs.length
    ? `<h2>${name} <span class="count">${fs.length}</span></h2>` +
      fs.map((f) => card(f, d.now, `${f.project}/${f.slug}` === at)).join("") : "";
  const none = d.features.length ? "" : `<p class="quiet">No open features.</p>`;
  return none + group("Waiting for you", waiting) + group("In progress", rest) +
    `<a class="new-link" href="#/new">New feature</a>`;
}

// Home: the open features (wide, the sidebar's) and the open agents, of
// every project. A project's own page is picked in the header.
async function list() {
  const [d, listed, hooks] = await Promise.all([features(), get("/api/projects"),
    writable ? get("/api/hooks").catch(() => null) : null]);
  let html = d.problems.map((p) => `<p class="error">${esc(p)}</p>`).join("");
  html += hooksCard(hooks);
  if (!wide()) html += featureCards(d);
  html += d.agents.map(workspaceAgents).join("");
  if (listed.error) html += `<p class="error">${esc(listed.error)}</p>`;
  else if (!listed.projects.length) html += `<p class="quiet">No projects yet.</p><a class="new-link" href="#/add">Add a project</a>`;
  html += await pushCard();
  return { title: "gerdr", html };
}

// gerdr's live hooks, with no window to add them: asked once, then Undo.
function hooksCard(h) {
  if (h?.ask) {
    return `<div class="card"><div class="small">Agent chats can hear their agents at once, and show their questions here.
      gerdr adds its hooks to ${esc(h.missing.join(", "))} for that.</div>
      <div class="buttons"><button class="primary" data-hooks="add">Add hooks</button><button data-hooks="decline">No</button></div></div>`;
  }
  if (!h?.added.length) return "";
  return `<div class="card"><div class="quiet small">gerdr added its hooks to ${esc(h.added.join(", "))}.</div>
    <div class="buttons"><button data-hooks="undo">Undo</button></div></div>`;
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-hooks]");
  if (!b) return;
  const what = b.dataset.hooks;
  if (what === "undo" && !(await sheetAsk({ title: "Take gerdr's hooks out?",
    body: "Each file gets back what it held before. gerdr adds no hooks after this, in a window either.", go: "Take them out" }))) return;
  if (what === "decline" && !(await sheetAsk({ title: "Add no hooks?",
    body: "Agent chats then hear their agents only every few seconds. gerdr asks no more, in a window either.", go: "Add none" }))) return;
  await ask("/api/hooks", { what });
});

// The project picked: the one the address names, else the last one picked
// in this browser. The header's chip names it and opens the picker; its Git
// button opens the drawer of its repositories.
const PROJECT_ROUTES = ["p", "f", "pane", "run", "repo", "new", "settings", "home", "review", "doc"];
let projectsRead = null;
const projectsList = () => {
  if (projectsRead && Date.now() - projectsRead.at < 5000) return projectsRead.p;
  const p = get("/api/projects");
  projectsRead = { at: Date.now(), p };
  p.catch(() => { projectsRead = null; });
  return p;
};
function pickedProject() {
  const [kind, p] = here();
  if (PROJECT_ROUTES.includes(kind) && p) {
    try { localStorage.setItem("project", p); } catch {}
    return p;
  }
  try { return localStorage.getItem("project") || ""; } catch { return ""; }
}
const projBtn = document.getElementById("projBtn");
const gitBtn = document.getElementById("gitBtn");
async function projectChip() {
  const p = pickedProject();
  const d = await projectsList().catch(() => null);
  const x = d?.projects.find((x) => x.id === p);
  projBtn.querySelector(".cut").textContent = x?.name || "Projects";
  projBtn.title = x ? `Project: ${x.name}` : "Pick a project";
  gitBtn.hidden = !x;
}
// The picker: every project, the one last used first, and the ways to add one.
async function projectPicker() {
  const d = await projectsList().catch((e) => ({ projects: [], error: e.message }));
  const now = pickedProject();
  const fs = (await features().catch(() => null))?.features || [];
  const line = (x) => {
    const mine = fs.filter((f) => f.project === x.id);
    return [x.running ? "running" : "stopped", mine.length && plural(mine.length, "feature")].filter(Boolean).join(", ");
  };
  sheet.innerHTML = `<form method="dialog"><h3 class="ask">Projects</h3>
    ${d.error ? `<p class="error small">${esc(d.error)}</p>` : d.projects.length ? "" : `<p class="small">No projects yet.</p>`}
    <div class="group picker">${d.projects.map((x) => `<a class="row${x.id === now ? " here" : ""}" href="${href("p", x.id)}"${x.id === now ? ` aria-current="true"` : ""}>
      <span class="two"><span><b>${esc(x.name)}</b></span><span class="quiet small">${esc(line(x))}</span></span><span class="chev">›</span></a>`).join("")}</div>
    <div class="buttons"><a class="new-link" href="#/add">Add a project</a><a class="new-link" href="#/home-new">New project with a home repository</a></div>
    <div class="buttons"><button value="">Close</button></div></form>`;
  sheet.showModal();
  (sheet.querySelector(".row.here") || sheet.querySelector(".row"))?.focus();
}
projBtn.addEventListener("click", projectPicker);
// A link in a sheet (the picker's) goes there and closes it.
document.addEventListener("click", (e) => { if (e.target.closest("#sheet a[href]")) sheet.close(); });

// The Git drawer: the picked project's repositories, each with its branch,
// what to push and pull, and its changes; their pages show diffs and branches.
const drawer = document.getElementById("drawer");
async function gitDrawer() {
  const p = pickedProject();
  if (!p) return projectPicker();
  if (!drawer.open) {
    drawer.innerHTML = `<div class="drawer-head"><h3 id="drawerTitle" class="ask">Git</h3><button type="button" data-drawer-close>Close</button></div><p class="quiet">Loading…</p>`;
    drawer.showModal();
  }
  await gitDraw(p);
}
async function gitDraw(p) {
  let d;
  try { d = await get("/api/project?" + q({ p })); } catch (e) { d = { name: "", repos: [], error: e.message }; }
  if (!drawer.open) return;
  const button = (r, what, label) => `<button data-repo="${what}" data-p="${esc(p)}" data-r="${esc(r.name)}">${label}</button>`;
  const repo = (r) => `<section class="git-repo">
    <a class="row" href="${href("repo", p, r.name)}"><span class="two"><span><b>${esc(r.name)}</b></span>
      <span class="quiet small${r.error ? " t-error" : ""}">${esc(repoState(r))}</span></span><span class="chev">›</span></a>
    ${r.error ? "" : `<div class="buttons">${[r.upstream && button(r, "pull", "Pull"), r.branch && r.remote && button(r, "push", "Push…"),
      button(r, "create", "New branch…")].filter(Boolean).join("")}</div>`}</section>`;
  const html = `<div class="drawer-head"><h3 id="drawerTitle" class="ask">Git${d.name ? `: ${esc(d.name)}` : ""}</h3><button type="button" data-drawer-close>Close</button></div>
    ${d.error ? `<p class="error small">${esc(d.error)}</p>` : ""}
    ${d.repos.map(repo).join("") || (d.error ? "" : `<p class="quiet">No repositories.</p>`)}
    <p class="quiet small">Open a repository for its changes and branches. Commit, stash or discard in a gerdr window.</p>`;
  if (drawer.dataset.html !== html) {
    const focused = document.activeElement?.closest?.("#drawer button[data-repo]");
    const key = focused && `${focused.dataset.r} ${focused.dataset.repo}`;
    drawer.innerHTML = html;
    drawer.dataset.html = html;
    if (key) drawer.querySelector(`button[data-r="${CSS.escape(focused.dataset.r)}"][data-repo="${CSS.escape(focused.dataset.repo)}"]`)?.focus();
  }
}
gitBtn.addEventListener("click", gitDrawer);
drawer.addEventListener("click", (e) => {
  if (e.target.closest("[data-drawer-close], a[href]") || e.target === drawer) drawer.close();
});
drawer.addEventListener("close", () => { drawer.dataset.html = ""; });

// A project's page: its run commands by repository, its features, its
// settings. Its git is in the header's drawer.
async function project(p) {
  const [d, all] = await Promise.all([get("/api/project?" + q({ p })), features()]);
  const mine = all.features.filter((f) => f.project === p);
  const state = [d.running ? "Running" : "Stopped", d.window && "open in a gerdr window"].filter(Boolean).join(" · ");
  const html = `${d.folder ? `<p class="quiet small">${esc(d.folder)}</p>` : ""}<p class="pstatus">${esc(state)}</p>
    ${d.error ? `<p class="error small">${esc(d.error)}</p>` : ""}
    ${runSection(d)}
    ${missingSection(d.missing)}
    <h2>Features <span class="count">${mine.length}</span></h2>
    ${mine.map((f) => card(f, all.now)).join("") || `<p class="quiet">No open features.</p>`}
    <a class="new-link" href="${href("new", p)}">New feature</a>
    <a class="new-link" href="${href("settings", p)}">Project settings</a>`;
  const headMenu = `<details class="menu"><summary aria-label="More">⋯</summary><div class="menu-list">
    <button data-project="rename">Rename…</button><button class="danger" data-project="forget">Forget…</button></div></details>`;
  return { title: d.name, back: "#/", html, headMenu };
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-project]");
  if (!b) return;
  b.closest("details.menu")?.removeAttribute("open");
  const p = here()[1];
  if (b.dataset.project === "rename") {
    const was = titleEl.textContent;
    const name = await sheetAsk({ title: "Rename the project", field: true, value: was, go: "Rename", draft: `rename ${p}` });
    if (name && name !== was) await ask("/api/project-rename", { p, name });
  } else if (await ask("/api/project-forget", { p })) location.hash = "#/";
});

// A team project's repositories not cloned yet, and how the scripts that
// cloned and set up the last ones went.
function missingSection(m) {
  const states = { running: "Cloning…", done: "Cloned and set up", stopped: "Stopped",
    timed_out: "Stopped after 30 minutes" };
  const failedWith = (c) => c.code == null ? "Ended before it finished" : `Failed with exit code ${c.code}`;
  const failed = m.error ? `<p class="error small">Couldn't read its shared file: ${esc(m.error)}</p>` : "";
  const ran = m.cloning.map((c) => `<details class="repo-file" data-id="${esc(`clone ${c.folder}`)}"${repoOpen.has(`clone ${c.folder}`) ? " open" : ""}><summary class="row"><span class="path">${esc(c.folder)}</span>
      <span class="small${c.state === "failed" ? " t-error" : ""}">${esc(states[c.state] || failedWith(c))}</span></summary>
      <div class="term-box short"><pre class="term">${esc(c.log)}</pre></div></details>`).join("");
  const running = m.cloning.some((c) => c.state === "running");
  const repos = m.repos.map((r) => `<div class="row"><span class="two"><span><b>${esc(r.folder)}</b></span>
      <span class="quiet small">${esc(r.url)}${r.setup.length ? ` · then ${esc(r.setup.join("; "))}` : ""}</span></span></div>`).join("");
  return failed + (ran ? `<h2>Cloning <span class="count">${m.cloning.length}</span></h2>${ran}
      <div class="buttons">${running ? `<button data-missing="stop">Stop…</button>` : `<button data-missing="dismiss">Dismiss</button>`}</div>` : "")
    + (m.repos.length ? `<h2>Missing repositories <span class="count">${m.repos.length}</span></h2>
      <p class="quiet small">The project's shared file lists these, but they aren't in its folder yet.</p>
      <div class="group">${repos}</div>
      ${running ? "" : `<div class="buttons"><button class="primary" data-missing="clone">Clone and set up…</button></div>`}` : "");
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-missing]");
  if (!b) return;
  b.disabled = true;
  await ask("/api/missing", { p: here()[1], what: b.dataset.missing });
  b.disabled = false;
});

// What runs of a project: its run commands, each with its console.
const runUp = (c) => c.state === "running" || c.state === "starting";
const runState = (c) => ({ idle: "Not started", starting: "Starting…", running: "Running", stopped: "Stopped",
  ended: `Ended with exit code ${c.code}` })[c.state];
const runButton = (what, label, id = "", cls = "") => `<button class="${cls}" data-run="${what}" data-c="${esc(id)}">${label}</button>`;
function runButtons(c, doing, start = "primary") {
  if (doing) return "";
  return runUp(c) ? runButton("stop", "Stop", c.id) + runButton("restart", "Restart", c.id)
    : runButton("start", "Start", c.id, start);
}
// Start, Restart… and Stop for a lot of commands: the project's or one
// repository's. Restart… asks which, those running ticked.
function runLot(cs, repo = "") {
  const primary = repo ? "" : "primary";
  const up = cs.some(runUp);
  const startable = cs.some((c) => c.on && !runUp(c));
  const r = esc(repo);
  return (up ? `<button data-run-lot="restart" data-r="${r}">Restart…</button>`
    : startable ? `<button class="${primary}" data-run-lot="start" data-r="${r}">Start</button>` : "")
    + (up ? `<button data-run-lot="stop" data-r="${r}">Stop</button>` : "");
}
function runSection(d) {
  const { commands, doing, failed } = d.run;
  const row = (c) => {
    const tone = runUp(c) ? "working" : c.state === "ended" && c.code ? "failed" : "idle";
    return `<div class="row run"><a class="two" href="${href("run", d.id, c.id)}"><span><b>${esc(c.command)}</b></span>
      <span class="quiet small">${esc(runState(c))}</span></a>
      <span class="run-acts">${runButtons(c, doing, "")}<span class="run-dot ${tone}"><span class="sdot${c.state === "starting" ? " blink" : ""}"></span></span></span></div>`;
  };
  // Every repository, so each shows its branch; its commands under it.
  const names = [...new Set([...d.repos.map((r) => r.name), ...commands.map((c) => c.repo)])];
  const repo = (name) => {
    const r = d.repos.find((r) => r.name === name);
    const cs = commands.filter((c) => c.repo === name);
    const lot = doing ? "" : runLot(cs, name);
    return `<div class="group run-repo"><div class="repo-head"><a href="${href("repo", d.id, name)}"><b>${esc(name)}</b></a>
        ${r?.branch ? `<span class="branch" title="Checked out">${esc(r.branch)}</span>` : r?.error ? `<span class="quiet small">${esc(r.error)}</span>` : ""}
        ${lot ? `<span class="run-acts">${lot}</span>` : ""}</div>
      ${cs.map(row).join("") || `<div class="row"><span class="quiet small">No run commands</span></div>`}</div>`;
  };
  const lot = doing ? "" : runLot(commands);
  const buttons = lot + (!doing && d.running ? runButton("stop-project", "Stop project…", "", "danger") : "");
  return `<h2>Run <span class="count">${commands.length}</span></h2>
    ${failed ? `<p class="error small">${esc(failed)}</p>` : ""}
    ${buttons ? `<div class="buttons">${buttons}</div>` : ""}
    ${doing ? `<p class="quiet small">${esc(doing)}</p>` : ""}
    ${names.map(repo).join("")}
    ${commands.length || failed ? "" : `<p class="quiet small">No run commands. Add them in Project settings, under Sandbox.</p>`}`;
}
// Restart…: which of the lot, those running ticked, those stopped not.
function pickSheet({ title, items, go }) {
  sheet.innerHTML = `<form method="dialog"><h3 class="ask">${esc(title)}</h3>
    <div class="picks-list">${items.map((x, i) => `<label class="pick-row"><input type="checkbox" name="pick" value="${i}"${x.checked ? " checked" : ""}>
      <span class="two"><span>${esc(x.label)}</span><span class="quiet small">${esc(x.line)}</span></span></label>`).join("")}</div>
    <div class="buttons"><button value="">Cancel</button><button class="primary" value="ok">${esc(go)}</button></div></form>`;
  sheet.returnValue = "";
  sheet.showModal();
  sheet.querySelector("input")?.focus();
  return new Promise((done) => sheet.addEventListener("close", () => {
    const picked = [...sheet.querySelectorAll("input[name=pick]:checked")].map((e) => items[Number(e.value)]);
    done(sheet.returnValue === "ok" ? picked : null);
  }, { once: true }));
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-run-lot]");
  if (!b || b.disabled) return;
  const p = here()[1];
  const what = b.dataset.runLot;
  const repo = b.dataset.r;
  // The whole project's Start and Stop run its before-start and stop as one.
  if (!repo && what !== "restart") return ask("/api/run", { p, what, c: "" });
  b.disabled = true;
  try {
    const d = await get("/api/project?" + q({ p }));
    const cs = d.run.commands.filter((c) => !repo || c.repo === repo);
    let todo;
    if (what === "restart") {
      const picked = await pickSheet({ title: repo ? `Restart ${repo}'s commands` : "Restart the project's commands",
        go: "Restart", items: cs.map((c) => ({ c, label: c.command, line: `${repo ? "" : `${c.repo}: `}${runState(c)}`, checked: runUp(c) })) });
      if (!picked?.length) return;
      todo = picked.map(({ c }) => [runUp(c) ? "restart" : "start", c]);
    } else {
      todo = cs.filter((c) => what === "stop" ? runUp(c) : c.on && !runUp(c)).map((c) => [what, c]);
    }
    // shortcut: one request a command, a toast each; one request for a lot if that gets noisy.
    for (const [w, c] of todo) if (!(await ask("/api/run", { p, what: w, c: c.id }))) break;
  } catch (err) {
    say([{ text: err.message }], true);
  } finally {
    b.disabled = false;
  }
});
// Plain addresses in a console's output, as links.
const linked = (html) => html.replace(/https?:\/\/(?:(?!&quot;|&#x?27;|&#39;|&lt;|&gt;)[^\s<"'])+/g, (url) => {
  const end = /[.,;:)\]]+$/.exec(url)?.[0] || "";
  const at = url.slice(0, url.length - end.length);
  return `<a href="${at}" target="_blank" rel="noopener noreferrer">${at}</a>${end}`;
});
// A run command's page: its console's last lines, read only.
async function runConsole(p, c) {
  const d = await get("/api/console?" + q({ p, c }));
  const text = d.text === undefined ? "" : linked(readable(new AnsiUp().ansi_to_html(d.text.replace(/\r\n/g, "\n").trimEnd())));
  const html = `${d.gone ? `<p class="quiet">${esc(d.gone)}</p>` : `<div class="term-box"><pre class="term">${text}</pre></div>`}
    ${d.failed ? `<p class="error small">${esc(d.failed)}</p>` : ""}
    <p class="pstatus">${esc(d.doing || runState(d))} <span class="quiet small">· ${esc(d.repo)}</span></p>
    <div class="buttons">${runButtons(d, d.doing)}</div>`;
  return { title: d.command, back: href("p", p), html, follow: true };
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-run]");
  if (!b) return;
  b.disabled = true;
  await ask("/api/run", { p: here()[1], what: b.dataset.run, c: b.dataset.c });
  b.disabled = false;
});

// Where a repository stands, in a line: its branch, what to push and pull,
// its changed files, an operation stopped half-way.
function repoState(r) {
  if (r.error) return r.error;
  return [r.branch ? `on ${r.branch}` : "on no branch", r.op && `${r.op} stopped half-way`,
    r.ahead && `${r.ahead} to push`, r.behind && `${r.behind} to pull`,
    !r.upstream && r.branch && "no upstream", r.changes && plural(r.changes, "changed file")].filter(Boolean).join(" · ");
}
// A repository's page: its main worktree's branch, pull, push, switch to
// another branch or a new one, and its changed files as a read-only diff.
const repoOpen = new Set();
async function repoPage(p, r) {
  const d = await get("/api/repo?" + q({ p, r }));
  const open = d.files.filter((f) => repoOpen.has(`${p}/${r}/${f.path}`));
  const read = await Promise.all(open.map((f) => get("/api/repo?" + q({ p, r, f: f.path }))
    .then((x) => x.files.find((y) => y.path === f.path)).catch(() => null)));
  const hunks = new Map(open.map((f, i) => [f.path, read[i]]));
  const body = (f) => {
    const x = hunks.get(f.path);
    if (!x) return `<p class="quiet small">Reading…</p>`;
    if (x.binary) return `<p class="quiet small">Binary file: not shown</p>`;
    if (x.too_big) return `<p class="quiet small">Too big to show here: ${x.lines} lines</p>`;
    const notes = (x.notes || []).map((n) => `<p class="quiet small">${esc(n)}</p>`).join("");
    return notes + `<table class="diff">` + (x.hunks || []).map((h) => `<tr class="hunk"><td colspan="3">@@ ${esc(h.context)}</td></tr>` +
      h.lines.map((l) => `<tr class="dl ${l.k}"><td class="ln">${l.o ?? ""}</td><td class="ln">${l.n ?? ""}</td>
        <td class="code"><span class="sign">${l.k === "a" ? "+" : l.k === "r" ? "−" : " "}</span>${l.h}</td></tr>`).join("")).join("") + `</table>`;
  };
  const files = d.files.map((f) => `<details class="rfile repo-file" data-id="${esc(`${p}/${r}/${f.path}`)}"${hunks.has(f.path) ? " open" : ""}>
      <summary class="row"><span class="path">${esc(f.orig ? `${f.orig} → ${f.path}` : f.path)}</span>
        <span class="small">${esc(f.code)} <span class="t-success">+${f.added}</span> <span class="t-error">−${f.removed}</span></span></summary>
      ${hunks.has(f.path) ? body(f) : ""}</details>`).join("");
  const button = (what, label, cls = "") => `<button class="${cls}" data-repo="${what}">${label}</button>`;
  const buttons = d.error ? "" : [d.upstream && button("pull", "Pull"), d.branch && d.remote && button("push", "Push…"),
    button("create", "New branch…")].filter(Boolean).join("");
  const branch = (b) => `<div class="row"><span>${esc(b.name)}${b.remote ? ` <span class="quiet small">${esc(d.remote || "remote")}</span>` : ""}</span>
    ${b.here ? `<span class="quiet small">checked out</span>` : `<button data-repo="switch" data-branch="${esc(b.name)}">Switch</button>`}</div>`;
  const html = `<p class="quiet small">${esc(d.folder)}</p><p class="pstatus">${esc(repoState(d))}</p>
    ${buttons ? `<div class="buttons">${buttons}</div>` : ""}
    <h2>Changes <span class="count">${d.files.length}</span></h2>
    ${d.files.length ? `<div class="group review-files">${files}</div>` : `<p class="quiet">No uncommitted changes.</p>`}
    <p class="quiet small">Commit, stash or discard in a gerdr window.</p>
    <h2>Branches <span class="count">${(d.branches || []).length}</span></h2>
    <div class="group">${(d.branches || []).map(branch).join("")}</div>`;
  return { title: r, back: href("p", p), html, keep: true };
}
main.addEventListener("toggle", (e) => {
  const d = e.target;
  if (!d.matches?.("details.repo-file")) return;
  const k = d.dataset.id;
  if (d.open && !repoOpen.has(k)) { repoOpen.add(k); render(false, true); }
  else if (!d.open) repoOpen.delete(k);
}, true);
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-repo]");
  if (!b) return;
  const p = b.dataset.p || here()[1];
  const r = b.dataset.r || here()[2];
  const what = b.dataset.repo;
  let branch = b.dataset.branch || "";
  if (what === "create") {
    branch = await sheetAsk({ title: `New branch in ${r}`, field: true, label: "Branch name", go: "Create and switch", draft: `branch ${p} ${r}` });
    if (!branch) return;
  }
  b.disabled = true;
  let answer = await post("/api/repo", { p, r, what, branch });
  if (answer.asks) {
    const a = answer.asks;
    if (await sheetAsk({ title: a.title, body: a.body, go: a.go })) answer = await post("/api/repo", { p, r, what, branch, confirm: true });
    else answer = null;
  }
  b.disabled = false;
  if (!answer) return;
  if (answer.error) { say([{ text: answer.error }], true); if (drawer.open) gitDraw(p); return render(false, true); }
  say(answer.said || []);
  render(false, true);
  if (drawer.open) gitDraw(p);
  // Its commands still run what was checked out before.
  const up = answer.restart || [];
  if (up.length && await sheetAsk({ title: `Restart ${r}'s run commands?`,
    body: `${up.map((c) => c.command).join(", ")} still ${up.length === 1 ? "runs" : "run"} what was there before.`, go: "Restart" }))
    for (const c of up) await ask("/api/run", { p, what: "restart", c: c.id });
});

// Add a project: the folder at `at` (the home folder, if none), picked from
// the folders in it, or typed.
async function addForm(at) {
  const d = await get("/api/folders?" + q({ d: at || "" }));
  const row = (path, name, hint) => `<a class="row" href="${href("add", path)}"><span>${esc(name)}</span><span class="quiet small">${esc(hint)} <span class="chev">›</span></span></a>`;
  const html = `<form id="addf" class="form card">
      <label>Folder<input name="folder" autocomplete="off" autocapitalize="off" spellcheck="false" value="${esc(d.shown)}"></label>
      <label>Name <span class="quiet">(optional)</span><input name="name" autocomplete="off" placeholder="${esc(d.name)}"></label>
      <div class="buttons"><button class="primary">Add project</button><button type="button" data-look>Show folders</button></div>
    </form>
    <form id="clonef" class="form card">
      <label>Clone a repository into ${esc(d.shown)}<input name="url" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="git@github.com:owner/repo.git, or owner/repo"></label>
      <label>Name <span class="quiet">(optional)</span><input name="name" autocomplete="off"></label>
      <input type="hidden" name="into" value="${esc(d.path)}">
      <div class="buttons"><button class="primary">Clone</button></div>
    </form>
    <h2>Folders in ${esc(d.shown)}</h2>
    <div class="group">${d.up ? row(d.up, "‹ Up", "") : ""}${d.folders.map((f) => row(f.path, f.name, f.repo ? "repository" : "")).join("")}</div>
    ${d.folders.length ? "" : `<p class="quiet">No folders in it.</p>`}`;
  return { title: "Add a project", back: "#/", html };
}
async function look(form) {
  const folder = form.elements.folder.value.trim();
  try {
    const d = await get("/api/folders?" + q({ d: folder }));
    location.hash = href("add", d.path);
  } catch (err) { say([{ text: err.message }], true); }
}
async function addProject(form) {
  const button = form.querySelector("button.primary");
  const clone = form.id === "clonef", was = button.textContent;
  button.disabled = true;
  if (clone) button.textContent = "Cloning…";
  const a = clone
    ? await post("/api/project-clone", { url: form.elements.url.value, into: form.elements.into.value, name: form.elements.name.value })
    : await post("/api/project-add", { folder: form.elements.folder.value, name: form.elements.name.value });
  button.disabled = false;
  button.textContent = was;
  if (a.error) return say([{ text: a.error }], true);
  say(a.said || []);
  location.hash = href("p", a.id);
}
document.addEventListener("click", (e) => {
  const b = e.target.closest?.("#addf [data-look]");
  if (b) look(b.form);
});
// Enter in the folder field shows its folders: only Add project adds it.
document.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || !e.target.matches?.("#addf input[name=folder]")) return;
  e.preventDefault();
  look(e.target.form);
});

// A new project with its home repository: the flow daemon looks at the
// folder first, and nothing is written until Start on the next page.
function homeNewForm() {
  const html = `<form id="homenf" class="form card">
      <label>Name<input name="name" autocomplete="off"></label>
      <label>Folder <span class="quiet">(optional)</span><input name="folder" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="~/name-ai-setup"></label>
      <label>Repositories <span class="quiet">(a line each: an address or owner/repo to clone, or a name for a new one)</span>
        <textarea name="repos" rows="4" autocapitalize="off" spellcheck="false"></textarea></label>
      <div class="buttons"><button class="primary">Look</button></div>
    </form>
    <p class="quiet small">The home is a git repository holding the project's repositories, its shared settings (.gerdr/project.toml) and an AGENTS.md. You review all of it next.</p>`;
  return { title: "New project", back: "#/", html };
}
async function homeLook(form) {
  const button = form.querySelector("button.primary");
  button.disabled = true;
  const e = form.elements;
  const a = await post("/api/home-look", { name: e.name.value, folder: e.folder.value, repos: e.repos.value });
  button.disabled = false;
  if (a.error) return say([{ text: a.error }], true);
  location.hash = href("home", a.id);
}

// Where a new project's home setup stands: its review to change and
// start, its steps, a failure to go on from, the files to copy once done.
async function homePage(id) {
  const d = await get("/api/home?" + q({ p: id }));
  const title = `${d.name}: home`;
  const back = d.project ? href("p", id) : "#/";
  const dismiss = `<button data-home="dismiss">Dismiss</button>`;
  if (d.state === "idle") return { title, back, html: `<p class="quiet">Nothing is being set up.</p>` };
  if (d.state === "looking") return { title, back, html: `<p class="pstatus">Looking at the folder…</p>` };
  if (d.state === "look_failed") return { title, back, html: `<p class="error">${esc(d.why)}</p>
    <div class="buttons"><a class="new-link" href="#/home-new">Back</a>${dismiss}</div>` };
  if (d.state === "review") {
    const r = d.review;
    const entries = r.entries.map((x, i) => `<label><input type="checkbox" name="commit" data-i="${i}"${x.commit ? " checked" : ""}${x.repo ? " disabled" : ""}>
      ${esc(x.name + (x.dir ? "/" : ""))}${x.repo ? ` <span class="quiet small">holds a repository, never committed</span>` : ""}</label>`).join("");
    const owners = r.owners.map((o, i) => `<option value="${i}"${i === r.owner ? " selected" : ""}>${esc(o)}</option>`).join("");
    const html = `<form id="homef" class="form card">
      <p class="small">The home goes in ${esc(r.folder)}. Nothing is written until you start.</p>
      ${r.notes.map((n) => `<p class="quiet small">${esc(n)}</p>`).join("")}
      <div class="caption">Repositories</div>
      ${r.repos.map((x) => `<p class="small">${esc(x)}</p>`).join("") || `<p class="quiet small">None yet</p>`}
      <label>.gerdr/project.toml<textarea name="toml" rows="12" class="mono" spellcheck="false">${esc(r.toml)}</textarea></label>
      <label>AGENTS.md<textarea name="agents" rows="12" spellcheck="false">${esc(r.agents)}</textarea></label>
      ${entries ? `<div class="checks"><div class="caption">Also in the folder</div><p class="quiet small">Ticked ones are committed. Git ignores the others.</p>${entries}</div>` : ""}
      ${r.left_out.length ? `<div class="caption">Left out, not committed</div>${r.left_out.map((x) => `<p class="quiet small">${esc(x)}</p>`).join("")}` : ""}
      <div class="caption">Commit</div>
      <label>Author<input name="author_name" autocomplete="off" value="${esc(r.author.name)}" placeholder="Your name"></label>
      <label>Email<input name="author_email" autocomplete="off" autocapitalize="off" value="${esc(r.author.email)}" placeholder="you@example.com"></label>
      <div class="checks"><label><input type="checkbox" name="github"${r.github ? " checked" : ""}>Private GitHub repository for the home</label></div>
      ${owners ? `<label>GitHub owner<select name="owner">${owners}</select></label>` : `<p class="quiet small">gerdr couldn't reach GitHub: the home stays on this machine.</p>`}
      <label>GitHub name<input name="github_name" autocomplete="off" autocapitalize="off" value="${esc(r.github_name)}"></label>
      <div class="buttons"><button class="primary">Start</button>${dismiss}</div></form>`;
    return { title, back, html };
  }
  const failedAt = d.state === "failed" ? d.steps.findIndex((x) => !x.done) : -1;
  const steps = `<div class="group">${d.steps.map((x, i) => `<div class="row"><span>${esc(x.text)}</span>
    <span class="small ${x.done ? "t-success" : i === failedAt ? "t-error" : "quiet"}">${x.done ? "✓ done" : i === failedAt ? "failed" : "…"}</span></div>`).join("")}</div>`;
  let html = `<p class="quiet small">${esc(d.folder)}</p>` + steps;
  if (d.state === "working") html += `<p class="pstatus">Setting up…</p>`;
  if (d.state === "failed") {
    html += `<p class="error small">${esc(d.why)}</p>
      ${d.wants_url ? `<form id="homeurl" class="form"><label>Or make the repository yourself, and paste its address<input name="url" autocomplete="off" autocapitalize="off" spellcheck="false"></label></form>` : ""}
      <div class="buttons"><button class="primary" data-home="continue">Go on</button>${dismiss}</div>`;
  }
  if (d.state === "done") {
    html += `<p class="pstatus t-success">The home repository is set up.</p>`;
    html += d.offer.length ? `<div class="form"><div class="checks"><div class="caption">Copy into the fresh clones?</div>
        <p class="quiet small">Your other checkouts of these repositories have files git doesn't track.</p>
        ${d.offer.map((f, i) => `<label><input type="checkbox" name="copy" data-i="${i}"${f.ticked ? " checked" : ""}><span>${esc(f.to)}<br><span class="quiet small">from ${esc(f.from)}</span></span></label>`).join("")}</div></div>
        <div class="buttons"><button class="primary" data-home="copy">Copy</button><button data-home="skip">Skip</button></div>`
      : `<div class="buttons"><button class="primary" data-home="finish">Open the project</button></div>`;
  }
  return { title, back, html };
}
async function homeStart(form) {
  const button = form.querySelector("button.primary");
  button.disabled = true;
  const e = form.elements;
  const commit = [...form.querySelectorAll("input[name=commit]")].map((c) => c.checked);
  await ask("/api/home-start", { p: here()[1], toml: e.toml.value, agents: e.agents.value, commit,
    author_name: e.author_name.value, author_email: e.author_email.value, github: e.github.checked,
    owner: Number(e.owner?.value || 0), github_name: e.github_name.value });
  button.disabled = false;
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-home]");
  if (!b) return;
  e.preventDefault();
  const p = here()[1], what = b.dataset.home;
  if (what === "dismiss" && !(await sheetAsk({ title: "Dismiss this setup?", body: "What it already made stays on disk.", go: "Dismiss" }))) return;
  b.disabled = true;
  const body = { p, what: what === "skip" ? "copy" : what };
  if (what === "continue") body.url = document.querySelector("#homeurl input")?.value || "";
  if (what === "copy") body.ticked = [...main.querySelectorAll("input[name=copy]")].map((c) => c.checked);
  const a = await post("/api/home", body);
  b.disabled = false;
  if (a.error) return say([{ text: a.error }], true);
  if (what === "finish") { say([{ text: `${titleEl.textContent.replace(/: home$/, "")} is set up`, level: "success" }]); location.hash = href("p", p); return; }
  if (what === "dismiss") { location.hash = "#/"; return; }
  render(false, true);
});

// The features, read once for the list and the sidebar alike.
let featuresRead = null;
function features() {
  if (featuresRead && Date.now() - featuresRead.at < 500) return featuresRead.p;
  const p = get("/api/features");
  featuresRead = { at: Date.now(), p };
  p.catch(() => { featuresRead = null; });
  return p;
}

// Wide, the sidebar: the features as the desktop's sidebar shows them, the
// one open lit. Drawn again only when it changes, its focus kept.
const side = document.getElementById("side");
const wideQ = matchMedia("(min-width: 900px)");
const wide = () => wideQ.matches;
async function sideRender() {
  if (!wide()) return;
  const d = await features().catch(() => null);
  if (!d) return;
  const [kind, p, s] = here();
  const at = ["f", "pane"].includes(kind) && s ? `${p}/${s}` : "";
  const html = `<a class="brand" href="#/"><img src="/icon.svg" alt="">gerdr</a>` + featureCards(d, at);
  if (side.dataset.html === html) return;
  const focused = document.activeElement?.closest?.("#side [data-key]")?.dataset.key;
  side.innerHTML = html;
  side.dataset.html = html;
  if (focused) side.querySelector(`[data-key="${CSS.escape(focused)}"]`)?.focus();
}
wideQ.addEventListener("change", () => { side.dataset.html = ""; sideRender(); render(false, true); });
let sideTimer = null;
function sideLoop() {
  clearTimeout(sideTimer);
  sideRender();
  sideTimer = setTimeout(sideLoop, live ? SLOW : 5000);
}

// The server's event stream: an event when the flow changes, read again
// then, a moment after the last of a burst. While it is down, pages poll.
const SLOW = 30000;
let live = false;
let events = null;
let eventTimer = null;
function listen() {
  if (!window.EventSource || events) return;
  events = new EventSource("/api/events");
  events.onopen = () => { live = true; };
  events.onmessage = () => {
    live = true;
    clearTimeout(eventTimer);
    eventTimer = setTimeout(() => {
      featuresRead = null;
      projectsRead = null;
      sideLoop();
      if (drawer.open) gitDraw(pickedProject());
      // An agent's pane is read every 2 s anyway: from herdr, not the flow.
      if (here()[0] !== "pane") render(false);
    }, 150);
  };
  // What the flow said with no window there to say it.
  // shortcut: a page polling, or opened after, misses it; keep it in the feature's history if that bites.
  events.addEventListener("said", (e) => say([JSON.parse(e.data)]));
  // It tries again by itself; till then, pages poll.
  events.onerror = () => { live = false; };
}
function unlisten() {
  events?.close();
  events = null;
  live = false;
}

// A project's agents in workspaces of no feature, one group per workspace:
// workspaces with an agent waiting first, and in each, those waiting first,
// then those done and unseen, then those at work.
const RANK = { "waiting for you": 0, "done": 1, "working": 2 };
function workspaceAgents(w) {
  const rank = (a) => RANK[a.status] ?? 3;
  const byWs = new Map();
  for (const a of w.agents) {
    const k = a.workspace ?? "";
    byWs.set(k, [...(byWs.get(k) || []), a]);
  }
  const groups = [...byWs].map(([ws, agents]) => [ws, agents.sort((a, b) => rank(a) - rank(b))])
    .sort(([, a], [, b]) => rank(a[0]) - rank(b[0]));
  return `<h2>Agents in ${esc(w.projectName)} <span class="count">${w.agents.length}</span></h2>` +
    groups.map(([ws, agents]) => `<h3>${esc(ws || "No workspace")} <span class="count">${agents.length}</span></h3><div class="group">` +
      agents.map((a) => `<a class="row" href="${href("agent", w.project, a.pane)}">
        <span class="two"><span>${esc(a.name)}</span>${a.title ? `<span class="quiet small">${esc(a.title)}</span>` : ""}</span>${chip(a, a.status)}</a>`).join("") +
      `</div>`).join("");
}

// The feature tab's rail: numbered nodes joined as the desktop joins them,
// the arch back to Build, and each stage's short line and agent.
const NODE_W = 82;
function rail(f, p, s) {
  const r = f.offer?.rail || {
    nodes: f.stages.map((s, i) => ({ label: s.label, line: "", mark: marks(f)[i] })),
    back: null,
  };
  const n = r.nodes;
  const mark = (i) => n[i]?.mark;
  const ran = (i) => ["ran", "paused"].includes(mark(i));
  const back = r.back;
  const joins = n.slice(1).map((_, i) => {
    // A stage with work sent back to it was passed all the same.
    const done = ["done", "stale"].includes(mark(i)) || !["later", undefined].includes(mark(i + 1));
    const once = (back && i >= back.to) || ran(i) || (ran(i + 1) && !(back && i + 1 === back.to));
    const cls = !done ? "" : once ? "once" : "done";
    const left = 12 + i * NODE_W + NODE_W / 2 + 18;
    return `<span class="join ${cls}" style="left:${left}px;width:${NODE_W - 36}px"></span>`;
  }).join("");
  const pulse = n.findIndex((x) => x.mark === "fixing") >= 0
    ? n.findIndex((x) => x.mark === "fixing") : n.findIndex((x) => x.mark === "current");
  const arch = back
    ? `<span class="back${[back.to, back.from].some((i) => mark(i) === "waiting") && mark(back.to) !== "fixing" ? " held" : ""}"
        style="left:${12 + back.to * NODE_W + NODE_W / 2}px;width:${(back.from - back.to) * NODE_W}px"></span>` : "";
  const nodes = n.map((x, i) => {
    const disc = ["done", "stale", "ran"].includes(x.mark) ? "✓" : i + 1;
    const sel = i === f.page.stage ? " selected" : "";
    return `<a class="node ${esc(x.mark)}${i === pulse ? " pulse" : ""}${sel}" title="${esc(x.word || x.mark)}"
        href="${href("f", p, s, String(i))}">
      <div class="disc">${disc}</div>
      <div class="label">${esc(x.label)}</div>
      ${x.line ? `<div class="nline">${esc(x.line)}</div>` : ""}
      ${x.agent ? `<div class="agent">${esc(x.agent)}</div>` : ""}
    </a>`;
  }).join("");
  return `<div class="rail-wrap"><div class="rail">${joins}${arch}${nodes}</div></div>`;
}

const HISTORY_SHOWN = 50;
// A feature's history, folded: its last event in sight, the rest behind it.
function history(list, now) {
  if (!list.length) return `<h2>History</h2><p class="quiet small">Nothing yet.</p>`;
  const item = (e) => `<li><time>${ago(e.at, now)}</time>${esc(e.what)}</li>`;
  // The latest: hundreds would be drawn again at every read.
  const earlier = list.length - HISTORY_SHOWN;
  return `<details class="fold history-fold"><summary><h2>History <span class="count">${list.length}</span></h2>
      <div class="last small"><span class="quiet">${ago(list[0].at, now)}</span> · ${esc(list[0].what)}</div></summary>
    <ul class="history">${list.slice(0, HISTORY_SHOWN).map(item).join("")}</ul>
    ${earlier > 0 ? `<p class="quiet small">${earlier} earlier not shown here</p>` : ""}</details>`;
}

const stripAnsi = (t) => String(t ?? "").replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "");
const toned = (l) => l ? `<span class="t-${esc(l.tone)}">${esc(l.text)}</span>` : "";
// A dot's state, in words, for those who don't see its colour.
const DOT_WORD = { blocked: "waiting", done: "done", failed: "failed", working: "working", idle: "idle" };
const dotOf = (d) => d
  ? `<span class="sdot d-${esc(d)}${d === "working" ? " blink" : ""}" role="img" aria-label="${esc(DOT_WORD[d] || d)}"></span>` : "";
// A list of things to do, ticked as they are done; those at work blink.
const ticks = (items, running = []) => `<ul class="ticks">${items.map(([done, text], i) =>
  `<li class="${done ? "done" : ""}${running.includes(i) ? " at" : ""}">
    <span class="tick${running.includes(i) ? " blink" : ""}">${done ? "✓" : ""}</span><span>${esc(text)}</span></li>`).join("")}</ul>`;
const meter = (done, total, cls = "") => total
  ? `<div class="meter ${cls}"><span style="width:${Math.round(100 * done / total)}%"></span></div>` : "";

// A button of gerdr's page, pressed by what it does. One whose desk opens
// a field asks for its text first; a quick one (picks, marks, one gerdr
// confirms itself) presses without a confirm here. A pair's chosen one
// (Pass, Fail) shows in its tone. None while another machine writes it.
let writable = true;
// One that is off with a reason (Mark passed) looks off but presses at
// once, as on the desktop: gerdr says what is left.
const btn = (b, cls = "") => {
  if (!writable) return "";
  const dots = b.asks && !b.label.endsWith("…") ? "…" : "";
  const asks = b.asks ? ` data-asks="${esc(b.asks)}" data-value="${esc(b.value || "")}"` : "";
  const held = b.off && b.why;
  const more = [b.primary && "primary", b.tone, (b.quick || held) && "quiet-press", held && "held", cls].filter(Boolean).join(" ");
  const state = held ? ` title="${esc(b.why)}" aria-disabled="true"` : b.off ? " disabled" : "";
  return `<button class="${esc(more)}" data-press="${esc(b.id)}"${asks}${state}>${esc(b.label)}${dots}</button>`;
};
const row = (bs, cls = "") => writable && bs?.length ? `<div class="buttons">${bs.map((b) => btn(b, cls)).join("")}</div>` : "";

// A doc as gerdr renders it. One waiting for review takes line comments
// (`d.review`): each shows under the innermost block its last line is in
// (`c.under`, a list's item rather than the list), with its buttons; a press
// on a block (or a code line, or a selection across blocks) comments on its
// lines. The words are gerdr's (`review.words`).
const spanOf = (el) => {
  if (el.dataset.line) return [+el.dataset.line, +el.dataset.line];
  const m = /^(\d+):\d+-(\d+):/.exec(el.dataset.sourcepos || "");
  return m ? [+m[1], +m[2]] : null;
};
function docArticle(d, cls = "doc") {
  if (!d.html) return `<p class="error small">${esc(d.error || "")}</p>`;
  const r = d.review;
  if (!r) return `<article class="${cls}">${d.html}</article>`;
  const t = document.createElement("template");
  t.innerHTML = d.html;
  const blocks = [...t.content.children].filter((b) => spanOf(b));
  const w = r.words;
  // The last box put under each block: the next goes after it.
  const after = new Map();
  let top = null;
  for (const c of r.comments) {
    const lines = c.first == null ? "on the file" : c.first === c.last ? `line ${c.first}` : `lines ${c.first}–${c.last}`;
    const box = document.createElement("div");
    box.className = "line-comment";
    box.innerHTML = `<div class="where">${esc(lines)}${c.quote ? ` · ${esc(c.quote)}` : ""}</div>
      <div>${esc(c.text)}</div>
      <div class="buttons"><button data-comment-edit="${c.at}">${esc(w.edit)}…</button><button data-comment-delete="${c.at}">${esc(w.delete)}</button></div>`;
    box.dataset.was = c.text;
    // The innermost block the page has; else the last top one that starts
    // at or before its last line.
    const at = (c.under || []).map((p) => t.content.querySelector(`[data-sourcepos="${CSS.escape(p)}"]`)).find(Boolean)
      || (c.last == null ? null : blocks.filter((b) => spanOf(b)[0] <= c.last).pop());
    if (!at) {
      if (top) top.after(box); else t.content.prepend(box);
      top = box;
      continue;
    }
    if (after.has(at)) after.get(at).after(box);
    // In an item, under its own words: before a list nested in it.
    else if (at.matches("li")) {
      const nested = [...at.children].find((e) => e.matches("ul, ol, pre, blockquote, table"));
      if (nested) nested.before(box); else at.append(box);
    } else at.after(box);
    after.set(at, box);
  }
  const wrap = document.createElement("div");
  wrap.append(t.content);
  return `<article class="${cls} takes" data-doc="${esc(d.name)}" data-add="${esc(w.add)}" data-field="${esc(w.field)}" data-delete-ask="${esc(w.deleteAsk)}" data-delete="${esc(w.delete)}">${wrap.innerHTML}</article>`;
}

// A section of a stage's page, as the desktop has it, in words.
function section(x, f, p, s) {
  switch (x.kind) {
    case "agent": {
      // The pane of this card's own agent, while herdr has it.
      const a = x.pane && f.agents.find((a) => a.pane === x.pane);
      const head = `<div class="top">${dotOf(x.dot)}<span class="name">${esc(x.name || "Agent")}</span>
        ${a ? `<span class="chev">›</span>` : ""}</div>
        <div class="meta">${esc(x.status)}</div>
        ${x.why ? `<div class="meta">${esc(x.why)}</div>` : ""}
        ${x.tail?.length ? `<pre class="tail">${esc(stripAnsi(x.tail.slice(-4).join("\n")))}</pre>` : ""}`;
      const cls = `card agent${x.waits ? " tone-waits" : x.dot === "working" ? " tone-working" : ""}`;
      const top = a ? `<a class="open" href="${href("pane", p, s, a.pane)}">${head}</a>`
        : x.answer ? `<a class="open" href="${href("doc", p, s, x.answer)}">${head}</a>` : head;
      // The agent its next start runs on is lit; its model, after them.
      const picks = (x.picks || []).map((b) => btn({ ...b, primary: false }, `pick${b.primary ? " lit" : ""}`));
      if (x.model) picks.push(btn(x.model, "pick"));
      if (x.effort) picks.push(btn(x.effort, "pick"));
      return `<div class="${cls}">${top}${row(x.buttons)}${writable && picks.length ? `<div class="buttons picks">${picks.join("")}</div>` : ""}</div>`;
    }
    case "file":
      return `<div class="fileline small"><b>${esc(x.name)}</b> · ${toned(x.state)}</div>${row(x.buttons)}`;
    case "doc":
      return `<details class="fold doc-fold" open><summary><h2>${esc(x.name)}</h2></summary>
        ${docArticle(x, "doc card")}</details>`;
    case "lines":
      return `<h3>${esc(x.label)}</h3><ul class="lines">${x.lines.map((l) => `<li>${toned(l)}</li>`).join("")}</ul>${row(x.buttons)}`;
    case "heading":
      return `<h3>${esc(x.text)}</h3>`;
    case "milestones":
    {
      // The count, bar and state show; the milestones fold, as they're long.
      const head = `<div class="top"><span class="name">${esc(x.label)}</span>
          <span class="count">${x.done} of ${x.total}</span></div>
        ${meter(x.done, x.total, x.done === x.total ? "full" : "")}
        ${x.state ? `<div class="meta">${toned(x.state)}</div>` : ""}`;
      return (x.items.length
        ? `<details class="card milestones"><summary>${head}</summary>${ticks(x.items, x.running)}</details>`
        : `<div class="card milestones">${head}</div>`) + row(x.buttons);
    }
    case "round": {
      const asked = x.asked.length ? `<h3>${esc(x.askedCaption)}</h3><ul class="lines">${x.asked.map((a) =>
        `<li><b>${esc(a.id)}</b> ${esc(a.title)}${a.now ? ` · ${toned(a.now)}` : ""}
          ${a.note ? `<div class="quiet small">${esc(a.note)}</div>` : ""}</li>`).join("")}</ul>` : "";
      const made = x.fixes.filter(([d]) => d).length;
      const fixes = x.fixes.length ? `<h3>Fixes <span class="count">${made} of ${x.fixes.length}</span></h3>
        ${meter(made, x.fixes.length)}${ticks(x.fixes, x.running)}` : "";
      const changed = x.changed.length ? `<h3>Changed</h3><ul class="lines quiet">${x.changed.map((c) => `<li>${esc(c)}</li>`).join("")}</ul>` : "";
      return `<details class="card round"><summary>
          <div class="top">${dotOf(x.dot)}<span class="name">${esc(x.label)}</span>${toned(x.state)}</div>
          ${x.meta ? `<div class="meta">${esc(x.meta)}</div>` : ""}</summary>${asked}${fixes}${changed}</details>${row(x.buttons)}`;
    }
    case "finding": {
      const lead = x.dot ? dotOf(x.dot) : x.tag ? `<span class="sev ${esc(x.tag)}">${esc(x.tag)}</span>` : "";
      // An issue of one line, its title cut to the desktop's width: the
      // phone's lines wrap, so the line is the title.
      const [only] = x.steps?.length === 1 && !x.steps[0][0] ? x.steps : [];
      const whole = only && x.title.endsWith("…") && only[1].startsWith(x.title.slice(0, -1).trimEnd());
      const title = whole ? only[1] : x.title;
      // A criterion's steps in full: its Given, When and Then.
      const steps = !whole && x.steps?.length && `<dl class="steps">${x.steps.map(([w, t]) =>
        `<div>${w ? `<dt>${esc(w)}</dt>` : ""}<dd>${esc(t)}</dd></div>`).join("")}</dl>`;
      // A file's place by its name on the card, its path unfolded.
      const path = x.place?.includes("/") ? x.place : "";
      // A suggestion's evidence, each quote as code of its file from its line.
      const dt = x.detail || {};
      const cites = (dt.evidence || []).map((ev) => `<div class="evidence"><div class="where">${esc(ev.at)}${ev.found === false ? " · not found in the code" : ""}</div>
        <pre><code>${ev.html}</code></pre></div>`).join("");
      // Its body's "Cited:" lines are what the evidence shows in full.
      const body = cites ? x.body.split("\n").filter((l) => !l.startsWith("Cited: ")).join("\n") : x.body;
      const more = [
        path && `<p class="quiet small">${esc(path)}</p>`,
        steps,
        dt.planQuote && `<blockquote class="small">${esc(dt.planQuote)}</blockquote>`,
        body && `<p>${esc(body)}</p>`,
        cites,
        x.fix && `<p>${esc(x.fix)}</p>`,
        x.note && `<p class="quiet">${esc(x.note)}</p>`,
        x.comment && `<p><b>Your comment:</b> ${esc(x.comment)}</p>`,
        x.preview?.length && `<pre class="tail">${esc(stripAnsi(x.preview.join("\n")))}</pre>`,
        // Its screenshots, as files of the feature's folder.
        x.shots?.length && `<div class="shots">${x.shots.map((f) => {
          const src = `/api/image?${q({ p, s, f })}`;
          return `<a href="${esc(src)}" target="_blank" rel="noopener"><img src="${esc(src)}" alt="Screenshot" loading="lazy"></a>`;
        }).join("")}</div>`,
      ].filter(Boolean).join("");
      const round = dt.round ? `round ${dt.round}` : "";
      const meta = [path ? path.split("/").pop() : x.place, x.state, round, x.clock].filter(Boolean).map(esc).join(" · ");
      const head = `<div class="top">${lead}<span class="name">${esc(title)}</span>${x.made ? `<span class="t-ready small">made</span>` : ""}</div>
        ${meta ? `<div class="meta">${meta}</div>` : ""}`;
      // A comment's buttons edit what it says: it starts from that.
      const said = (x.commentButtons || []).map((b) => ({ ...b, value: b.value || x.comment }));
      const acts = row(x.buttons) + row(said);
      // Folded as this browser left it (by its id), else open while undecided.
      const cls = `card finding${x.faded ? " faded" : ""}${x.stripe ? ` stripe-${esc(x.stripe)}` : ""}`;
      const open = x.id && x.id in cardFolds ? cardFolds[x.id] : !x.collapsed && !!x.detail;
      return more
        ? `<div class="${cls}"><details class="in"${x.id ? ` data-id="${esc(x.id)}" data-card-fold` : ""}${open ? " open" : ""}><summary>${head}</summary>${more}</details>${acts}</div>`
        : `<div class="${cls}">${head}${acts}</div>`;
    }
    case "review": {
      // As the desktop's: a pill per severity, what is left of it (all
      // decided: ✓), and a bar of what was wanted, then what was refused.
      const pills = (x.counts || []).map(([word, , open]) =>
        `<span class="pill ${esc(word)}${open ? "" : " faded"}">${open ? `${open} ${esc(word)}` : `${esc(word)} ✓`}</span>`).join("");
      const pct = (n) => x.total ? Math.round(100 * Math.min(n, x.total) / x.total) : 0;
      const bar = x.total ? `<div class="meter"><span class="wanted" style="width:${pct(x.decided - x.refused)}%"></span><span class="refused" style="width:${pct(x.refused)}%"></span></div>` : "";
      return `<div class="card"><div class="top"><span class="name">${esc(x.label)}</span></div>
        ${pills ? `<div class="pills">${pills}</div>` : ""}${bar}<div class="meta">${esc(x.words)}</div>
        ${x.notes.map((l) => `<div class="small">${toned(l)}</div>`).join("")}</div>`;
    }
    case "ship": {
      const c = x.card;
      const head = c
        ? `<div class="top">${dotOf(c.dot)}<span class="name">${esc(x.head)}</span>${toned(c.state)}</div>
           ${c.meta ? `<div class="meta">${esc(c.meta)}</div>` : ""}
           ${[c.base, c.ci].filter(Boolean).map((l) => `<div class="small">${toned(l)}</div>`).join("")}`
        : `<h3>${esc(x.head)}</h3>`;
      // A tick box presses as its row does on the desktop; a step's Undo
      // sits at its end.
      const box = (st) => st.id && writable
        ? `<button class="tick box quiet-press" data-press="${esc(st.id)}" role="checkbox" aria-checked="${!!st.ticked}" aria-label="${esc(st.label)}">${st.ticked ? "✓" : ""}</button>`
        : `<span class="tick${st.done ? "" : " box"}">${st.done || st.ticked ? "✓" : ""}</span>`;
      const steps = x.steps.length ? `<ul class="ticks">${x.steps.map((st) =>
        `<li class="${st.done ? "done" : ""}${st.off ? " off" : ""}">${box(st)}
          <span>${esc(st.label)}${st.detail ? `<div class="small">${toned(st.detail)}</div>` : ""}${st.button ? row([st.button]) : ""}</span></li>`).join("")}</ul>` : "";
      // Its way: Pull request, Merge only or Nothing, the one taken lit.
      const routes = x.routes?.length && writable
        ? `<div class="buttons picks">${x.routes.map((b) => btn({ ...b, primary: false }, `pick${b.primary ? " lit" : ""}`)).join("")}</div>` : "";
      const note = x.note ? `<div class="meta">${esc(x.note)}</div>` : "";
      return c ? `<div class="card">${head}${note}${routes}${steps}${row(x.buttons)}</div>` : head + note + routes + steps + row(x.buttons);
    }
    case "recap": {
      const figs = x.figures.length ? `<div class="figures">${x.figures.map(([v, c]) =>
        `<div><b>${esc(v)}</b><span>${esc(c)}</span></div>`).join("")}</div>` : "";
      return `<div class="card recap">${figs}
        ${x.summary.map((t) => `<p>${esc(t)}</p>`).join("")}
        ${x.summaryNote ? `<div class="meta">${esc(x.summaryNote)}</div>` : ""}
        ${x.stages.length ? `<ul class="lines">${x.stages.map(([n, t]) => `<li><b>${esc(n)}</b> · ${esc(t)}</li>`).join("")}</ul>` : ""}
        ${x.lines.map((l) => `<div class="small">${toned(l)}</div>`).join("")}</div>`;
    }
    default: return "";
  }
}

// How this browser left each review card, open or folded, by its id.
let cardFolds = {};
try { cardFolds = JSON.parse(localStorage.getItem("cardFolds") || "{}"); } catch {}
document.addEventListener("toggle", (e) => {
  const d = e.target;
  if (!d.matches?.("details[data-card-fold]")) return;
  cardFolds[d.dataset.id] = d.open;
  try { localStorage.setItem("cardFolds", JSON.stringify(cardFolds)); } catch {}
}, true);

const fold = (label, n, inner) =>
  `<details class="fold"><summary><h3>${esc(label)} <span class="count">${n}</span></h3></summary>${inner}</details>`;
// What settled findings are, by their lit button: Passed, Done, else Decided.
const SETTLED = { Pass: "Passed", Done: "Done" };
const settledWord = (xs) => [...new Set(xs.map((x) =>
  SETTLED[x.buttons?.find((b) => b.tone === "passed")?.label] || "Decided"))]
  .map((w, i) => i ? w.toLowerCase() : w).join(" or ");

// The stage's rare buttons, in a ⋯ menu in the page head.
// Its worktrees' Remove (Abandon while it is open) and Restore are the
// web's own: the desktop has them on a key and a toast.
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-removal]");
  if (!b) return;
  b.closest("details.menu")?.removeAttribute("open");
  const [, p, s] = here();
  await ask(`/api/${b.dataset.removal}`, { p, s });
});
const stageMenu = (f, p) => `<details class="menu"><summary aria-label="More">⋯</summary>
    <div class="menu-list">${f.offer.elsewhere ? "" : (f.offer.menu || []).map((b) => btn(b)).join("")}
      ${f.offer.elsewhere || !f.removal.restore ? "" : `<button data-removal="restore">Restore worktrees</button>`}
      ${f.offer.elsewhere || !f.removal.remove ? "" : `<button class="danger" data-removal="remove">${esc(f.removal.remove)}…</button>`}
      <a href="${href("settings", p)}">Project settings</a></div></details>`;

// A stage's page: what it is for, how it stands (its rare buttons are in
// the head, see `stageMenu`), its sections as the desktop's page has them,
// each with its buttons, and its latest files: the fix plan and evidence
// folded open there, the others to open.
function stagePage(f, p, s) {
  const pg = f.page;
  writable = !f.offer.elsewhere;
  const at = f.card ? f.card.big : f.stages.findIndex((x) => x.now);
  const where = pg.own || at < 0 ? ""
    : `<div class="quiet small">The feature is at <a href="${href("f", p, s, String(at))}">${esc(atStage(f))}</a></div>`;
  let html = `<div class="page-head"><h2>${esc(pg.label)}</h2>${where}
    ${pg.about ? `<div class="quiet small">${esc(pg.about)}</div>` : ""}
    ${pg.status ? `<div class="pstatus">${toned(pg.status)}</div>` : ""}</div>`;
  // The stage's agents first, as they're what's at work.
  const agents = pg.sections.filter((x) => x.kind === "agent");
  for (const x of agents) html += section(x, f, p, s);
  // Adding an issue goes under the criteria it joins.
  const rest = pg.sections.filter((x) => x.kind !== "agent");
  const last = rest.map((x) => !!x.steps).lastIndexOf(true);
  const adds = (b) => last >= 0 && b.id === "AddComment";
  html += actions({ ...f.offer, buttons: (f.offer.buttons || []).filter((b) => !adds(b)) });
  if (pg.review_code) html += `<div class="buttons"><a class="button primary" href="${href("review", p, s)}">Review code</a></div>`;
  // Settled findings fold under the open ones, earlier fix rounds under
  // the latest: what is still to do stays in sight.
  let settled = [], rounds = [], addHere = false;
  const flush = () => {
    if (settled.length) html += fold(settledWord(settled), settled.length, settled.map((x) => section(x, f, p, s)).join(""));
    // Named for what they are: "Fix round 17" folds under Earlier fix rounds.
    const kind = rounds[0]?.label.replace(/\s*\d+$/, "").toLowerCase();
    if (rounds.length) html += fold(`Earlier ${kind}s`, rounds.length, rounds.map((x) => section(x, f, p, s)).join(""));
    if (addHere) html += row((f.offer.buttons || []).filter(adds));
    settled = []; rounds = []; addHere = false;
  };
  // A heading is a lines section with no lines: one over nothing is left
  // out. Over fix rounds, "History" says what they are: the feature's own
  // History is further down.
  const heading = (x) => x?.kind === "lines" && !x.lines.length && !x.buttons?.length;
  const bare = (i) => heading(rest[i]) && (!rest[i + 1] || ["lines", "heading"].includes(rest[i + 1].kind));
  rest.forEach((x, i) => {
    if (bare(i)) return;
    if (heading(x) && x.label === "History" && rest[i + 1]?.kind === "round") html += `<h3>Fix rounds</h3>`;
    else if (x.kind === "finding" && x.faded) settled.push(x);
    else if (x.kind === "round" && rest[i - 1]?.kind === "round") rounds.push(x);
    else html += section(x, f, p, s);
    if (i === last) addHere = true;
    if (rest[i + 1]?.kind !== x.kind) flush();
  });
  // The sandbox's pages here, as links on this machine's addresses, and its
  // failed step's log; its terminals and windows are the desktop's.
  const sb = pg.sandbox;
  if (sb && (sb.pages.length || sb.log)) {
    html += `<div class="buttons">${sb.pages.map((x) =>
      `<a class="button" href="${esc(x.url)}" target="_blank" rel="noopener">${esc(x.name)}</a>`).join("")}${sb.log
      ? `<a class="button" href="${href("doc", p, s, sb.logName)}">Show log</a>` : ""}</div>`;
    if (sb.pages.length) html += `<p class="quiet small">Pages are on this machine's addresses: from another device, put each port on your tailnet with <code>tailscale serve</code>. Terminals and app windows open on the desktop.</p>`;
  }
  // Latest files, one list: those read here unfold in place, the others
  // open on their own page.
  if (pg.files?.length) {
    html += `<h2>Latest files</h2><div class="group">` + pg.files.map((d) => d.html || d.error
      ? `<details class="file-row"${d.open ? " open" : ""}><summary class="row"><span>${esc(d.name)}</span><span class="mark"></span></summary>
          ${docArticle(d)}</details>`
      : `<a class="row" href="${href("doc", p, s, d.name)}"><span>${esc(d.name)}</span><span class="chev">›</span></a>`).join("") + `</div>`;
  }
  return html;
}

// A feature being made: its start's steps as gerdr shows them, and Stop,
// or Retry and Discard once a step failed. Read again, it becomes the
// feature's own page once it is made.
const STEP = { done: ["done", "✓", "done"], running: ["at", "●", "running"], failed: ["failed", "✗", "failed"], todo: ["todo", "·", "to do"] };
let startingAt = "";
function startingPage(f) {
  const st = f.starting;
  startingAt = location.hash;
  writable = true;
  const steps = st.steps.map((x) => {
    const [cls, mark, word] = STEP[x.mark] || STEP.todo;
    return `<li class="${cls}"><span class="tick${x.mark === "running" ? " blink" : ""}" role="img" aria-label="${word}">${mark}</span><span>${esc(x.text)}</span></li>`;
  }).join("");
  let html = `<div class="meta quiet small">${esc(f.projectName)}</div>
    <div class="page-head"><h2>Starting</h2><div class="quiet small">${esc(st.sub)}</div></div>
    <ul class="ticks">${steps}</ul>`;
  if (st.state) html += `<p class="${st.failed ? "error" : "quiet"} small">${esc(st.state)}</p>`;
  // Quick: Stop and Discard are asked by gerdr's own confirm, put here.
  html += row(st.acts.map((a) => ({ id: a, label: a, primary: a === "Retry" || a === "Continue", quick: true })));
  return { title: st.title, back: "#/", html };
}

async function feature(p, s, stage) {
  let f;
  try {
    f = await get(`/api/feature?${q(stage === undefined ? { p, s } : { p, s, stage })}`);
  } catch (e) {
    // Its start was stopped or discarded: no feature is left to show.
    if (startingAt === location.hash && e.message !== "offline") {
      startingAt = "";
      location.hash = "#/";
    }
    throw e;
  }
  if (f.starting) return startingPage(f);
  startingAt = "";
  // The rail, the waits box and the page say where it stands.
  let html = `<div class="meta quiet small">${esc(f.projectName)}</div>`;
  html += rail(f, p, s);
  html += waitsLink(f, p, s);
  html += stagePage(f, p, s);
  // Agents the stage page has no card for: the page's own show there.
  const onPage = new Set(f.page.sections.filter((x) => x.kind === "agent").map((x) => x.pane));
  const others = f.agents.filter((a) => !onPage.has(a.pane));
  if (others.length) {
    html += `<h2>${onPage.size ? "Other agents" : "Agents"} <span class="count">${others.length}</span></h2><div class="group">` +
      others.map((a) => `<a class="row" href="${href("pane", p, s, a.pane)}">
        <span>${esc(a.label)}</span>${chip(a, a.status)}</a>`).join("") + `</div>`;
  } else if (!f.agents.length && (!onPage.size || f.agentsError)) {
    html += `<h2>Agents</h2><p class="quiet small">${esc(f.agentsError || "No agent running for it here.")}</p>`;
  }
  html += history(f.history, f.now);
  return { title: f.title, back: stage === undefined ? "#/" : href("f", p, s), headMenu: stageMenu(f, p), html };
}

function actions(offer) {
  if (offer.error) return `<p class="quiet small">Actions need gerdr: ${esc(offer.error)}</p>`;
  if (offer.elsewhere) return `<p class="quiet small">${esc(offer.elsewhere)} writes it: act there.</p>`;
  let html = row(offer.buttons);
  const back = offer.sendBack;
  if (back) {
    // The line comments made on the desk go with what is typed here.
    const lines = back.comments || [];
    const said = lines.length ? `<div class="small quiet">${lines.length} line comment${lines.length > 1 ? "s" : ""} go${lines.length > 1 ? "" : "es"} with it:</div>
      <ul class="lines small">${lines.map((c) => `<li>${c.line ? `<b>line ${c.line}</b> <span class="quiet">${esc(c.quote)}</span><br>` : ""}${esc(c.text)}</li>`).join("")}</ul>` : "";
    html += `<details class="sendback"${lines.length ? " open" : ""}><summary>Send ${esc(back.name || "it")} back with a comment</summary>
      ${back.error ? `<p class="error small">${esc(back.error)}</p>` : said}
      <textarea id="backText" rows="1" aria-label="What should change" placeholder="What should change"></textarea>
      <button data-sendback data-lines="${lines.length}">Send back</button></details>`;
  }
  return html;
}

// A new feature: its project, title, the repositories it changes when the
// project has several, the base each starts from, linked projects' repositories,
// the agent its Discover runs on and what it is for; or the tracker issue it
// starts from. gerdr makes it and starts Discover; its page opens at once,
// showing the start's steps until it is made.
let lastProject = "";
try { lastProject = localStorage.getItem("newProject") || ""; } catch {}
// The issue picked to start from, by project: its title and text are read.
let newIssue = null;
// The projects the form offers, as the server read them.
let newOffer = [];
async function newForm(p) {
  const d = await get("/api/new");
  const ok = d.projects.filter((x) => !x.error);
  const pick = (ok.find((x) => x.id === p) || ok.find((x) => x.id === lastProject) || ok[0])?.id;
  let html = d.error ? `<p class="error small">Starting a feature needs gerdr's flow: ${esc(d.error)}</p>` : "";
  if (!ok.length) {
    html += `<p class="quiet">No project can take a feature: each needs a workspace with a folder.</p>`;
    return { title: "New feature", back: p ? href("p", p) : "#/", html };
  }
  newIssue = null;
  newOffer = ok;
  const opts = d.projects.map((x) => `<option value="${esc(x.id)}"${x.id === pick ? " selected" : ""}${x.error ? " disabled" : ""}>
    ${esc(x.name)}${x.error ? ` (${esc(x.error)})` : ""}</option>`).join("");
  const parts = ok.map((x) => {
    const repos = x.multi && x.repos.length ? `<div class="checks"><div class="caption">Repositories it changes</div>
      ${x.repos.map((r) => `<label><input type="checkbox" name="repo" value="${esc(r)}">${esc(r)}</label>`).join("")}</div>` : "";
    // Where each starts from, as the dialog's base column: picked from its branches.
    const bases = Object.entries(x.bases || {}).map(([r, b]) => {
      const branches = b.branches.includes(b.base) ? b.branches : [b.base, ...b.branches];
      return `<label>${esc(r)}<select name="base" data-repo="${esc(r)}" data-found="${esc(b.base)}">${branches.map((n) =>
        `<option${n === b.base ? " selected" : ""}>${esc(n)}</option>`).join("")}</select></label>`;
    }).join("");
    const base = bases ? `<details class="checks"><summary class="caption">Starts from</summary>${bases}</details>` : "";
    // Other projects' repositories it changes too, as the dialog links them.
    const others = ok.filter((o) => o.id !== x.id && o.repos?.length);
    const links = others.length ? `<details class="checks"><summary class="caption">Also changes, in linked projects</summary>
      ${others.map((o) => o.repos.map((r) => `<label><input type="checkbox" name="link" data-project="${esc(o.id)}" value="${esc(r)}">${esc(o.name)} · ${esc(r)}</label>`).join("")).join("")}</details>` : "";
    const agents = x.agents?.agents || [];
    const agent = agents.length
      ? `<label>Discover runs on<select name="agent">${agents.map((a) =>
          `<option${a === x.agents.default ? " selected" : ""}>${esc(a)}</option>`).join("")}</select></label>`
      : `<p class="quiet small">${d.error ? "" : "No agent gerdr can start Discover on is installed."}</p>`;
    return `<div class="for" data-for="${esc(x.id)}"${x.id === pick ? "" : " hidden"}>${repos}${base}${links}${agent}</div>`;
  }).join("");
  html += `<form id="newf" class="form card">
    <label>Project<select name="project">${opts}</select></label>
    <div class="issue-pick"><button type="button" data-issues>Start from an issue…</button>
      <button type="button" data-pulls>Review pull requests…</button><div id="issues"></div></div>
    <label>Title<input name="title" autocomplete="off" enterkeyhint="next" placeholder="Bulk edit"></label>
    ${parts}
    <label>What it is for <span class="quiet">(optional)</span>
      <textarea name="idea" rows="1" placeholder="Discover's agent starts from this"></textarea></label>
    <div class="buttons"><button class="primary" data-start ${d.error ? "disabled" : ""}>Start feature</button></div>
  </form>`;
  return { title: "New feature", back: p ? href("p", p) : "#/", html };
}

// A project's settings, on the desktop panel's pages: the sections, and a
// repository's own. `path` is the page in the address; none is the first.
// With no project named, the one there is, else those to pick from.
let settingsRead = null;
async function settings(p, path) {
  if (!p) {
    const { projects: all, error } = await get("/api/settings");
    if (all.length !== 1) {
      const links = all.map((x) => `<a class="card" href="${href("settings", x.id)}"><span class="name">${esc(x.name)}</span></a>`);
      return { title: "Project settings", back: "#/", html: error ? `<p class="error">${esc(error)}</p>`
        : links.join("") || `<p class="quiet">No projects.</p>` };
    }
    p = all[0].id;
  }
  const d = settingsRead = await get("/api/settings?" + q({ p }));
  const to = (path) => href("settings", d.id, ...path);
  // A section named before dashes, as old links have it: "shared file".
  if (path[0]) path = [path[0].replace(/ /g, "-"), ...path.slice(1)];
  const is = (path) => d.pages.findIndex((x) => x.path.join("/") === path.join("/"));
  // A repository's page that went is at its section.
  const at = Math.max(0, is(path) < 0 ? is(path.slice(0, 1)) : is(path));
  const page = d.pages[at];
  const nav = d.pages.map((x, i) => `<a class="${x.path.length > 1 ? "under" : x.path[0] === page.path[0] ? "over" : ""}" href="${to(x.path)}"${i === at ? ` aria-current="page"` : ""}>${
    esc(x.title)}${x.tag ? ` <span class="quiet small">${esc(x.tag)}</span>` : ""}</a>`).join("")
    + `<button type="button" class="compare" data-compare>Compare with the shared file</button>`;
  const why = [d.error, page.error].filter(Boolean).map((x) => `<p class="error small">${esc(x)}</p>`).join("");
  return { title: `${d.name}: ${page.path.length > 1 ? page.title : "settings"}`,
    back: page.path.length > 1 ? to(page.path.slice(0, 1)) : href("p", d.id),
    html: `<div class="set"><nav aria-label="Settings pages">${nav}</nav><section>
      <h2>${esc(page.title)}</h2>${why}${page.note ? `<p class="quiet small">${esc(page.note)}</p>` : ""}
      ${settingRows(page.rows, at, to) || `<p class="quiet small">Nothing to set.</p>`}</section></div>` };
}

// A settings page's rows. Each button says the setting it is of, by its
// place in what was read, and how it sets it: `menu`, `edit`, or the place
// of a choice.
function settingRows(rows, at, to) {
  const button = (key, how, cls, inner, more = "") =>
    `<button class="${cls}" data-setting="${at}.${key}" data-how="${how}"${more}>${inner}</button>`;
  const quiet = (x) => x.quiet ? ` class="quiet"` : "";
  const picks = (x, key) => button(key, "menu", "pick", `<span${quiet(x)}>${esc(x.value)}</span>`,
    ` aria-label="${esc(`${x.ask}: ${x.value}`)}"`);
  const more = (r, key) => button(key, "menu", "more", "⋯", ` aria-label="${esc(`More for ${r.ask}`)}"`);
  const choices = (r, key) => `<div class="seg" role="group" aria-label="${esc(r.ask)}">${r.choices.map((c, k) =>
    button(key, k, "", esc(c), ` aria-pressed="${k === r.on}"`)).join("")}</div>`;
  // How it stands beside the shared file.
  const mark = (r) => r.mark ? ` <span class="mark${["never shared", "same as shared", "safe to share"].includes(r.mark) ? "" : " differs"}">${esc(r.mark)}</span>` : "";
  const label = (r) => `<div class="label">${esc(r.label)}${mark(r)}</div>`;
  // What its menu has past picking it: to put it back, or the shared file's.
  const shares = (r) => r.mark && r.menu.some((m) => m.note);
  return rows.map((r, i) => {
    switch (r.kind) {
      case "stage": return `<div class="stop"><h3>${esc(r.label)}</h3><div class="parts">${r.parts.map((x, k) =>
        `<div><div class="caption">${esc(x.name)}</div>${picks(x, `${i}.${k}`)}</div>`).join("")}</div></div>`;
      case "heading": return `<h3 class="sub">${esc(r.label)}</h3>`;
      case "note": return `<p class="quiet small">${esc(r.label)}</p>`;
      case "repo": return `<a class="row" href="${to(r.path)}"><span class="two"><span>${esc(r.label)}</span>
        <span class="quiet small">${esc(r.value)}</span></span>${mark(r)}<span class="chev">›</span></a>`;
      case "head": return `<div class="head"><div><h3>${esc(r.label)}${mark(r)}</h3>
        ${r.value ? `<div class="quiet small">${esc(r.value)}</div>` : ""}</div>${
        button(i, "menu", "add", "Add", ` aria-label="${esc(`Add: ${r.ask}`)}"`)}</div>`;
      case "line": return `<div class="line">${button(i, "edit", "text", `${r.label ? `<b>${esc(r.label)}</b> ` : ""}${esc(r.value)}`)}${more(r, i)}</div>`;
      case "choice": return `<div class="one">${label(r)}${choices(r, i)}${shares(r) ? more(r, i) : ""}
        ${r.value ? `<div class="quiet small">${esc(r.value)}</div>` : ""}</div>`;
      default: return `<div class="one">${label(r)}${r.menu[0]?.edit
        ? button(i, "edit", "field", `<span${quiet(r)}>${esc(r.value)}</span>`, ` aria-label="${esc(`${r.ask}: ${r.value}`)}"`) + (r.menu.length > 1 ? more(r, i) : "")
        : picks(r, i)}</div>`;
    }
  }).join("");
}

// The menu of a setting's row: what was picked, by its place, or null.
function settingMenu(r) {
  const offers = r.menu.map((m, i) => m.note ? `<p class="caption">${esc(m.label)}</p>`
    : `<button value="${i}">${esc(m.label)}</button>`).join("");
  sheet.innerHTML = `<form method="dialog"><h3 class="ask">${esc(r.ask)}</h3>
    <div class="offers">${offers}</div><div class="buttons"><button value="">Cancel</button></div></form>`;
  sheet.returnValue = "";
  sheet.showModal();
  return new Promise((done) => sheet.addEventListener("close", () =>
    done(sheet.returnValue === "" ? null : Number(sheet.returnValue)), { once: true }));
}

// Compare: the shared file against what porting all that differs makes of
// it, only read.
document.addEventListener("click", (e) => {
  if (!e.target.closest("button[data-compare]") || !settingsRead) return;
  const c = settingsRead.compare;
  const sign = (l) => l[0] === "+" ? "a" : l[0] === "-" ? "r" : "";
  const body = c.error ? `<p class="error">${esc(c.error)}</p>`
    : !c.lines.some((l) => !l.startsWith("  ")) ? `<p class="quiet">Your project is as its shared file says.</p>`
    : `<table class="diff">${c.lines.map((l) => `<tr class="${sign(l)}"><td class="code"><span class="sign">${
      esc(l[0])}</span>${esc(l.slice(2))}</td></tr>`).join("")}</table>`;
  sheet.innerHTML = `<form method="dialog"><h3 class="ask">${esc(c.title)}</h3>${body}
    <div class="buttons"><button value="">Close</button></div></form>`;
  sheet.showModal();
});

// A setting's button was pressed: one of its choices, its field, or its
// menu, then what was picked there. With a field and nothing else, its menu
// is the field.
// The sheet works on the settings as they showed: `base` is their stamp, and
// gerdr refuses a change made on others.
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-setting]");
  if (!b || !settingsRead) return;
  const d = settingsRead;
  const { setting, how } = b.dataset;
  const [tab, at, part] = setting.split(".").map(Number);
  const row = d.pages[tab].rows[at];
  const r = part === undefined ? row : row.parts[part];
  let body = { p: d.id, base: d.stamp, item: r.item };
  let m = {};
  if (r.choices?.[how] !== undefined) {
    // The one picked already stays.
    if (Number(how) === r.on) return;
    body.choice = [Number(how), r.choices[how]];
  } else {
    const field = r.menu.findIndex((x) => x.edit);
    const i = field >= 0 && (how === "edit" || r.menu.length === 1) ? field : await settingMenu(r);
    if (i === null) return;
    m = r.menu[i];
    body.pick = [i, m.label];
  }
  let draft = null;
  if (m.edit) {
    draft = `${d.id} ${JSON.stringify(m.edit)} ${m.text}`;
    const title = m.label === "Add…" || m.label === "Edit…" ? r.ask : m.label;
    // Several lines stay so; one line takes none.
    const text = await sheetAsk({ title, field: true, value: m.text, hint: m.hint, go: "Save", keep: m.text.includes("\n"), draft });
    if (text === null || (!text && !m.text)) return;
    body = { p: d.id, base: d.stamp, item: m.edit, text };
  }
  const path = "/api/settings";
  let a = await post(path, body);
  if (a.asks) {
    if (!(await sheetAsk({ title: a.asks.title, body: a.asks.body, go: a.asks.go }))) return;
    a = await post(path, { ...body, confirm: true });
  }
  if (a.error) {
    // What was typed is there again the next time.
    if (draft !== null && body.text) drafts.set(draft, body.text);
    say([{ text: a.error }], true);
  } else say(a.said || []);
  await render(false, true);
  const again = main.querySelector(`[data-setting="${setting}"][data-how="${how}"]`);
  // One of several ticked: its menu again.
  if (a.again) again?.click();
  // The page was drawn anew: the keys go on from where they were.
  else if (!document.activeElement || document.activeElement === document.body) again?.focus({ preventScroll: true });
});

// The issues assigned to you a feature of the picked project can start from,
// read now; a tap picks one, and its title and text take the form's place.
let issuesRead = [];
async function issuesShow(form) {
  const box = form.querySelector("#issues");
  const p = form.elements.project.value;
  box.innerHTML = `<p class="quiet small">Reading the issues…</p>`;
  let d;
  try { d = await get(`/api/issues?${q({ p })}`); } catch (e) { box.innerHTML = `<p class="error small">${esc(e.message)}</p>`; return; }
  issuesRead = d.issues;
  const errors = d.errors.length ? `<p class="error small">${d.errors.map(esc).join("<br>")}</p>` : "";
  box.innerHTML = errors + (d.issues.length ? `<div class="group">${d.issues.map((x, i) =>
    `<button type="button" class="row" data-issue="${i}"><span><b>${esc(x.key)}</b> ${esc(x.title)}</span><span class="quiet small">${esc(x.state)}</span></button>`).join("")}</div>`
    : `<p class="quiet small">No open issue is assigned to you here.</p>`);
}
// A pull request review, as the desktop's review dialog starts one: the open
// pull requests of the project's repositories, one per repository, the AI
// review's agent and a title (empty: after the first).
async function pullsShow(form) {
  const box = form.querySelector("#issues");
  const p = form.elements.project.value;
  const x = newOffer.find((o) => o.id === p);
  box.innerHTML = `<p class="quiet small">Reading the pull requests…</p>`;
  let d;
  try { d = await get(`/api/pulls?${q({ p })}`); } catch (e) { box.innerHTML = `<p class="error small">${esc(e.message)}</p>`; return; }
  const repos = d.repos.map((r) => `<div class="checks"><div class="caption">${esc(r.repo)}</div>
    ${r.error ? `<p class="error small">${esc(r.error)}</p>` : ""}
    ${r.pulls.map((pr) => `<label><input type="radio" name="pull-${esc(r.repo)}" data-repo="${esc(r.repo)}" data-head="${esc(pr.head_ref)}" value="${pr.number}"${pr.failed.length ? " disabled" : ""}>
      #${pr.number} ${esc(pr.title)} <span class="quiet small">${esc(pr.author)}${pr.draft ? " · draft" : ""}${pr.failed.length ? ` · checks failed: ${esc(pr.failed.join(", "))}` : ""}</span></label>`).join("")
      || `<p class="quiet small">No open pull request.</p>`}</div>`).join("");
  const reviewers = x?.agents?.reviewers?.agents || [];
  const reviewer = reviewers.length ? `<label>AI review runs on<select name="reviewer">${reviewers.map((a) =>
    `<option${a === x.agents.reviewers.default ? " selected" : ""}>${esc(a)}</option>`).join("")}</select></label>` : "";
  box.innerHTML = `${d.error ? `<p class="error small">${esc(d.error)}</p>` : ""}${repos}${reviewer}
    <label>Title <span class="quiet">(optional)</span><input name="reviewTitle" autocomplete="off"></label>
    <div class="buttons"><button type="button" class="primary" data-review>Start review</button><button type="button" data-issue-drop>Cancel</button></div>`;
}
async function startReview(form, button) {
  const p = form.elements.project.value;
  const picks = [...form.querySelectorAll("#issues input[type=radio]:checked")]
    .map((x) => ({ repo: x.dataset.repo, number: Number(x.value), head_ref: x.dataset.head }));
  if (!picks.length) return say([{ text: "Pick a pull request to review" }], true);
  button.disabled = true;
  const a = await post("/api/review", { p, picks, title: form.elements.reviewTitle?.value || "", reviewer: form.elements.reviewer?.value || null });
  button.disabled = false;
  if (a.error) return say([{ text: a.error }], true);
  say(a.said || []);
  // Made off the thread: it shows in the list once its worktrees are.
  location.hash = "#/";
}
function issuePicked(form, issue) {
  newIssue = issue;
  const box = form.querySelector("#issues");
  box.innerHTML = issue ? `<p class="small">From <b>${esc(issue.key)}</b> ${esc(issue.title)}: it is read, taken and its text goes to Discover.
    <button type="button" class="quiet-chip" data-issue-drop>Not from an issue</button></p>` : "";
  form.elements.title.closest("label").hidden = !!issue;
  form.elements.idea.closest("label").hidden = !!issue;
}
document.addEventListener("click", (e) => {
  const form = e.target.closest?.("#newf");
  if (!form) return;
  const b = e.target.closest("button");
  if (b?.dataset.issues !== undefined) issuesShow(form);
  else if (b?.dataset.pulls !== undefined) pullsShow(form);
  else if (b?.dataset.review !== undefined) startReview(form, b);
  else if (b?.dataset.issue !== undefined) issuePicked(form, issuesRead[Number(b.dataset.issue)]);
  else if (b?.dataset.issueDrop !== undefined) issuePicked(form, null);
});

async function startFeature(form) {
  const f = form.elements;
  const p = f.project.value;
  const part = form.querySelector(`.for[data-for="${CSS.escape(p)}"]`);
  const issue = newIssue;
  const title = f.title.value.trim();
  if (!title && !issue) return say([{ text: "Give it a title" }], true);
  const boxes = [...(part?.querySelectorAll("input[name=repo]") || [])];
  const repos = boxes.filter((b) => b.checked).map((b) => b.value);
  if (boxes.length && !repos.length) return say([{ text: "Pick a repository it changes" }], true);
  // Only a base picked goes: the rest start where they would.
  const bases = Object.fromEntries([...(part?.querySelectorAll("select[name=base]") || [])]
    .filter((x) => x.value !== x.dataset.found).map((x) => [x.dataset.repo, x.value]));
  const links = {};
  for (const x of part?.querySelectorAll("input[name=link]:checked") || []) (links[x.dataset.project] ||= []).push(x.value);
  const agent = part?.querySelector("select[name=agent]")?.value || null;
  const button = form.querySelector("button[data-start]");
  button.disabled = true;
  button.textContent = "Creating…";
  const a = await post("/api/new", { p, title, repos, bases, links, idea: f.idea.value, agent, issue });
  button.disabled = false;
  button.textContent = "Start feature";
  if (a.error) return say([{ text: a.error }], true);
  try { localStorage.setItem("newProject", p); } catch {}
  lastProject = p;
  say(a.said || []);
  form.reset();
  issuePicked(form, null);
  location.hash = href("f", p, a.slug);
}

// Enter in a one-line field of the new feature form goes to the next
// field, as its key says: only Start feature starts it.
document.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || !e.target.matches?.("#newf input:not([type=checkbox])")) return;
  e.preventDefault();
  const all = [...e.target.form.elements].filter((x) => !x.disabled && x.offsetParent !== null && x.type !== "checkbox");
  all[all.indexOf(e.target) + 1]?.focus();
});

document.addEventListener("change", (e) => {
  if (e.target.name !== "project" || e.target.form?.id !== "newf") return;
  e.target.form.querySelectorAll(".for").forEach((x) => { x.hidden = x.dataset.for !== e.target.value; });
  // An issue is of a project: another's isn't offered.
  issuePicked(e.target.form, null);
});

async function doc(p, s, name) {
  const d = await get(`/api/doc?${q({ p, s, f: name })}`);
  // One waiting for review has its own actions, as its desktop tab has.
  const w = d.review?.words;
  writable = true;
  const acts = w ? `<div class="buttons doc-acts" data-doc="${esc(name)}">
      <button class="primary" data-docact="approve">${esc(w.approve)}</button>
      <button data-docact="back">${esc(w.sendBack)}…</button>
      <button data-docact="file">${esc(w.file)}…</button>
      ${d.review.own ? `<button data-docact="clear" data-ask="${esc(w.clearAsk)}">${esc(w.clear)}…</button>` : ""}</div>` : "";
  const down = d.reviewError ? `<p class="error small">${esc(d.reviewError)}</p>` : "";
  return { title: name, back: href("f", p, s), html: down + acts + docArticle({ ...d, name }), keep: true };
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest?.("button[data-docact]");
  if (!b) return;
  const [, p, s] = here();
  const f = b.closest("[data-doc]").dataset.doc;
  const d = await get(`/api/doc?${q({ p, s, f })}`);
  const w = d.review?.words;
  if (!w) { say([{ text: d.reviewError || `${f} doesn't wait for your review now` }], true); return render(false, true); }
  b.disabled = true;
  try {
    switch (b.dataset.docact) {
      case "approve": await ask("/api/doc-approve", { p, s, f }); break;
      case "back": {
        const text = await sheetAsk({ title: w.sendBackField, field: true, go: w.sendBack, draft: `${location.hash} back` });
        if (text !== null && text !== undefined) await ask("/api/send-back", { p, s, text });
        break;
      }
      case "file": {
        const text = await sheetAsk({ title: w.field, field: true, go: w.file, draft: `${location.hash} file` });
        if (text) await docComment({ f, op: "file", text });
        break;
      }
      case "clear":
        if (await sheetAsk({ title: b.dataset.ask, go: w.clear })) await docComment({ f, op: "clear" });
        break;
    }
  } finally { b.disabled = false; }
});

// A feature's Code review: its files, each ticked viewed or not, as gerdr's
// diff has them (`/api/diff`, read by the flow daemon), "N of M files
// viewed"; a file unfolded shows its diff, unchanged runs folded, with the
// comments and findings at their lines. A press on a line (or a selection
// across lines) comments on it. The buttons are the desktop review's:
// Approve (refused as there, by the same gate), Plan and Make fixes, where
// the fixes go, Add comment, Clear review.
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
const reviewOpen = new Set();
const unfolded = new Set();
// The words of the review's buttons and asks, as gerdr sent them.
let reviewWords = {};
const FOLD_RUN = 8, FOLD_KEEP = 3;
async function codeReview(p, s) {
  const d = await get(`/api/diff?${q({ p, s })}`);
  writable = true;
  // The files unfolded have their hunks read too.
  const open = d.repos.flatMap((r) => r.files.filter((f) => reviewOpen.has(f.key)).map((f) => [r.name, f.path]));
  const read = await Promise.all(open.map(([repo, file]) =>
    get(`/api/diff?${q({ p, s, repo, file })}`).then((x) => x.repos.find((r) => r.name === repo)?.files.find((f) => f.path === file)).catch(() => null)));
  const hunks = new Map(open.map(([repo, file], i) => [`${repo}/${file}`, read[i]]));
  const w = reviewWords = d.words, c = d.counts;
  const comment = (x, extra = "") => `<div class="line-comment" data-was="${esc(x.text)}">
      ${extra}<div>${esc(x.text)}</div>
      <div class="buttons"><button data-rc-edit="${x.at}">${esc(w.edit)}…</button><button data-rc-delete="${x.at}">${esc(w.delete)}</button></div></div>`;
  const finding = (x) => `<div class="line-comment finding sev-${esc(x.severity)}">
      <div class="where"><b>${esc(x.who)}</b> ${x.yours ? esc(x.id) : `${esc(x.severity)} · ${esc(x.state)} · ${esc(x.id)}`}</div>
      <div>${esc(x.text)}</div>${x.note ? `<div class="quiet small">Your comment: ${esc(x.note)}</div>` : ""}</div>`;
  const where = (x) => x.first == null ? "" : `<div class="where">${x.first === x.last ? `line ${x.first}` : `lines ${x.first}–${x.last}`}${x.quote ? ` · ${esc(x.quote)}` : ""}</div>`;
  const body = (repo, f) => {
    const x = hunks.get(`${repo}/${f.path}`);
    if (!x) return `<p class="quiet small">Reading…</p>`;
    const at = (h, l) => (y) => y.on && y.on.hunk === h && y.on.line === l;
    let html = `<div class="buttons"><button data-rc-file>${esc(w.file)}…</button></div>`;
    // On the file, or on lines no longer in its diff.
    for (const y of x.comments.filter((y) => !y.on)) html += comment(y, y.lines ? `<div class="where">on lines no longer in the diff${y.quote ? ` · ${esc(y.quote)}` : ""}</div>` : `<div class="where">on the file</div>`);
    // Findings on no line of it are listed apart, on top (`off_diff`).
    if (x.binary) return html + `<p class="quiet small">Binary file: not shown</p>`;
    if (x.too_big) return html + `<p class="quiet small">Too big to show here: ${x.lines} lines</p>`;
    html += `<table class="diff">`;
    x.hunks.forEach((h, hi) => {
      html += `<tr class="hunk"><td colspan="3">@@ ${esc(h.context)}</td></tr>`;
      // A long run of unchanged lines folds, but where something is said.
      const said = (li) => x.comments.some(at(hi, li)) || x.findings.some(at(hi, li));
      const hidden = new Set();
      for (let i = 0; i < h.lines.length;) {
        let j = i;
        while (j < h.lines.length && h.lines[j].k === "c" && !said(j)) j++;
        const id = `${repo}/${f.path}|${hi}|${i}`;
        if (j - i >= FOLD_RUN && !unfolded.has(id)) for (let k = i + FOLD_KEEP; k < j - FOLD_KEEP; k++) hidden.add(k);
        i = j > i ? j : i + 1;
      }
      h.lines.forEach((l, li) => {
        if (hidden.has(li)) {
          if (!hidden.has(li - 1)) {
            let n = 0;
            while (hidden.has(li + n)) n++;
            html += `<tr class="fold-row"><td colspan="3"><button data-unfold="${esc(`${repo}/${f.path}|${hi}|${li - FOLD_KEEP}`)}">⋯ ${n} unchanged line${n === 1 ? "" : "s"}</button></td></tr>`;
          }
          return;
        }
        const sign = l.k === "a" ? "+" : l.k === "r" ? "−" : " ";
        html += `<tr class="dl ${l.k}" data-k="${l.k}" data-number="${l.number}" data-t="${esc(l.t)}">
          <td class="ln">${l.o ?? ""}</td><td class="ln">${l.n ?? ""}</td><td class="code"><span class="sign">${sign}</span>${l.h}</td></tr>`;
        const here = x.comments.filter(at(hi, li)).map((y) => comment(y, where(y)))
          .concat(x.findings.filter(at(hi, li)).map(finding));
        if (here.length) html += `<tr class="said"><td colspan="3">${here.join("")}</td></tr>`;
      });
    });
    return html + `</table>`;
  };
  const tick = (f) => {
    const t = f.tick === "yes" ? " checked" : "";
    const why = f.note ? ` title="${esc(f.note)}"` : "";
    return `<input type="checkbox" class="viewed" data-key="${esc(f.key)}" data-blob="${esc(f.blob || "")}" data-dirty="${f.dirty ? 1 : ""}"${t}${why} aria-label="Viewed">`;
  };
  const many = d.repos.length > 1;
  let files = "";
  for (const r of d.repos) {
    if (many) files += `<h3>${esc(r.label)}</h3>`;
    if (r.error) files += `<p class="error small">${esc(r.error)}</p>`;
    for (const f of r.files) {
      files += `<details class="rfile" data-id="${esc(f.key)}" data-repo="${esc(r.name)}" data-path="${esc(f.path)}"${reviewOpen.has(f.key) ? " open" : ""}>
        <summary class="row">${tick(f)}<span class="path">${esc(f.orig ? `${f.orig} → ${f.path}` : f.path)}</span>
          <span class="small"><span class="t-success">+${f.added}</span> <span class="t-error">−${f.removed}</span>${f.comments ? ` · ${plural(f.comments, "comment")}` : ""}${f.findings ? ` · ${plural(f.findings, "finding")}` : ""}${f.note ? ` · <span class="t-warning">${esc(f.note)}</span>` : ""}</span></summary>
        ${reviewOpen.has(f.key) ? body(r.name, f) : ""}</details>`;
    }
  }
  const pick = (fresh, label) => `<button class="${d.fresh_fixes === fresh ? "lit" : ""}" data-rc-agent="${fresh ? 1 : ""}"${d.fresh_fixes === fresh ? " disabled" : ""}>${label}</button>`;
  const html = `<div class="page-head"><h2>Code review</h2><div class="quiet small">${esc(d.state)}</div>
      <div class="pstatus">${esc(d.next)}</div></div>
    <div class="buttons">
      <button class="${d.approve ? "primary" : "held"}" data-rc="approve"${d.refusal ? ` title="${esc(d.refusal)}"` : ""}>Approve</button>
      ${c.comments && !d.posts ? `<button data-rc="plan">Plan fixes</button><button data-rc="make">Make fixes</button>` : ""}
      <button data-rc="general">${esc(w.general)}…</button>
      ${c.comments ? `<button data-rc="clear">${esc(w.clear)}…</button>` : ""}
    </div>
    ${c.comments && !d.posts ? `<div class="small quiet">Fixes go to</div><div class="buttons picks">${pick(false, "Same agent")}${pick(true, "Fresh agent")}</div>` : ""}
    ${d.general.length || d.general_findings.length ? `<h3>General comments</h3>${d.general.map((x) => comment(x)).join("")}${d.general_findings.map(finding).join("")}` : ""}
    ${d.off_diff?.length ? `<h3>${esc(d.off_diff_head)}</h3>${d.off_diff.map((x) => `<div class="where">${esc(x.place)}</div>${finding(x)}`).join("")}` : ""}
    <h3>Files <span class="count">${c.viewed} of ${c.files} files viewed</span></h3>
    <div class="group review-files" data-clear-ask="${esc(w.clearAsk)}">${files}</div>`;
  return { title: d.title, back: href("f", p, s), html, keep: true };
}
async function reviewPost(body, confirm) {
  const [, p, s] = here();
  const went = confirm ? await ask("/api/code-review", { p, s, ...body }) : null;
  if (confirm) return went;
  const a = await post("/api/code-review", { p, s, ...body });
  if (a.error) say([{ text: a.error }], true);
  else say(a.said || []);
  render(false, true);
}
main.addEventListener("toggle", (e) => {
  const d = e.target;
  if (!d.matches?.("details.rfile")) return;
  const k = d.dataset.id;
  if (d.open && !reviewOpen.has(k)) { reviewOpen.add(k); render(false, true); }
  else if (!d.open && reviewOpen.has(k)) reviewOpen.delete(k);
}, true);
main.addEventListener("click", async (e) => {
  if (here()[0] !== "review") return;
  const t = e.target;
  // The viewed tick is its own press, not the fold's.
  const v = t.closest?.("input.viewed");
  if (v) {
    e.stopPropagation();
    const was = !v.checked;
    v.disabled = true;
    await reviewPost({ op: "viewed", key: v.dataset.key, blob: v.dataset.blob || null, dirty: !!v.dataset.dirty });
    if (v.isConnected) { v.checked = was; v.disabled = false; }
    return;
  }
  const un = t.closest?.("button[data-unfold]");
  if (un) { unfolded.add(un.dataset.unfold); return render(false, true); }
  const file = t.closest?.(".rfile");
  const w = reviewWords;
  const edit = t.closest?.("button[data-rc-edit]"), del = t.closest?.("button[data-rc-delete]");
  if (edit || del) {
    const box = t.closest(".line-comment");
    const was = box.dataset.was;
    if (edit) {
      const text = await sheetAsk({ title: w.field, field: true, value: was, go: w.edit });
      if (text) await reviewPost({ op: "edit", at: Number(edit.dataset.rcEdit), was, text });
    } else if (await sheetAsk({ title: w.deleteAsk, body: was, go: w.delete })) {
      await reviewPost({ op: "delete", at: Number(del.dataset.rcDelete), was });
    }
    return;
  }
  if (t.closest?.("button[data-rc-file]") && file) {
    const text = await sheetAsk({ title: w.field, field: true, go: w.file, draft: `${location.hash} ${file.dataset.id}` });
    if (text) await reviewPost({ op: "add", repo: file.dataset.repo, path: file.dataset.path, lines: [], text });
    return;
  }
  const agent = t.closest?.("button[data-rc-agent]");
  if (agent) return reviewPost({ op: "agent", fresh: !!agent.dataset.rcAgent });
  const b = t.closest?.("button[data-rc]");
  if (b) {
    b.disabled = true;
    try {
      switch (b.dataset.rc) {
        case "approve":
          if (b.title) say([{ text: b.title, level: "warning" }]);
          else if (await sheetAsk({ title: "Approve Code review?", go: "Approve" })) await reviewPost({ op: "approve" }, true);
          break;
        case "plan":
        case "make": {
          const label = b.textContent;
          if (await sheetAsk({ title: `${label}?`, body: "Your comments go to the Build agent, and leave the review.", go: label }))
            await reviewPost({ op: "fixes", unplanned: b.dataset.rc === "make" }, true);
          break;
        }
        case "general": {
          const text = await sheetAsk({ title: w.generalField, field: true, go: w.add, draft: `${location.hash} general` });
          if (text) await reviewPost({ op: "add", lines: [], text });
          break;
        }
        case "clear": {
          const ask = main.querySelector(".review-files")?.dataset.clearAsk;
          if (await sheetAsk({ title: ask, go: w.clear })) await reviewPost({ op: "clear" });
          break;
        }
      }
    } finally { if (b.isConnected) b.disabled = false; }
    return;
  }
  // A press on a line, or a selection across lines of one file: a comment on them.
  if (t.closest("a, button, input, .line-comment, summary") || !file) return;
  const rowOf = (n) => (n?.nodeType === 1 ? n : n?.parentElement)?.closest("tr.dl");
  const sel = getSelection();
  const ends = sel && !sel.isCollapsed && file.contains(sel.anchorNode) && file.contains(sel.focusNode)
    ? [rowOf(sel.anchorNode), rowOf(sel.focusNode)] : [rowOf(t)];
  if (!ends[0] || !ends.every(Boolean)) return;
  const rows = [...file.querySelectorAll("tr.dl")];
  const [i, j] = ends.map((r) => rows.indexOf(r)).sort((a, b) => a - b);
  const picked = rows.slice(i, j + 1);
  const KIND = { a: "added", r: "removed", c: "context" };
  const lines = picked.map((r) => ({ kind: KIND[r.dataset.k], number: Number(r.dataset.number), text: r.dataset.t }));
  picked.forEach((r) => r.classList.add("picked"));
  try {
    const text = await sheetAsk({ title: w.field, field: true, go: w.add, draft: `${location.hash} ${file.dataset.id} ${i}-${j}` });
    if (text) await reviewPost({ op: "add", repo: file.dataset.repo, path: file.dataset.path, lines, text });
  } finally { picked.forEach((r) => r.classList.remove("picked")); }
});

// A line comment on a doc that takes them: a press on a block, or on a
// code line, comments on its lines; with text selected across blocks, on
// all of theirs. Its buttons edit or delete one. The flow daemon keeps them.
async function docComment(body) {
  const [, p, s] = here();
  const a = await post("/api/doc-comment", { p, s, ...body });
  if (a.error) say([{ text: a.error }], true);
  else say(a.said || []);
  render(false, true);
}
document.addEventListener("click", async (e) => {
  const art = e.target.closest?.("article.takes");
  if (!art || !writable) return;
  const d = art.dataset;
  const edit = e.target.closest("button[data-comment-edit]");
  const del = e.target.closest("button[data-comment-delete]");
  if (edit || del) {
    const b = edit || del;
    const at = Number(edit ? b.dataset.commentEdit : b.dataset.commentDelete);
    const was = b.closest(".line-comment").dataset.was;
    b.disabled = true;
    try {
      if (edit) {
        const text = await sheetAsk({ title: d.field, field: true, value: was, go: b.textContent.replace(/…$/, "") });
        if (text) await docComment({ f: d.doc, op: "edit", at, was, text });
      } else if (await sheetAsk({ title: d.deleteAsk, body: was, go: d.delete })) {
        await docComment({ f: d.doc, op: "delete", at, was });
      }
    } finally { b.disabled = false; }
    return;
  }
  if (e.target.closest("a, button, input, .line-comment, summary")) return;
  // The blocks the press, or the selection, is in: a code line by itself.
  const blockOf = (n) => {
    const el = n?.nodeType === 1 ? n : n?.parentElement;
    const line = el?.closest(".line[data-line]");
    if (line) return line;
    // The innermost block: a list's item, a table as a whole.
    const b = el?.closest("table") || el?.closest("[data-sourcepos]");
    return b && art.contains(b) && b !== art ? b : null;
  };
  const sel = getSelection();
  const ends = sel && !sel.isCollapsed && art.contains(sel.anchorNode) && art.contains(sel.focusNode)
    ? [blockOf(sel.anchorNode), blockOf(sel.focusNode)] : [blockOf(e.target)];
  const spans = ends.filter(Boolean).map(spanOf).filter(Boolean);
  if (!spans.length) return;
  const first = Math.min(...spans.map((x) => x[0]));
  const last = Math.max(...spans.map((x) => x[1]));
  const marked = ends.filter(Boolean);
  marked.forEach((b) => b.classList.add("picked"));
  try {
    const text = await sheetAsk({ title: d.field, field: true, go: d.add, draft: `${location.hash} ${d.doc} ${first}-${last}` });
    if (text) await docComment({ f: d.doc, op: "add", first, last, text });
  } finally { marked.forEach((b) => b.classList.remove("picked")); }
});

// How much of a pane is read: its last lines, more of them, then all its
// scrollback. Each scroll to the top reads the next; a new pane starts over.
const DEPTHS = [400, 1000, "all"];
let depth = { pane: "", at: 0, more: false, loading: false };

async function pane(p, s, id) {
  if (depth.pane !== id) depth = { pane: id, at: 0, more: false, loading: false };
  const d = await get(`/api/pane?${q({ p, s, pane: id, lines: DEPTHS[depth.at] })}`);
  // Its chat, as gerdr's chat view draws it, unless its screen was asked for.
  const asChat = Array.isArray(d.chat) && paneView() === "chat";
  depth.more = !asChat && d.more && depth.at < DEPTHS.length - 1;
  // TUIs pad lines to their width: on a phone those runs wrap into blank rows.
  const raw = d.text.replace(/\r\n/g, "\n").replace(/ {6,}/g, "   ")
    .replace(/([─━═▀▄])\1{29,}/g, (_, c) => c.repeat(30));
  const text = readable(new AnsiUp().ansi_to_html(raw));
  const above = depth.more ? `<div class="above quiet small">Scroll up for earlier output</div>` : "";
  // A permission its agent asks for on gerdr's card, or its questions: answered here too.
  const a = d.ask;
  // An ACP agent names its own answers ("Yes, and don't ask again…"): each a button,
  // in the order gerdr's card has them, the one allowing once last and primary.
  const answers = !a ? "" : a.choices?.length
    ? `<div class="buttons choices">${a.choices.map((c) => `<button${c.kind === "allow_once" ? ` class="primary"` : ""} data-choice="${c.n}" data-kind="${esc(c.kind)}" data-ask="${esc(a.ask)}">${esc(c.label)}</button>`).join("")}</div>`
    : `<div class="buttons"><button class="primary" data-answer="allow" data-ask="${esc(a.ask)}">Allow</button><button data-answer="deny" data-ask="${esc(a.ask)}">Deny</button></div>`;
  // Plan mode's plan: rendered by gerdr (no raw HTML), shown whole, as it is what Allow approves.
  const ask = !a ? "" : a.questions?.length ? quizCard(a)
    : a.plan ? `<div class="ask"><div class="what"><b>Plan</b></div><div class="plan doc">${a.plan}</div>${answers}</div>`
    : `<div class="ask"><div class="what"><b>${esc(a.tool)}</b> <code>${esc(a.gist)}</code></div>
      <details><summary class="quiet small">What it would run</summary><pre class="input">${esc(a.input)}</pre></details>
      ${answers}</div>`;
  // While it works, as on gerdr's chat: a row under its output, with its turn's clock.
  const since = d.working == null ? null : turnAt(id, d.working);
  const working = since === null ? "" : `<div class="work-row small"><span class="sdot blink"></span>working
    <span class="clock" data-since="${since}"></span></div>`;
  // Its modes under the reply box, as on gerdr's chat: the one its screen shows lit;
  // its model at their right, the one it is on picked.
  const group = d.modes?.length ? `<div class="modes" role="group" aria-label="Agent mode">${d.modes.map((m) =>
    `<button type="button" data-mode="${esc(m)}" aria-pressed="${m === d.mode}">${esc(m)}</button>`).join("")}</div>` : "";
  // Its model's and its effort's buttons, named for the one it is on: each opens a
  // menu over the reply box, alike for every agent. One picking in a menu of its
  // own shows that, read off its screen; for one taking it on a typed line
  // (Claude, Cursor) gerdr's list of them shows the same way.
  listFor = { pane: id, models: d.models || [], model_id: d.model_id, efforts: (d.efforts || []).map((e) => ({ id: e, name: e })), effort: d.effort };
  if (listOpen && listOpen.pane !== id) listOpen = null;
  const opener = (cls, label, attr) => `<button type="button" class="quiet-chip ${cls}" ${attr} aria-label="${cls === "model" ? "Model" : "Effort"}"><span class="cut">${esc(label)}</span><span aria-hidden="true">▾</span></button>`;
  const model = (d.models?.length ? opener("model", d.model || "Model", `data-list="model"`) : "")
    + (d.menu && !d.models?.length ? opener("model", d.model || "Model", "data-model-menu") : "")
    + (d.efforts?.length ? opener("effort", d.effort || "Effort", `data-list="effort"`) : "");
  // How full its context is, as gerdr's chat head says it, in the warning's tone past
  // [chat] compact_above; while a reply waits for the compact, that, and Cancel.
  const context = d.held ? `<span class="context">Sends after compacting</span><button type="button" class="quiet-chip compact" data-take-back>Cancel</button>`
    : d.context ? `<span class="context${d.context_over ? " over" : ""}">${esc(d.context)}</span>` : "";
  // Compact: the agent's own /compact (Cursor's /summarize), as gerdr's chat has.
  const compact = d.compact && !d.held ? `<button type="button" class="quiet-chip compact" data-compact>Compact</button>` : "";
  // Auto-approve, for an agent that can run every tool unasked (Grok's /always-approve):
  // what it says it is, warning while on; a press turns it on from off, else off.
  const auto = !d.auto_approve ? "" : `<button type="button" class="quiet-chip auto${d.auto_approve === "on" ? " over" : ""}" data-auto="${d.auto_approve === "off" ? "on" : "off"}">Auto-approve ${d.auto_approve === "unknown" ? "?" : esc(d.auto_approve)}</button>`;
  // What Send does, and the other way behind its ▾: past the limit it compacts first.
  const sendHow = !d.compact || d.held ? "" : `<details class="menu send-how"><summary class="quiet-chip" aria-label="Send how">${d.compact_first ? "Compact and send" : "Send"} <span aria-hidden="true">▾</span></summary>
    <div class="menu-list"><button type="button" data-send-how="send">Send</button><button type="button" data-send-how="compact">Compact and send</button></div></details>`;
  const modes = group || model || context || compact || sendHow || auto ? `<div class="modes-row">${group}${context}${compact}${sendHow}${model}${auto}</div>` : "";
  // Its ⋯ menu: Chat or Screen, in reach however long the chat; then its side
  // questions by what they ask, the latest first, each opening its card again.
  const viewItem = !Array.isArray(d.chat) ? "" : asChat
    ? `<button type="button" data-view="screen">Show screen</button>` : `<button type="button" data-view="chat">Show chat</button>`;
  const sideItems = !d.sides?.length ? "" : `<div class="quiet small">Side questions</div>${d.sides.slice().reverse().map((x) =>
    `<button type="button" class="side-pick" data-show-side="${x.at}" data-last="${d.sides.at(-1).at}">${esc(x.question)}</button>`).join("")}`;
  // Close, rare and losing its tab, last: out of the thumb's way in the bar.
  const closeItem = s ? `<button type="button" data-key="close" class="danger">Close tab</button>` : "";
  const headMenu = viewItem || sideItems || closeItem ? `<details class="menu"><summary aria-label="More">⋯</summary><div class="menu-list">
    ${viewItem}${sideItems}${closeItem}</div></details>` : "";
  return { title: d.title ? `${d.label} · ${d.title}` : d.label, back: s ? href("f", p, s) : "#/", headMenu, html: `${above}${asChat ? `<div class="chat">${chatHtml(d.chat)}${working}</div>`
      : `<div class="term-box"><pre class="term">${text}</pre>${working}</div>`}`, pane: true, since,
    screen: !asChat, said: d.said || [], ask, askId: a?.ask || "", asking: !!a?.questions?.length, suggestion: d.suggestion || "",
    modes, modesKey: JSON.stringify([d.modes, d.mode, d.models, d.model, d.model_id, d.menu, d.context, d.efforts, d.effort, d.compact, d.compact_first, d.held, d.context_over, d.auto_approve]),
    compactFirst: !!d.compact_first, held: !!d.held, givenBack: d.given_back || "", told: d.told || [], write: !!d.write,
    picker: d.picker || listMenu(), pickerKey: JSON.stringify(d.picker || listMenu()),
    sides: sideCard(id, d.sides),
    bar: `<div id="picker"></div><div id="asked"></div><div id="sides"></div><button type="button" id="suggest" hidden></button><div id="files" hidden></div><form id="say"><ul id="slash" hidden></ul>
      <button type="button" id="attach" class="icon" aria-label="Attach files"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 11.5l-7.8 7.8a5 5 0 0 1-7.1-7.1l8.2-8.2a3.3 3.3 0 0 1 4.7 4.7l-8.2 8.2a1.7 1.7 0 0 1-2.4-2.4L15 6.9"/></svg></button><input type="file" id="attachFile" multiple hidden><textarea id="line" rows="1" enterkeyhint="enter" autocomplete="off" aria-label="Reply to the agent" placeholder="Reply to the agent"></textarea>
      <button id="send" aria-label="Send"><svg viewBox="0 0 24 24" aria-hidden="true"><path class="send-up" d="M12 19V5M5.5 11.5L12 5l6.5 6.5"/><path class="send-compact" d="M12 3v6M8.5 6L12 9l3.5-3M12 21v-6M8.5 18l3.5-3 3.5 3M5 12h14"/><path class="send-held" d="M6.5 6.5l11 11M17.5 6.5l-11 11"/></svg></button></form>${modes}
      <div class="keys-line"><button type="button" class="quiet-chip" data-keys-toggle aria-expanded="${keysOpen()}" aria-controls="keys">Keys</button></div>
      <div class="keys" id="keys">${KEYS.map(([k, l, name]) => `<button data-key="${k}" aria-label="${name}">${l}</button>`).join("")}</div>` };
}

// Chat or Screen: the viewer's pick, for every agent page.
const paneView = () => { try { return localStorage.getItem("paneView") || "chat"; } catch { return "chat"; } };
// The keys for its screen's menus: shown in Screen view once asked for, then kept.
const keysOpen = () => { try { return localStorage.getItem("paneKeys") === "open"; } catch { return false; } };
document.addEventListener("click", (e) => {
  const b = e.target.closest("button[data-keys-toggle]");
  if (!b) return;
  const open = !bar.classList.contains("keys-open");
  bar.classList.toggle("keys-open", open);
  b.setAttribute("aria-expanded", open);
  try { localStorage.setItem("paneKeys", open ? "open" : "shut"); } catch {}
});
// A step's output, its end only when long.
const outHtml = (out) => !out ? "" : `<pre class="out${out.failed ? " failed" : ""}">${
  out.cut ? `<span class="quiet">… ${out.cut} characters before this\n</span>` : ""}${esc(out.text)}</pre>`;
// A step: one line, its output folded under it.
const step = (it, head, body) => `<details class="step${it.out?.failed || it.failed ? " failed" : ""}" data-id="${esc(it.id)}">
  <summary>${head}</summary>${body || `<p class="quiet small">No output yet.</p>`}</details>`;
// How long a steps line's tools took, once it is a second or more.
const stepTook = (ms) => ms < 1000 ? "" : ms < 60000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.floor(ms / 60000)} min ${Math.floor(ms % 60000 / 1000)} s`;
// A chat's rows, as the server gives them (`chat_json` in phone/chat.rs).
function chatHtml(items) {
  if (!items.length) return `<p class="quiet small">No messages yet.</p>`;
  return items.map((it) => {
    switch (it.kind) {
      case "steps": return step(it, `${esc(it.text)}${it.running ? ` <code>${esc(it.running)}</code> <span class="sdot blink"></span>` : ""}${
        it.failed ? ` <span class="del">· ${it.failed} failed</span>` : ""}${stepTook(it.ms) ? ` · ${stepTook(it.ms)}` : ""}`, `<div class="steps">${chatHtml(it.items)}</div>`);
      case "user": return `<div class="msg you">${esc(it.text)}</div>`;
      case "assistant": return `<div class="msg agent doc">${it.html}</div>`;
      case "thinking": return step(it, `<span class="quiet">Thinking</span>`, `<pre class="out">${esc(it.text)}</pre>`);
      case "tool": return step(it, `<b>${esc(it.name)}</b> <code>${esc(it.gist)}</code>${it.out ? "" : ` <span class="sdot blink"></span>`}`, outHtml(it.out));
      case "edit": return step(it, `<b>Edit</b> <code>${esc(it.path)}</code> <span class="add">+${it.added}</span> <span class="del">−${it.removed}</span>`,
        `<pre class="out diff">${it.lines.map(([m, t]) => `<span class="${m === "+" ? "add" : m === "-" ? "del" : ""}">${esc(m + t)}</span>`).join("\n")}${
          it.cut ? `\n<span class="quiet">… ${it.cut} more lines</span>` : ""}</pre>`);
      case "plan": return `<div class="msg plan"><div class="what"><b>Plan</b>${it.path ? ` <code>${esc(it.path)}</code>` : ""}</div><div class="doc">${it.html}</div></div>`;
      case "subagent": return step(it, `<b>Subagent</b> ${esc(it.title)} <span class="quiet">· ${it.steps} steps</span>`,
        `${it.items?.length ? `<div class="steps">${chatHtml(it.items)}</div>` : ""}${outHtml(it.out)}`);
      default: return `<p class="note quiet small">${esc(it.text || "")}</p>`;
    }
  }).join("");
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("button[data-view]");
  if (!b) return;
  try { localStorage.setItem("paneView", b.dataset.view); } catch {}
  render(false, true).then(() => window.scrollTo(0, document.body.scrollHeight));
});

// gerdr's list of an agent's models (Claude, Cursor) or efforts (all) while it shows:
// `listFor` what the pane last offered, `listOpen` the list shown and its search.
let listFor = null, listOpen = null;
function listMenu() {
  if (!listOpen || !listFor || listOpen.pane !== listFor.pane) return null;
  const model = listOpen.what === "model";
  const all = model ? listFor.models : listFor.efforts;
  const now = model ? listFor.model_id : listFor.effort;
  const q = listOpen.q.toLowerCase();
  const rows = all.filter((o) => o.id.toLowerCase().includes(q) || o.name.toLowerCase().includes(q))
    .map((o) => ({ label: o.id === now ? `${o.name} (current)` : o.name, detail: "", at: o.id === now, id: o.id }));
  return { ask: [model ? "Select model" : "Set effort"], rows, search: true, local: true };
}

// The agent's own model menu (Codex, OpenCode, pi, Antigravity), as gerdr reads it
// off its screen: its rows to tap, its search typed into it.
// The search box is drawn once per menu, so what is typed holds across reads.
let menuSent = "";
function pickerShow(el, m) {
  if (!m) { el.innerHTML = ""; menuSent = ""; return; }
  if (el.firstChild && !!el.firstChild.dataset.local !== !!m.local) el.innerHTML = "";
  if (!el.firstChild) {
    menuSent = "";
    el.innerHTML = `<div class="picker"${m.local ? ` data-local="1"` : ""}><div class="what"></div>
      ${m.search ? `<input type="search" class="menu-search" placeholder="Search" aria-label="Search the models" autocomplete="off">` : ""}
      <div class="opts" role="list"></div><div class="buttons"></div></div>`;
  }
  const [title, ...more] = m.ask;
  el.querySelector(".what").innerHTML = `<b>${esc(title || "Model")}</b>${more.map((t) => `<div class="quiet small">${esc(t)}</div>`).join("")}`;
  const pickAttr = (r) => m.local ? `data-list-pick="${esc(r.id)}"` : `data-menu-pick="${esc(r.label)}"`;
  el.querySelector(".opts").innerHTML = m.rows.length ? m.rows.map((r) => `<button type="button" class="opt${r.at ? " at" : ""}" ${pickAttr(r)}${r.at ? ` aria-current="true"` : ""}>
    <span><b>${esc(r.label)}</b>${r.detail ? `<small>${esc(r.detail)}</small>` : ""}</span></button>`).join("")
    : `<div class="quiet small">None match</div>`;
  el.querySelector(".at")?.scrollIntoView({ block: "nearest" });
  el.querySelector(".buttons").innerHTML = (m.sideways ? `<button type="button" data-key="Left" aria-label="Less effort">←</button><button type="button" data-key="Right" aria-label="More effort">→</button>` : "")
    + (m.local ? `<button type="button" data-list-close>Close</button>` : `<button type="button" data-key="esc">Close</button>`);
}

// gerdr's list shown or closed, drawn at once: nothing reaches the agent till a pick.
function listShow() {
  const el = document.getElementById("picker");
  if (!el) return;
  const m = listMenu();
  pickerShow(el, m);
  el.dataset.key = JSON.stringify(m);
  document.getElementById("bar")?.classList.toggle("picking", !!m);
}

// Letters typed in the menu's search go to the agent's own, a moment after the
// last: those taken back first, then those new.
let menuTimer;
document.addEventListener("input", (e) => {
  if (!e.target.matches?.(".menu-search")) return;
  // gerdr's own list searches here.
  if (listOpen && e.target.closest("[data-local]")) { listOpen.q = e.target.value; return listShow(); }
  clearTimeout(menuTimer);
  menuTimer = setTimeout(async () => {
    const want = e.target.value;
    let same = 0;
    while (same < want.length && same < menuSent.length && want[same] === menuSent[same]) same++;
    const erase = [...menuSent.slice(same)].length, type = want.slice(same);
    if (!erase && !type) return;
    menuSent = want;
    const [, p, s, pane] = here();
    const a = await post("/api/agent", { p, s, pane, type, erase });
    if (a.error) say([{ text: a.error }], true);
    render(false, true);
  }, 400);
});

// The side questions (`/btw …`) asked of the agent this run, as gerdr
// keeps them: its own chat doesn't. The last shows on a card until hidden,
// the earlier ones folded under it; a new one shows the card again. Each
// is known by when it was asked (`at`): what was hidden stays hidden on
// this phone, the page opened again or reloaded.
// shortcut: the hidden map keeps a key per pane ever hidden; pane ids
// last one herdr run, so drop old keys if the map ever grows big.
const sidesHidden = () => { try { return JSON.parse(localStorage.getItem("sidesHidden") || "{}"); } catch { return {}; } };
// The one picked from the page's ⋯ menu, shown alone until a newer one
// (`last` then) comes.
let sideShown = { pane: "", at: 0, last: 0 };
function sideCard(id, sides) {
  if (!sides?.length) return "";
  const last = sides.at(-1).at;
  const picked = sideShown.pane === id && sideShown.last === last && sides.find((x) => x.at === sideShown.at);
  if (!picked && (sidesHidden()[id] || 0) >= last) return "";
  const one = (x) => {
    const going = x.state === "asked" || x.state === "answering";
    const answer = x.state === "failed" ? `<p class="quiet small">Side question: ${esc(x.why)}</p>`
      : x.html.trim() ? `<div class="answer doc">${x.html}</div>`
      : going ? `<p class="quiet small">answering on the side</p>` : "";
    return `<div class="question"><b>/btw</b> ${esc(x.question)}</div>${answer}`;
  };
  const hide = `<div class="buttons"><button data-hide-sides="${last}">Hide</button></div>`;
  if (picked) return `<div class="side">${one(picked)}${hide}</div>`;
  const earlier = sides.slice(0, -1).reverse();
  const n = earlier.length;
  const fold = n ? `<details><summary class="quiet small">${n} earlier side question${n === 1 ? "" : "s"}</summary>${earlier.map(one).join("")}</details>` : "";
  return `<div class="side">${one(sides[n])}${fold}${hide}</div>`;
}
// Claude's questions, one at a time: a tab for each, its options as rows,
// and an Other row to type in. The card is drawn once per ask (see
// render), so what is picked and typed on it holds across reads.
function quizCard(a) {
  const qs = a.questions;
  const last = qs.length - 1;
  const tabs = last ? `<div class="chips tabs">${qs.map((q, i) => `<button type="button" class="chip" data-qtab="${i}"${i ? "" : ` aria-current="true"`}>
    ${esc(q.header || `Question ${i + 1}`)}</button>`).join("")}</div>` : "";
  const each = qs.map((q, i) => {
    const t = q.multi ? "checkbox" : "radio";
    const row = (o) => `<label class="opt"><input type="${t}" name="q${i}" value="${esc(o.label)}">
      <span><b>${esc(o.label)}</b>${o.description ? `<small>${esc(o.description)}</small>` : ""}</span></label>`;
    return `<div class="q" data-question="${esc(q.question)}"${i ? " hidden" : ""}><p>${esc(q.question)}</p>
      <div class="opts" role="group" aria-label="${esc(q.question)}">${q.options.map(row).join("")}
        <label class="opt"><input type="${t}" name="q${i}" data-other aria-label="Other"><input type="text" class="other"
          placeholder="Other" aria-label="Other answer" autocomplete="off" enterkeyhint="${i === last ? "done" : "next"}"></label></div></div>`;
  }).join("");
  return `<div class="ask quiz" data-at="0">${tabs}${each}<div class="buttons">
    <button data-answer="pass" data-ask="${esc(a.ask)}">Answer in terminal</button>
    <button class="primary" data-qnext${last ? "" : " hidden"}>Next</button>
    <button class="primary" data-answer="allow" data-ask="${esc(a.ask)}"${last ? " hidden" : ""} disabled>Submit</button></div></div>`;
}
// A question's answer as gerdr's `Answers` take it (chat/live.rs): the
// picked labels joined by ", ", what was typed for Other in its place and
// never the word.
const quizAnswer = (q) => [...q.querySelectorAll("input:checked")]
  .map((x) => x.dataset.other === undefined ? x.value : x.nextElementSibling.value.trim()).filter(Boolean).join(", ");
const quizAnswers = (card) => Object.fromEntries([...card.querySelectorAll(".q")].map((q) => [q.dataset.question, quizAnswer(q)]));
// Question `at` shows; the tabs mark it and those answered, and Submit,
// on the last, waits for every answer.
function quizShow(card, at) {
  const qs = [...card.querySelectorAll(".q")];
  card.dataset.at = at;
  qs.forEach((q, i) => { q.hidden = i !== at; });
  card.querySelectorAll("[data-qtab]").forEach((t, i) => {
    t.classList.toggle("done", !!quizAnswer(qs[i]));
    t.toggleAttribute("aria-current", i === at);
  });
  card.querySelector("[data-qnext]").hidden = at === qs.length - 1;
  const submit = card.querySelector("[data-answer=allow]");
  submit.hidden = at !== qs.length - 1;
  submit.disabled = !qs.every(quizAnswer);
}
document.addEventListener("change", (e) => {
  const card = e.target.closest?.(".quiz");
  if (!card || e.target.type === "text") return;
  const at = Number(card.dataset.at);
  const other = e.target.dataset.other !== undefined;
  if (other && e.target.checked) e.target.nextElementSibling.focus();
  quizShow(card, at);
  // A single pick is the answer: the next question shows, once the pick has.
  if (e.target.type === "radio" && !other && at < card.querySelectorAll(".q").length - 1) {
    setTimeout(() => { if (Number(card.dataset.at) === at) quizShow(card, at + 1); }, 250);
  }
});
// Typing in Other picks it.
document.addEventListener("input", (e) => {
  if (!e.target.matches?.(".quiz input.other")) return;
  if (e.target.value.trim()) e.target.previousElementSibling.checked = true;
  const card = e.target.closest(".quiz");
  quizShow(card, Number(card.dataset.at));
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || !e.target.matches?.(".quiz input.other")) return;
  e.preventDefault();
  e.target.closest(".quiz").querySelector(".buttons .primary:not([hidden])").click();
});
document.addEventListener("click", (e) => {
  const b = e.target.closest?.("[data-qtab], [data-qnext]");
  if (!b) return;
  const card = b.closest(".quiz");
  quizShow(card, b.dataset.qtab !== undefined ? Number(b.dataset.qtab) : Number(card.dataset.at) + 1);
});

// When the working agent's turn began, in this phone's time: kept across
// reads, so the page stays the same while its clock ticks.
let turn = { pane: "", at: 0 };
function turnAt(id, secs) {
  const at = Date.now() - secs * 1000;
  // Each answer comes a moment late: a start within 3s is the same turn.
  if (turn.pane !== id || Math.abs(turn.at - at) > 3000) turn = { pane: id, at };
  return turn.at;
}
// How long, as gerdr says it: `12s`, `2m 5s`, `1h 5m` (`clock::took`).
const took = (s) => s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m ${s % 60}s`
  : `${Math.floor(s / 3600)}h ${Math.floor(s / 60) % 60}m`;
const tickClocks = () => document.querySelectorAll(".clock[data-since]").forEach((e) => {
  e.textContent = took(Math.max(0, Math.floor((Date.now() - Number(e.dataset.since)) / 1000)));
});
setInterval(tickClocks, 1000);

// A program with a light theme paints light rows: text on them in the
// terminal's own colour gets one that reads there, and so on dark rows.
const readable = (html) => html.replace(/<span style="([^"]*)">/g, (m, st) => {
  const bg = /background-color:rgb\((\d+),(\d+),(\d+)\)/.exec(st);
  if (!bg || /(^|;)color:/.test(st)) return m;
  const light = 0.299 * bg[1] + 0.587 * bg[2] + 0.114 * bg[3] > 140;
  return `<span style="${st};color:${light ? "#2a2c33" : "#dce0e5"}">`;
});

// Keys for an agent's menus and prompts: herdr's name, the label, and
// the name a screen reader says.
const KEYS = [["esc", "Esc", "Escape"], ["1", "1", "1"], ["2", "2", "2"], ["3", "3", "3"],
  ["Up", "↑", "Up"], ["Down", "↓", "Down"], ["Enter", "⏎", "Enter"]];

// The view the address names, and how often it is read again.
function route() {
  const parts = location.hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  switch (parts[0]) {
    case "f": return { load: () => feature(parts[1], parts[2], parts[3]), every: 5000 };
    case "doc": return { load: () => doc(parts[1], parts[2], parts[3]), every: 10000 };
    case "review": return { load: () => codeReview(parts[1], parts[2]), every: 15000 };
    case "pane": return { load: () => pane(parts[1], parts[2], parts[3]), every: 2000 };
    case "agent": return { load: () => pane(parts[1], "", parts[2]), every: 2000 };
    case "go": return { load: () => go(parts[1]), every: 0 };
    case "p": return { load: () => project(parts[1]), every: 5000 };
    case "run": return { load: () => runConsole(parts[1], parts[2]), every: 2000 };
    case "repo": return { load: () => repoPage(parts[1], parts[2]), every: 10000 };
    case "add": return { load: () => addForm(parts[1]), every: 0 };
    case "home-new": return { load: homeNewForm, every: 0 };
    case "home": return { load: () => homePage(parts[1]), every: 2000 };
    case "new": return { load: () => newForm(parts[1]), every: 10000 };
    case "settings": return { load: () => settings(parts[1], parts.slice(2)), every: 10000 };
    default: return { load: list, every: 5000 };
  }
}

// A fold is known by its title, so one added above it opens no other.
function foldKey(d, seen) {
  if (d.dataset.id) return d.dataset.id;
  const s = d.querySelector(":scope > summary");
  const k = (s?.querySelector(".name, h2, h3")?.firstChild?.textContent || s?.textContent || "").trim();
  const n = seen.get(k) || 0;
  seen.set(k, n + 1);
  return `${k}#${n}`;
}
const foldsOpen = () => {
  const seen = new Map();
  return new Map([...main.querySelectorAll("details")].map((d) => [foldKey(d, seen), d.open]));
};

let timer = null;
let shown = "";
let barFor = null;
// Something typed on the page: a refresh would lose it. A checkbox (a
// doc's task list) is no typing.
const fields = () => [...main.querySelectorAll("textarea, input:not([type=checkbox]):not([type=radio])")];
const typing = () => fields().some((e) => e.value || e === document.activeElement);
// Presses on their way: their buttons stay off across a refresh.
const pressing = new Set();
// Only the latest read is shown: an earlier one may come back after it.
let reads = 0;
async function render(fresh, force, keepBottom) {
  clearTimeout(timer);
  const read = ++reads;
  const r = route();
  const hash = location.hash;
  // A pane read follows the end unless the user scrolled up from it.
  const atEnd = window.innerHeight + window.scrollY >= document.body.scrollHeight - 40;
  const fromBottom = document.body.scrollHeight - window.scrollY;
  try {
    projectChip();
    // With no event stream, the drawer follows the page's reads.
    if (drawer.open && !live) gitDraw(pickedProject());
    const v = await r.load();
    if (hash !== location.hash || read !== reads) return;
    titleEl.textContent = v.title;
    // A working agent's page: its clock in the head, in place of when it
    // was read, as on gerdr's chat.
    const working = v.since != null;
    work.hidden = !working;
    seen.hidden = working;
    if (working) work.querySelector(".clock").dataset.since = v.since;
    else delete work.querySelector(".clock").dataset.since;
    tickClocks();
    back.hidden = !v.back;
    if (v.back) back.href = v.back;
    // The page's ⋯ menu sits in the head, in reach however far it scrolls;
    // redrawn only when it changes, so an open one stays open.
    bar.classList.toggle("on-screen", !!v.screen);
    if (headMenu.dataset.key !== (v.headMenu || "")) {
      headMenu.innerHTML = v.headMenu || "";
      headMenu.dataset.key = v.headMenu || "";
    }
    if (barFor !== hash) {
      bar.innerHTML = v.bar || "";
      bar.hidden = !v.bar;
      document.body.classList.toggle("with-bar", !!v.bar);
      barFor = hash;
      bar.dataset.modes = v.modesKey || "";
      bar.classList.toggle("keys-open", keysOpen());
      filesShow();
    }
    // The rest of the bar keeps what is typed; the agent's modes follow its screen.
    if (v.modesKey !== undefined && bar.dataset.modes !== v.modesKey) {
      bar.querySelector(".modes-row")?.remove();
      document.getElementById("say")?.insertAdjacentHTML("afterend", v.modes);
      bar.dataset.modes = v.modesKey;
    }
    // What Send does, and a reply held for the compact (gerdr's, as its chat has).
    if (v.pane) {
      bar.dataset.compactFirst = v.compactFirst ? "1" : "";
      bar.dataset.held = v.held ? "1" : "";
      // Send looks what it does: past the limit the compact's arrows, in the
      // warning's tone; while a reply waits for the compact, × takes it back.
      const send = document.getElementById("send");
      if (send) {
        send.setAttribute("aria-label", v.held ? "Take back" : v.compactFirst ? "Compact and send" : "Send");
        send.classList.toggle("compact-first", v.compactFirst && !v.held);
        send.classList.toggle("holding", v.held);
        send.type = v.held ? "button" : "submit";
        send.toggleAttribute("data-take-back", v.held);
      }
      // A reply written here that couldn't go after the compact: back in the box.
      if (v.givenBack) {
        giveBack(v.givenBack);
        say([{ text: "Couldn't send the reply after the compact; it is back in the box" }], true);
      }
      // What came of what was typed to it, said once: the flow daemon types it.
      if (v.told.length) say(v.told.map((text) => ({ text })), true);
      // Its menu's own-answer row was picked: the answer goes in the reply box.
      if (v.write) document.getElementById("line")?.focus();
    }
    // The agent's model menu shows while its screen does; its keys and
    // replies would land in it.
    const picking = v.pane && document.getElementById("picker");
    if (picking && v.pickerKey !== undefined && picking.dataset.key !== v.pickerKey) {
      pickerShow(picking, v.picker);
      picking.dataset.key = v.pickerKey;
      bar.classList.toggle("picking", !!v.picker);
    }
    // An ask comes and goes between reads; its card stays while it waits,
    // with what was picked on it. Keys and replies would land in its menu.
    const asked = v.pane && document.getElementById("asked");
    if (asked && asked.dataset.ask !== v.askId) {
      asked.innerHTML = v.ask;
      asked.dataset.ask = v.askId;
      bar.classList.toggle("asking", v.asking);
    }
    const sug = v.pane && document.getElementById("suggest");
    if (sug && sug.dataset.text !== v.suggestion) {
      sug.dataset.text = v.suggestion;
      sug.textContent = v.suggestion;
      sug.setAttribute("aria-label", `Fill in: ${v.suggestion}`);
      suggestShow();
    }
    // The side card changes as its answer comes: its folds stay as they were.
    const sidesEl = document.getElementById("sides");
    if (sidesEl && v.sides !== undefined && sidesEl.dataset.html !== v.sides) {
      const open = sidesEl.querySelector("details")?.open;
      sidesEl.innerHTML = v.sides;
      sidesEl.dataset.html = v.sides;
      const fold = sidesEl.querySelector("details");
      if (fold && open) fold.open = true;
    }
    if (v.html !== shown && (fresh || force || !typing())) {
      const y = window.scrollY;
      const open = foldsOpen();
      const railX = main.querySelector(".rail-wrap")?.scrollLeft;
      // What is written in a box goes on in it, a forced refresh too.
      const written = fields().filter((e) => e.id && e.value).map((e) => [e.id, e.value]);
      main.innerHTML = v.html;
      for (const [id, value] of written) {
        const e = document.getElementById(id);
        if (e && !e.value) { e.value = value; if (e.matches("textarea")) fit(e); }
      }
      main.querySelectorAll("button[data-press]").forEach((x) => { if (pressing.has(x.dataset.press)) x.disabled = true; });
      if (!fresh) {
        const seen = new Map();
        main.querySelectorAll("details").forEach((d) => {
          const k = foldKey(d, seen);
          if (open.has(k)) d.open = open.get(k);
        });
      }
      shown = v.html;
      tickClocks();
      // What blinks keeps its beat across a refresh.
      main.querySelectorAll(".blink").forEach((e) => { e.style.animationDelay = `-${Date.now() % 1600}ms`; });
      main.querySelectorAll(".pulse .disc").forEach((e) => { e.style.animationDelay = `-${Date.now() % 1800}ms`; });
      const wrap = main.querySelector(".rail-wrap");
      if (wrap && (fresh || railX === undefined)) {
        const at = wrap.querySelector(".node.selected") ||
          wrap.querySelector(".node.pulse, .node.waiting, .node.failed, .node.current");
        if (at) wrap.scrollLeft = at.offsetLeft - (wrap.clientWidth - at.offsetWidth) / 2;
      } else if (wrap) wrap.scrollLeft = railX;
      if ((v.pane || v.follow) && (fresh || atEnd)) window.scrollTo(0, document.body.scrollHeight);
      // Earlier output came in above: what was read stays in view.
      else if (keepBottom) window.scrollTo(0, document.body.scrollHeight - fromBottom);
      else if (!fresh) window.scrollTo(0, y);
    }
    if (fresh && !v.pane && !v.follow) window.scrollTo(0, 0);
    // Where the user's words are in the output, found again as it changes.
    const saidNow = v.pane ? `${shown}\0${JSON.stringify(v.said)}` : "";
    if (saidNow !== saidKey) {
      saidKey = saidNow;
      findSaid(v.pane ? v.said : []);
    }
    endButton();
  } catch (e) {
    if (hash !== location.hash || read !== reads) return;
    if (!fresh && typing()) {
      // What is being written stays: the failure is said instead.
      if (e.message !== "offline") say([{ text: e.message }], true);
    } else if (fresh || e.message !== "offline") {
      // Home-screen apps have no browser Back: always a way out.
      back.hidden = route().load === list;
      back.href = "#/";
      main.innerHTML = `<p class="error">${esc(e.message === "offline" ? "Couldn't load." : e.message)}</p>`;
      shown = "";
    }
  }
  if (r.every && !document.hidden) timer = setTimeout(() => render(false), r.every < 5000 || !live ? r.every : SLOW);
}

// The route's feature and pane: `#/f/<p>/<s>` or `#/pane/<p>/<s>/<pane>`;
// a workspace's agent, `#/agent/<p>/<pane>`, as a pane of no feature.
const here = () => {
  const parts = location.hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  return parts[0] === "agent" ? ["pane", parts[1], "", parts[2]] : parts;
};

// A question in a sheet over the page: a confirm with the button that
// does it (`go`), and maybe a plain one doing the other way of it
// (`other`, answered "other"), or, with `field`, the text a button asks for. Its box
// grows as every box does; Enter breaks the line, the button sends, and
// line breaks become spaces. Cancel (or Esc) keeps what was written as a
// draft for the next time the same button asks. True, the text, or null.
const sheet = document.getElementById("sheet");
const drafts = new Map();
// A field under a question (`label`) keeps its line breaks (`keep`): a
// commit message.
function sheetAsk({ title, body, go, other, field, label, keep, value = "", hint = "", draft }) {
  const start = drafts.get(draft) ?? value;
  const said = `<h3 class="ask">${esc(title)}</h3>${body ? `<p class="sheet-body">${esc(body)}</p>` : ""}`;
  sheet.innerHTML = `<form method="dialog">${field ? `${label ? said : ""}<label for="sheetText">${esc(label || title)}</label>
      <textarea id="sheetText" rows="1" placeholder="${esc(hint)}">${esc(start)}</textarea>`
    : said}
    <div class="buttons"><button value="">Cancel</button>${other ? `<button value="other">${esc(other)}</button>` : ""}<button class="primary" value="ok">${esc(go)}</button></div></form>`;
  const box = sheet.querySelector("textarea");
  sheet.returnValue = "";
  sheet.showModal();
  if (box) {
    fit(box);
    box.focus();
    box.setSelectionRange(box.value.length, box.value.length);
  }
  return new Promise((done) => sheet.addEventListener("close", () => {
    const ok = sheet.returnValue === "ok";
    if (!box) return done(sheet.returnValue === "other" ? "other" : ok || null);
    if (draft !== undefined) {
      if (ok || box.value === value) drafts.delete(draft);
      else drafts.set(draft, box.value);
    }
    done(ok ? (keep ? box.value.trim() : box.value.replace(/\s*\n\s*/g, " ").trim()) : null);
  }, { once: true }));
}

// A tap outside an open ⋯ menu closes it. A pointer, not a click: iOS
// sends no click for a tap on the page's plain parts.
document.addEventListener("pointerdown", (e) => {
  document.querySelectorAll("details.menu[open]").forEach((m) => {
    if (!m.contains(e.target)) m.removeAttribute("open");
  });
});

document.addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-press], button[data-sendback], button[data-key], button[data-push], button[data-answer], button[data-mode], button[data-hide-sides], button[data-show-side], button[data-menu-pick], button[data-model-menu], button[data-effort-menu], button[data-compact], button[data-auto], button[data-choice], button[data-take-back], button[data-list], button[data-list-pick], button[data-list-close]");
  if (!b || b.disabled) return;
  const [, p, s, pane] = here();
  if (b.dataset.hideSides) {
    const hidden = { ...sidesHidden(), [pane]: Number(b.dataset.hideSides) };
    try { localStorage.setItem("sidesHidden", JSON.stringify(hidden)); } catch {}
    sideShown = { pane: "", at: 0, last: 0 };
    const el = document.getElementById("sides");
    el.innerHTML = "";
    el.dataset.html = "";
    return;
  }
  if (b.dataset.showSide) {
    sideShown = { pane, at: Number(b.dataset.showSide), last: Number(b.dataset.last) };
    b.closest("details.menu")?.removeAttribute("open");
    render(false, true);
    return;
  }
  // The feature's page names its stage where the address does.
  const stage = here()[0] === "f" && here()[3] !== undefined ? Number(here()[3]) : undefined;
  b.disabled = true;
  b.closest("details.menu")?.removeAttribute("open");
  try {
    if (b.dataset.push) {
      await push(b.dataset.push).catch((err) => say([{ text: err.message }], true));
    } else if (b.dataset.press) {
      const id = b.dataset.press;
      const label = b.textContent.trim().replace(/…$/, "");
      let text;
      if (b.dataset.asks !== undefined) {
        // "Model: default…" sets a value: its sheet saves.
        const go = label.includes(":") ? "Save" : label;
        text = await sheetAsk({ title: b.dataset.asks, field: true, value: b.dataset.value || "", go, draft: `${location.hash} ${id}` });
        if (text === null) return;
      } else if (!b.classList.contains("quiet-press") &&
          !(await sheetAsk({ title: `${label}?`, body: titleEl.textContent, go: label }))) {
        return;
      }
      if (pressing.has(id)) return;
      pressing.add(id);
      try { await ask("/api/press", { p, s, stage, id, text }); } finally { pressing.delete(id); }
    } else if (b.dataset.sendback !== undefined) {
      const box = document.getElementById("backText");
      if (!box.value.trim() && b.dataset.lines === "0") { say([{ text: "Say what should change" }], true); return; }
      if (await ask("/api/send-back", { p, s, text: box.value })) { box.value = ""; fit(box); }
    } else if (b.dataset.mode) {
      if (b.getAttribute("aria-pressed") === "true") return;
      const a = await post("/api/agent", { p, s, pane, mode: b.dataset.mode });
      if (a.error) say([{ text: a.error }], true);
      render(false, true);
    } else if (b.dataset.answer) {
      const quiz = b.dataset.answer === "allow" && b.closest(".quiz");
      const answers = quiz ? quizAnswers(quiz) : undefined;
      const a = await post("/api/answer", { p, s, pane, ask: b.dataset.ask, reply: b.dataset.answer, answers });
      if (a.error) say([{ text: a.error }], true);
      setTimeout(() => render(false, true), 400);
    } else if (b.dataset.choice !== undefined) {
      const a = await post("/api/answer", { p, s, pane, ask: b.dataset.ask, reply: { choice: Number(b.dataset.choice) } });
      if (a.error) say([{ text: a.error }], true);
      // Refused once, the agent asks what to do instead: the reply box takes it.
      else if (b.dataset.kind === "reject_once") document.getElementById("line")?.focus();
      setTimeout(() => render(false, true), 400);
    } else if (b.dataset.auto) {
      const on = b.dataset.auto === "on";
      const a = await post("/api/agent", { p, s, pane, auto_approve: b.dataset.auto });
      say([{ text: a.error || (on ? "Auto-approve on: the agent runs every tool without asking" : "Auto-approve off: the agent asks before tools") }], !!a.error);
      setTimeout(() => render(false, true), 800);
    } else if (b.dataset.menuPick !== undefined) {
      const a = await post("/api/agent", { p, s, pane, pick: b.dataset.menuPick });
      if (a.error) say([{ text: a.error }], true);
      setTimeout(() => render(false, true), 400);
    } else if (b.dataset.list) {
      listOpen = { pane, what: b.dataset.list, q: "" };
      listShow();
    } else if (b.dataset.listClose !== undefined) {
      listOpen = null;
      listShow();
    } else if (b.dataset.listPick !== undefined) {
      // Typed to the agent as its own /model or /effort, as on gerdr's chat.
      const field = listOpen?.what === "effort" ? "effort" : "model";
      const a = await post("/api/agent", { p, s, pane, [field]: b.dataset.listPick });
      if (a.error) say([{ text: a.error }], true);
      else { listOpen = null; listShow(); }
      setTimeout(() => render(false, true), 400);
    } else if (b.dataset.takeBack !== undefined) {
      const a = await post("/api/agent", { p, s, pane, take_back: "1" });
      if (a.error) say([{ text: a.error }], true);
      else if (a.text) giveBack(a.text);
      setTimeout(() => render(false, true), 300);
    } else if (b.dataset.compact !== undefined) {
      const a = await post("/api/agent", { p, s, pane, compact: "1" });
      say([{ text: a.error || "Compacting the agent's context" }], !!a.error);
      setTimeout(() => render(false, true), 800);
    } else if (b.dataset.modelMenu !== undefined) {
      // Its own /model opens the menu, which then shows here as its screen does.
      const a = await post("/api/agent", { p, s, pane, text: "/model" });
      if (a.error) say([{ text: a.error }], true);
      setTimeout(() => render(false, true), 800);
    } else if (b.dataset.key) {
      if (b.dataset.key === "close" &&
          !(await sheetAsk({ title: `Close ${titleEl.textContent}?`, body: "Its tab closes, as on the desktop.", go: "Close" }))) return;
      const a = await post("/api/agent", { p, s, pane, key: b.dataset.key });
      if (a.error) say([{ text: a.error }], true);
      // The menu's own-answer row: its words go in the reply box.
      if (a.write) document.getElementById("line")?.focus();
      if (b.dataset.key === "close" && !a.error) { location.hash = href("f", p, s); return; }
      setTimeout(() => render(false, true), 400);
    }
  } finally {
    b.disabled = false;
    const quiz = b.closest(".quiz");
    if (quiz) quizShow(quiz, Number(quiz.dataset.at));
  }
});

// The way the ▾ beside the reply picked to send it, for the submit it starts.
let sendHow = null;
document.addEventListener("click", (e) => {
  const b = e.target.closest("button[data-send-how]");
  if (!b) return;
  sendHow = b.dataset.sendHow;
  b.closest("details")?.removeAttribute("open");
  document.getElementById("say")?.requestSubmit();
});

// Words of a reply given back, ahead of those written since.
function giveBack(words) {
  const line = document.getElementById("line");
  if (!line) return;
  line.value = line.value.trim() ? `${words}\n\n${line.value}` : words;
  fit(line);
}

document.addEventListener("submit", async (e) => {
  if (e.target.id === "newf") {
    e.preventDefault();
    return startFeature(e.target);
  }
  if (e.target.id === "homenf" || e.target.id === "homef") {
    e.preventDefault();
    return e.target.id === "homenf" ? homeLook(e.target) : homeStart(e.target);
  }
  if (e.target.id === "homeurl") return e.preventDefault();
  if (e.target.id === "addf" || e.target.id === "clonef") {
    e.preventDefault();
    return addProject(e.target);
  }
  if (e.target.id !== "say") return;
  e.preventDefault();
  const line = document.getElementById("line");
  const files = attachedHere();
  if (!line.value.trim() && !files.length) return;
  const [, p, s, pane] = here();
  document.getElementById("slash").hidden = true;
  // A bare /model or /effort opens that list, as a tap on its button does (Claude, Cursor).
  const bare = { "/model": "model", "/effort": "effort" }[line.value.trim()];
  const opens = bare && !files.length && document.querySelector(`button[data-list="${bare}"]`);
  if (opens) {
    line.value = "";
    fit(line);
    opens.click();
    return;
  }
  // A reply waiting for the compact goes first: this one would join its turn.
  if (bar.dataset.held) return say([{ text: "A reply waits for the compact; × takes it back" }], true);
  // The files' paths go after the words: the agent reads each from its path.
  const text = [line.value.trim(), ...files.map((f) => f.path)].filter(Boolean).join(" ");
  // Past the limit Send compacts first, a command never; the ▾ picks the other way.
  const how = sendHow;
  sendHow = null;
  const compact = how ? how === "compact" : !!bar.dataset.compactFirst && !text.startsWith("/");
  const a = await post("/api/agent", compact ? { p, s, pane, text, compact_send: "1" } : { p, s, pane, text });
  if (compact && !a.error) say([{ text: "Compacting, then sending your reply" }]);
  if (a.error) say([{ text: a.error }], true);
  else {
    line.value = "";
    files.length = 0;
    filesShow();
    fit(line);
    // Spent: the next read brings the agent's next one.
    const sug = document.getElementById("suggest");
    if (sug) sug.dataset.text = "";
    suggestShow();
  }
  setTimeout(() => render(false, true), 600);
});

// Files for the agent, attached to the reply: gerdr saves each, and its
// path goes after the reply's words, which the agent reads it from. A
// photo is scaled down to a JPEG here first. Each page's files stay till
// sent, its chips over the reply box; a press on one takes it off.
const PIC_SIDE = 2048;
const FILE_MOST = 20 * 1024 * 1024;
const attachedBy = {};
const attachedHere = () => (attachedBy[location.hash] ??= []);
function filesShow() {
  const box = document.getElementById("files");
  if (!box) return;
  const files = attachedHere();
  box.hidden = !files.length;
  box.innerHTML = files.map((f, i) =>
    `<button type="button" class="chip" data-unattach="${i}" aria-label="Take ${esc(f.name)} off the reply">${esc(f.name)} <span aria-hidden="true">×</span></button>`).join("");
}
async function scaled(file) {
  try {
    const bitmap = await createImageBitmap(file);
    const scale = Math.min(1, PIC_SIDE / Math.max(bitmap.width, bitmap.height));
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [Math.round(bitmap.width * scale), Math.round(bitmap.height * scale)];
    canvas.getContext("2d").drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    return await new Promise((done) => canvas.toBlob(done, "image/jpeg", 0.85));
  } catch {
    return null;
  }
}
async function addFile(file) {
  if (!file) return;
  const files = attachedHere();
  let [blob, name] = [file, file.name || "file"];
  // A photo the browser can draw goes as a JPEG; one it can't, as it is.
  if (file.type.startsWith("image/") && file.type !== "image/gif" && file.type !== "image/svg+xml") {
    const jpeg = await scaled(file);
    if (jpeg) [blob, name] = [jpeg, `${name.replace(/\.[^.]*$/, "") || "image"}.jpg`];
  }
  if (blob.size > FILE_MOST) return say([{ text: `${name} is too big to send, over 20 MB` }], true);
  let a;
  try {
    const res = await fetch(`/api/file?name=${encodeURIComponent(name)}`, { method: "POST", headers: { "Content-Type": "application/octet-stream", "X-Gerdr": "phone" }, body: blob });
    a = await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
  } catch {
    a = { error: "Can't reach gerdr" };
  }
  if (a.error) return say([{ text: a.error }], true);
  files.push({ name, path: a.path });
  filesShow();
}
document.addEventListener("click", (e) => {
  if (e.target.closest?.("#attach")) document.getElementById("attachFile")?.click();
  const chip = e.target.closest?.("[data-unattach]");
  if (chip) {
    attachedHere().splice(Number(chip.dataset.unattach), 1);
    filesShow();
    document.getElementById("line")?.focus();
  }
});
document.addEventListener("change", async (e) => {
  if (e.target.id !== "attachFile") return;
  const picked = [...(e.target.files || [])];
  e.target.value = "";
  for (const file of picked) await addFile(file);
});
document.addEventListener("paste", async (e) => {
  if (e.target.id !== "line") return;
  const pasted = [...(e.clipboardData?.files || [])];
  if (!pasted.length) return;
  e.preventDefault();
  for (const file of pasted) await addFile(file);
});

// A box grows with what is written in it, up to five rows, then scrolls:
// a shade along its top or bottom edge says there is more that way. Enter
// in it breaks the line; its button sends.
const ROWS = 5;
function fit(box) {
  const cs = getComputedStyle(box);
  const px = (k) => parseFloat(cs[k]) || 0;
  const edges = px("paddingTop") + px("paddingBottom") + px("borderTopWidth") + px("borderBottomWidth");
  box.style.height = "auto";
  const most = px("lineHeight") * ROWS + edges;
  box.style.height = `${Math.min(box.scrollHeight + px("borderTopWidth") + px("borderBottomWidth"), most)}px`;
  shade(box);
}
function shade(box) {
  // Typing scrolls the caret's line into view, not the padding past it: a
  // padding out of view hides no text.
  const cs = getComputedStyle(box);
  const [top, bottom] = [parseFloat(cs.paddingTop) || 0, parseFloat(cs.paddingBottom) || 0];
  box.classList.toggle("more-above", box.scrollTop > top + 1);
  box.classList.toggle("more-below", box.scrollTop + box.clientHeight < box.scrollHeight - bottom - 1);
}
document.addEventListener("input", (e) => { if (e.target.matches("textarea")) fit(e.target); });

// The `/` menu over the reply box, as on gerdr's chat: the agent's
// commands, read once per pane, those that start with what follows the `/`
// first, then those that hold it. A tap fills one in, to send or add to.
const commandsOf = new Map();
async function slashMenu(box) {
  const menu = document.getElementById("slash");
  const typed = /^\/(\S*)$/.exec(box.value);
  if (!menu) return;
  if (!typed) { menu.hidden = true; return; }
  const [, p, s, pane] = here();
  if (!commandsOf.has(pane)) {
    commandsOf.set(pane, get(`/api/commands?${q({ p, s, pane })}`)
      .catch(() => { commandsOf.delete(pane); return []; }));
  }
  const all = await commandsOf.get(pane);
  // Typed on meanwhile: that key's own read shows the menu.
  if (box.value !== typed[0]) return;
  const t = typed[1].toLowerCase();
  const starts = all.filter((c) => c.name.toLowerCase().startsWith(t));
  const holds = all.filter((c) => !starts.includes(c) && c.name.toLowerCase().includes(t));
  const shown = [...starts, ...holds].slice(0, 8);
  menu.innerHTML = shown.map((c) => `<li><button type="button" data-command="${esc(c.line)}">
    <b>${esc(c.line)}</b>${c.hint ? ` <span class="quiet">${esc(c.hint)}</span>` : ""}
    ${c.about ? `<span class="about small quiet">${esc(c.about)}</span>` : ""}</button></li>`).join("");
  menu.hidden = !shown.length;
}
document.addEventListener("input", (e) => { if (e.target.id === "line") { slashMenu(e.target); suggestShow(); } });

// What Claude Code suggests saying next, as on gerdr's chat: over the empty
// reply box; a tap fills it in, to send or change.
function suggestShow() {
  const b = document.getElementById("suggest");
  const line = document.getElementById("line");
  if (b && line) b.hidden = !b.dataset.text || !!line.value;
}
document.addEventListener("click", (e) => {
  const b = e.target.closest?.("#suggest");
  if (!b) return;
  const line = document.getElementById("line");
  line.value = b.dataset.text;
  fit(line);
  line.focus();
  suggestShow();
});
// A tap on a command keeps the keyboard up.
document.addEventListener("pointerdown", (e) => { if (e.target.closest?.("[data-command]")) e.preventDefault(); });
document.addEventListener("click", (e) => {
  const b = e.target.closest?.("[data-command]");
  if (!b) return;
  const line = document.getElementById("line");
  line.value = `${b.dataset.command} `;
  fit(line);
  line.focus();
  document.getElementById("slash").hidden = true;
});
document.addEventListener("scroll", (e) => { if (e.target.matches?.("textarea")) shade(e.target); }, true);
// The page's end stays clear of the bar as its box grows. A pane's page
// at its end stays there: the bar is measured only after it first shows.
new ResizeObserver(() => {
  const atEnd = window.innerHeight + window.scrollY >= document.body.scrollHeight - 40;
  document.body.style.setProperty("--bar-h", `${bar.offsetHeight}px`);
  if (atEnd && here()[0] === "pane") window.scrollTo(0, document.body.scrollHeight);
  endButton();
}).observe(bar);
// The bar sits on the keyboard, not behind it: iOS Safari and Android
// Chrome keep the page's height under the keyboard and only show less of it.
function onKeyboard() {
  const vv = window.visualViewport;
  const zoomed = vv.scale > 1.01;
  const under = zoomed ? 0 : Math.max(0, innerHeight - vv.height - vv.offsetTop);
  bar.style.bottom = `${under}px`;
  // The head stays in sight too: the page pans under the keyboard.
  document.querySelector("header").style.top = `${zoomed ? 0 : vv.offsetTop}px`;
  bar.classList.toggle("on-keyboard", under > 0);
  document.body.style.setProperty("--kb", `${under}px`);
  document.body.style.setProperty("--seen-h", `${zoomed ? innerHeight : vv.height}px`);
}
window.visualViewport?.addEventListener("resize", onKeyboard);
window.visualViewport?.addEventListener("scroll", onKeyboard);

function endButton() {
  const below = document.body.scrollHeight - window.innerHeight - window.scrollY;
  toEnd.hidden = !["pane", "run"].includes(here()[0]) || below < 120;
  saidBar(below);
}

// The user's words in a pane's output, oldest first, each by a range on
// its first letter: the last one scrolled under the head shows on top
// (#said) while the page is scrolled up from its end, as Claude Code does.
let saids = [];
let saidKey = "";
const saidEl = document.getElementById("said");
const saidWords = saidEl.querySelector("span");
// How far #said has slid up under the head, and where the page was last:
// scrolling down slides it away, scrolling up brings it back.
let saidHid = 0;
let saidY = window.scrollY;
const headEl = document.querySelector("header");

// Each of `said` (what the transcript says the user wrote) is found by its
// first words, newest first, each before the one found after it.
function findSaid(said) {
  saids = [];
  const term = main.querySelector(".term, .chat");
  if (!term || !said.length) return;
  const nodes = [];
  let all = "";
  const walk = document.createTreeWalker(term, NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) { nodes.push([n, all.length]); all += n.data; }
  let bound = all.length;
  for (const text of [...said].reverse()) {
    if (bound < 0) break;
    // A TUI wraps and pads lines: only the first words of its first line.
    const first = text.split("\n").map((l) => l.trim()).find(Boolean) || "";
    const needle = first.split("  ")[0].slice(0, 24);
    if (needle.length < 3) continue;
    const at = all.lastIndexOf(needle, bound);
    if (at < 0) continue;
    bound = at - 1;
    const [node, from] = nodes.findLast(([, from]) => from <= at);
    const range = document.createRange();
    range.setStart(node, at - from);
    range.setEnd(node, Math.min(node.data.length, at - from + 1));
    saids.unshift({ range, text: text.trim() });
  }
}

function saidBar(below) {
  const head = headEl.getBoundingClientRect().bottom;
  let last = null;
  let next = null;
  if (here()[0] === "pane" && below >= 120) {
    for (const s of saids) {
      const top = s.range.getBoundingClientRect().top;
      if (top >= head) { next = top; break; }
      last = s;
    }
  }
  saidEl.said = last;
  const moved = window.scrollY - saidY;
  saidY = window.scrollY;
  if (last) {
    saidEl.style.top = `${head}px`;
    if (saidWords.textContent !== last.text) saidWords.textContent = last.text;
    saidEl.hidden = false;
  }
  // Up, it comes back from all of it shown, so at once.
  const full = last ? saidEl.offsetHeight : 0;
  saidHid = moved > 0 ? Math.min(1e6, saidHid + moved) : Math.max(0, Math.min(full, saidHid) + moved);
  if (last) {
    saidEl.style.transform = `translateY(${-saidHid}px)`;
    saidEl.style.clipPath = `inset(${saidHid}px 0 0 0)`;
  }
  // Not over the user's next words, starting under it; nor slid all away.
  const bottom = saidEl.getBoundingClientRect().bottom;
  saidEl.hidden = !last || (next !== null && next < bottom) || bottom <= head;
}
saidEl.addEventListener("click", () => {
  const s = saidEl.said;
  if (!s) return;
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const head = headEl.getBoundingClientRect().bottom;
  const top = s.range.getBoundingClientRect().top + window.scrollY - head - 8;
  window.scrollTo({ top, behavior: still ? "auto" : "smooth" });
});
toEnd.addEventListener("click", () => {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  window.scrollTo({ top: document.body.scrollHeight, behavior: still ? "auto" : "smooth" });
});
window.addEventListener("scroll", endButton, { passive: true });

// At the top of a pane's output, read more of it; back at its end, only
// its last lines again.
window.addEventListener("scroll", async () => {
  if (depth.at && window.innerHeight + window.scrollY >= document.body.scrollHeight - 40) depth.at = 0;
  if (window.scrollY > 80 || !depth.more || depth.loading || here()[0] !== "pane") return;
  depth.loading = true;
  depth.at += 1;
  try { await render(false, true, true); } finally { depth.loading = false; }
}, { passive: true });

// Another page: the reply bar goes with the pane it was for, and a pane
// shown again starts from its last lines.
window.addEventListener("hashchange", () => {
  bar.innerHTML = "";
  bar.hidden = true;
  document.body.classList.remove("with-bar");
  barFor = null;
  depth.pane = "";
  saids = [];
  saidKey = "";
  render(true);
  sideRender();
});
// Hidden, the stream closes: the server's link to the flow may go.
document.addEventListener("visibilitychange", () => {
  if (document.hidden) return unlisten();
  listen();
  render(false);
  sideLoop();
});

// Keys for the main moves, never while typing in a field: features up and
// down (the sidebar's, else the list's), Enter opens the one in focus, the
// stages left and right, Esc closes a menu (a sheet closes itself), and ?
// lists them. Buttons have none: they show their labels only.
const KEYS_HELP = [
  ["j  ↓", "Go to the next feature"],
  ["k  ↑", "Go to the previous feature"],
  ["Enter", "Open the feature"],
  ["←  →", "Go to the stage before or after"],
  ["p", "Pick a project"],
  ["g", "Show the project's git"],
  ["Esc", "Close the sheet, drawer or menu"],
  ["?", "Show these keys"],
];
// What a key does, from plain facts: a move, or nothing. ↑ and ↓ move only
// from a feature's card, so they still scroll the page; ← and → don't move
// from a block that scrolls sideways (code, a diff, a table): it scrolls.
function keyMove({ key, mods, typing, onCard, inWide }) {
  if (mods || typing) return null;
  switch (key) {
    case "j": return "next";
    case "k": return "prev";
    case "ArrowDown": return onCard ? "next" : null;
    case "ArrowUp": return onCard ? "prev" : null;
    case "ArrowLeft": return inWide ? null : "stage-before";
    case "ArrowRight": return inWide ? null : "stage-after";
    case "Escape": return "close";
    case "?": return "help";
    case "p": return "projects";
    case "g": return "git";
    default: return null;
  }
}
const cardsHere = () => [...(wide() ? side : main).querySelectorAll(".card[data-key]")];
function keysSheet() {
  sheet.innerHTML = `<form method="dialog"><h3 class="ask">Keys</h3><dl class="keys-help">${KEYS_HELP.map(([k, what]) =>
    `<dt>${esc(k)}</dt><dd>${esc(what)}</dd>`).join("")}</dl>
    <div class="buttons"><button class="primary" value="">Close</button></div></form>`;
  sheet.showModal();
}
document.getElementById("keysBtn").addEventListener("click", keysSheet);
// The browser scrolls with the arrows what was pressed last, focused or not.
let lastPressed = null;
document.addEventListener("pointerdown", (e) => { lastPressed = e.target; }, true);
function inSideScroll(el) {
  for (; el && el !== document.body; el = el.parentElement) {
    const x = getComputedStyle(el).overflowX;
    if ((x === "auto" || x === "scroll") && el.scrollWidth > el.clientWidth) return true;
  }
  return false;
}
document.addEventListener("keydown", (e) => {
  if (sheet.open || drawer.open || e.defaultPrevented) return;
  const move = keyMove({
    key: e.key,
    mods: e.ctrlKey || e.metaKey || e.altKey,
    typing: !!e.target.closest?.("input:not([type=checkbox]):not([type=radio]), textarea, select, [contenteditable]"),
    onCard: !!e.target.closest?.(".card[data-key]"),
    inWide: inSideScroll(e.target === document.body ? lastPressed : e.target),
  });
  if (!move) return;
  if (move === "help") { e.preventDefault(); return keysSheet(); }
  if (move === "projects") { e.preventDefault(); return projectPicker(); }
  if (move === "git") { e.preventDefault(); return gitDrawer(); }
  if (move === "close") {
    const open = document.querySelectorAll("details.menu[open]");
    open.forEach((m) => m.removeAttribute("open"));
    return;
  }
  if (move === "next" || move === "prev") {
    const cards = cardsHere();
    if (!cards.length) return;
    e.preventDefault();
    const at = cards.indexOf(e.target.closest?.(".card[data-key]") ?? cards.find((c) => c.classList.contains("here")));
    const to = at < 0 ? (move === "next" ? 0 : cards.length - 1)
      : Math.max(0, Math.min(cards.length - 1, at + (move === "next" ? 1 : -1)));
    cards[to].focus();
    cards[to].scrollIntoView({ block: "nearest" });
    return;
  }
  const nodes = [...main.querySelectorAll(".rail .node")];
  const at = nodes.findIndex((n) => n.classList.contains("selected"));
  const to = nodes[at + (move === "stage-after" ? 1 : -1)];
  if (at < 0 || !to) return;
  e.preventDefault();
  location.hash = to.getAttribute("href");
});

listen();
render(true);
sideLoop();
