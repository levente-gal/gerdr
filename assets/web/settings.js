// A Settings tab's presses (ADR 0027). The server draws the page, and what
// it was drawn from is in `#set-data`; this asks what a press asks (its
// menu, its text, gerdr's question back), sends it to
// `/p/<project>/settings?do=…` and says what gerdr said. The page itself
// comes back by its event stream.
import { say, sheet } from "/feature.js";

const HEADERS = { "Content-Type": "application/json", "Datastar-Request": "true" };
const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const tab = () => document.querySelector(".settings");
const read = () => {
  try { return JSON.parse(document.getElementById("set-data")?.textContent || "null"); } catch { return null; }
};

async function post(what, body) {
  const t = tab();
  if (!t) return { error: "The settings' page is gone" };
  try {
    const res = await fetch(`/p/${encodeURIComponent(t.dataset.project)}/settings?do=${what}`,
      { method: "POST", headers: HEADERS, body: JSON.stringify(body) });
    return await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
  } catch {
    return { error: "Can't reach gerdr" };
  }
}

// Ask gerdr to do it; a question it asks back is asked here and it is sent
// again. The answer, or null when the question was turned down.
async function ask(what, body) {
  let a = await post(what, body);
  while (a.asks) {
    if (!(await sheet({ title: a.asks.title, body: a.asks.body, go: a.asks.go || "Go" }))) return null;
    a = await post(what, { ...body, ...a.asks.with, confirm: true });
  }
  if (a.error) say([{ text: a.error }], true);
  else say(a.said?.length ? a.said : [{ text: "Done", level: "success" }]);
  return a;
}

// The menu of a setting's row in the page's #ask: what was picked, by its
// place, or null.
function menu(r) {
  const box = document.getElementById("ask");
  const offers = r.menu.map((m, i) => m.note ? `<p class="caption">${esc(m.label)}</p>`
    : `<button type="button" value="${i}">${esc(m.label)}</button>`).join("");
  box.innerHTML = `<div class="ask" role="dialog" aria-modal="true" aria-labelledby="ask-title">
    <h2 id="ask-title">${esc(r.ask)}</h2><div class="offers">${offers}</div>
    <div class="buttons"><button type="button" value="">Cancel</button></div></div>`;
  box.querySelector(".offers button")?.focus();
  return new Promise((done) => {
    const end = (v) => { box.replaceChildren(); done(v); };
    box.firstChild.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (b) end(b.value === "" ? null : Number(b.value));
    });
    box.firstChild.addEventListener("keydown", (e) => { if (e.key === "Escape") end(null); });
  });
}

// Compare: the shared file against what porting all that differs makes of
// it, only read.
function compare(c) {
  const box = document.getElementById("ask");
  const sign = (l) => l[0] === "+" ? "a" : l[0] === "-" ? "r" : "";
  const body = c.error ? `<p class="error">${esc(c.error)}</p>`
    : !c.lines.some((l) => !l.startsWith("  ")) ? `<p class="quiet">Your project is as its shared file says.</p>`
    : `<table class="diff">${c.lines.map((l) => `<tr class="${sign(l)}"><td class="code"><span class="sign">${
      esc(l[0])}</span>${esc(l.slice(2))}</td></tr>`).join("")}</table>`;
  box.innerHTML = `<div class="ask wide" role="dialog" aria-modal="true" aria-labelledby="ask-title">
    <h2 id="ask-title">${esc(c.title)}</h2>${body}<div class="buttons"><button type="button">Close</button></div></div>`;
  const close = box.querySelector("button");
  close.focus();
  close.addEventListener("click", () => box.replaceChildren());
  box.firstChild.addEventListener("keydown", (e) => { if (e.key === "Escape") box.replaceChildren(); });
}

// A setting's button: one of its choices, its field, or its menu, then what
// was picked there. With a field and nothing else, its menu is the field.
// It works on the settings as they showed: `base` is their stamp, and gerdr
// refuses a change made on others.
async function setting(b, d) {
  const { setting: key, how } = b.dataset;
  const [page, at, part] = key.split(".").map(Number);
  const row = d.pages[page].rows[at];
  const r = part === undefined ? row : row.parts[part];
  let body = { base: d.stamp, item: r.item };
  let m = {};
  if (r.choices?.[how] !== undefined) {
    // The one picked already stays.
    if (Number(how) === r.on) return;
    body.choice = [Number(how), r.choices[how]];
  } else {
    const field = r.menu.findIndex((x) => x.edit);
    const i = field >= 0 && (how === "edit" || r.menu.length === 1) ? field : await menu(r);
    if (i === null) return;
    m = r.menu[i];
    body.pick = [i, m.label];
  }
  if (m.edit) {
    const title = m.label === "Add…" || m.label === "Edit…" ? r.ask : m.label;
    // Several lines stay so; one line takes none.
    const text = await sheet({ title, field: true, value: m.text, hint: m.hint, go: "Save", keep: m.text.includes("\n") });
    if (text === null || (!text && !m.text)) return;
    body = { base: d.stamp, item: m.edit, text };
  }
  const a = await ask("settings", body);
  // One of several ticked: its menu again, once the page is drawn anew.
  if (a?.again) setTimeout(() => document.querySelector(`[data-setting="${key}"][data-how="${how}"]`)?.click(), 300);
}

document.addEventListener("click", async (e) => {
  if (!tab()) return;
  // What gerdr said's button: Undo.
  const flow = e.target.closest("#said button[data-flow]");
  if (flow) {
    const a = await post("button", { button: JSON.parse(flow.dataset.flow) });
    say(a.error ? [{ text: a.error }] : a.said || [], !!a.error);
    return;
  }
  const b = e.target.closest("button[data-setting], button[data-compare], button[data-project], button[data-missing]");
  if (!b) return;
  const d = read();
  if (b.dataset.setting && d) return setting(b, d);
  if (b.dataset.compare !== undefined && d) return compare(d.compare);
  if (b.dataset.missing) {
    b.disabled = true;
    await ask("missing", { what: b.dataset.missing });
    b.disabled = false;
    return;
  }
  if (b.dataset.project === "rename") {
    const was = b.dataset.name;
    const name = await sheet({ title: "Rename the project", field: true, value: was, go: "Rename" });
    if (!name || name === was) return;
    const a = await ask("project-rename", { name });
    // shortcut: the header is drawn once, so other pages show the new name on their next load.
    if (a && !a.error) {
      document.querySelector("header h1").textContent = name;
      document.title = `${name} · gerdr`;
    }
  } else if (b.dataset.project === "forget") {
    const a = await ask("project-forget", {});
    if (a && !a.error) location.assign("/");
  }
});
