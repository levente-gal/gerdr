// The git tab (git_tab.rs): the repositories panel drawn by the server.
// Its clicks and keys are posted there with the commit message as typed;
// what changed comes back on the page's event stream. The message is
// typed here; the panel's own (cleared after a commit) is taken when the
// server says it changed it (data-gen).
import { say, sheet } from "/feature.js";

const host = () => document.querySelector('.git-host');
const root = () => document.getElementById('gitp');
const field = () => document.getElementById('git-field');

function post(ask) {
  const h = host();
  if (!h) return;
  ask.gc = h.dataset.gc;
  const f = field();
  if (f) ask.field = f.value;
  fetch(h.dataset.post, {
    method: 'POST',
    headers: { 'Datastar-Request': 'true', 'Content-Type': 'application/json' },
    body: JSON.stringify(ask),
  }).then((res) => {
    // The server let the tab go: a new page makes it again.
    if (res.status === 404) location.reload();
  });
}

document.addEventListener('click', (e) => {
  const r = root();
  if (!r || !r.contains(e.target)) return;
  const el = e.target.closest('[data-hit]');
  if (!el || el.disabled || el === field()) return;
  e.preventDefault();
  post({
    hit: JSON.parse(el.dataset.hit),
    shift: e.shiftKey,
    ctrl: e.ctrlKey || e.metaKey,
    double: e.detail === 2,
  });
});

document.addEventListener('focusin', (e) => {
  if (e.target === field() && root()?.dataset.fieldFocus !== 'true') post({ hit: 'Field' });
});

let typed;
document.addEventListener('input', (e) => {
  if (e.target !== field()) return;
  clearTimeout(typed);
  typed = setTimeout(() => post({}), 300);
});

// The browser's own, which a page can't take (Ctrl+N: Ctrl+S, then a
// name, creates the branch too).
const BROWSER = new Set(['t', 'w', 'n', 'Tab', 'PageUp', 'PageDown']);
const MODS = new Set(['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock']);

document.addEventListener('keydown', (e) => {
  const r = root();
  if (!r || e.isComposing || MODS.has(e.key) || e.metaKey) return;
  if ((e.ctrlKey && BROWSER.has(e.key)) || e.key === 'F5' || e.key === 'F12') return;
  const f = field();
  const inField = document.activeElement === f;
  if (inField) {
    // Typed here; only chords and Esc reach the panel.
    if (e.key === 'Escape') f.blur();
    else if (!e.ctrlKey && !e.altKey) return;
  } else if (e.target.closest?.('input, textarea, select, [contenteditable]')) {
    return;
  }
  e.preventDefault();
  post({ key: e.key, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey });
});

let gen = null;
let cur = null;
new MutationObserver(() => {
  const r = root();
  if (!r) {
    gen = null;
    return;
  }
  const f = field();
  if (f && r.dataset.gen !== gen) {
    gen = r.dataset.gen;
    f.value = r.dataset.field;
  }
  if (f && r.dataset.fieldFocus === 'true' && document.activeElement !== f) f.focus();
  const at = r.querySelector('.tl.sel');
  const row = r.querySelector('.dr.cur') || r.querySelector('.dr.rfile.sel');
  if (row !== cur) {
    cur = row;
    row?.scrollIntoView({ block: 'nearest' });
  }
  at?.scrollIntoView({ block: 'nearest' });
}).observe(document.body, {
  subtree: true,
  childList: true,
  attributes: true,
  attributeFilter: ['data-gen', 'data-field-focus'],
});

// The name and email git wants to commit: asked by the server when a
// commit failed for want of them; sent as typed on Save.
document.addEventListener('submit', (e) => {
  const form = e.target.closest('#git-identity');
  if (!form) return;
  e.preventDefault();
  const f = form.elements;
  post({ identity: { save: true, name: f.name.value, email: f.email.value, global: f.global.value !== '0' } });
});
document.addEventListener('click', (e) => {
  if (!e.target.closest('[data-identity="cancel"]')) return;
  e.preventDefault();
  post({ identity: { save: false } });
});
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && e.target.closest?.('#git-identity')) post({ identity: { save: false } });
});

// The phone's git tab (shell_repos.rs): pull, push, a new branch, switch
// and commit all, posted to /api/repo; what it asks back is asked here.

async function repoPost(body) {
  try {
    const res = await fetch("/api/repo", {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Gerdr": "phone" },
      body: JSON.stringify(body),
    });
    return await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
  } catch {
    return { error: "Can't reach gerdr" };
  }
}

async function repoDo(el, body) {
  const p = el.closest(".repos-light")?.dataset.p;
  if (!p) return;
  body = { p, ...body };
  el.disabled = true;
  let answer = await repoPost(body);
  if (answer.asks) {
    const a = answer.asks;
    answer = await sheet({ title: a.title, body: a.body, go: a.go }) ? await repoPost({ ...body, confirm: true }) : null;
  }
  el.disabled = false;
  if (!answer) return false;
  if (answer.error) { say([{ text: answer.error }], true); return false; }
  say(answer.said || []);
  // Its commands still run what was checked out before.
  const up = answer.restart || [];
  if (up.length && await sheet({ title: `Restart ${body.r}'s run commands?`,
    body: `${up.map((c) => c.command).join(", ")} still ${up.length === 1 ? "runs" : "run"} what was there before.`, go: "Restart" })) {
    for (const c of up) await fetch(`/p/${encodeURIComponent(p)}/run?what=restart&only=${encodeURIComponent(c.id)}`,
      { method: "POST", headers: { "Datastar-Request": "true" } });
  }
  return true;
}

document.addEventListener("click", async (e) => {
  const b = e.target.closest(".repos-light button[data-repo]");
  if (!b) return;
  const r = b.dataset.r;
  let branch = b.dataset.branch || "";
  if (b.dataset.repo === "create") {
    branch = await sheet({ title: `New branch in ${r}`, field: true, label: "Branch name", go: "Create and switch" });
    if (!branch) return;
  }
  repoDo(b, { r, what: b.dataset.repo, branch });
});

document.addEventListener("submit", async (e) => {
  const form = e.target.closest(".repos-light form[data-commit]");
  if (!form) return;
  e.preventDefault();
  const box = form.querySelector("textarea");
  if (await repoDo(form.querySelector("button"), { r: form.dataset.commit, what: "commit", msg: box.value })) box.value = "";
});
