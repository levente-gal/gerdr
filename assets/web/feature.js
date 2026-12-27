// A feature tab's presses (ADR 0027). The server draws the page; this asks
// what a press asks first (its confirm, its text, the Ship sheet), sends it
// to `/p/<project>/feature?do=…` and says what gerdr said under the header.
// The page itself comes back by its event stream.
const HEADERS = { "Content-Type": "application/json", "Datastar-Request": "true" };
// Not the tab strip's `.tab.feature`: the page, which names its feature.
const feature = () => document.querySelector(".feature[data-slug]");

async function post(what, body) {
  const f = feature();
  if (!f) return { error: "The feature's page is gone" };
  const url = `/p/${encodeURIComponent(f.dataset.project)}/feature?do=${what}`;
  try {
    const res = await fetch(url, { method: "POST", headers: HEADERS, body: JSON.stringify({ s: f.dataset.slug, ...body }) });
    return await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
  } catch {
    return { error: "Can't reach gerdr" };
  }
}

const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

// What gerdr said, under the header; a line's button (Undo…) presses there.
export function say(lines, bad) {
  const said = document.getElementById("said");
  if (!said || !lines.length) return;
  const level = (l) => l.level || (bad ? "error" : "info");
  const button = (b) => !b ? "" : b.href
    ? ` <a class="button" href="${esc(b.href)}">${esc(b.label)}</a>`
    : ` <button type="button" data-flow="${esc(JSON.stringify(b.flow))}">${esc(b.label)}</button>`;
  said.innerHTML = lines.map((l) => `<p class="said ${esc(level(l))}" role="status">${esc(l.text)}${button(l.button)}</p>`).join("");
}

// What goes on unanswered, counted down each second in every
// `[data-due]` (unix seconds) line: "A fresh agent in 1:42, unanswered".
function countdowns() {
  const now = Date.now() / 1000;
  document.querySelectorAll("[data-due]").forEach((p) => {
    const left = Math.max(0, Math.ceil(Number(p.dataset.due) - now));
    const what = p.dataset.what.charAt(0).toUpperCase() + p.dataset.what.slice(1);
    p.textContent = `${what} in ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}, unanswered`;
  });
}
setInterval(countdowns, 1000);

// A question in the page's #ask: its answer, true or "other" (or the text
// written, with `field`), null on Cancel or Escape. With `wait` ({secs,
// other}), unanswered that long it answers itself, as the desktop's does:
// "late" or "late-other".
export function sheet({ title, body, go, loses, other, field, label, keep, hint, value = "", wait }) {
  const ask = document.getElementById("ask");
  const due = wait && wait.secs > 0 && (!wait.other || other) ? Date.now() / 1000 + wait.secs : null;
  const what = due && (wait.other ? other : go);
  ask.innerHTML = `<form class="ask" role="dialog" aria-modal="true" aria-labelledby="ask-title">
    <h2 id="ask-title">${esc(title)}</h2>${body ? `<p class="ask-body">${esc(body)}</p>` : ""}
    ${due ? `<p class="ask-wait" data-due="${due}" data-what="${esc(what)}"></p>` : ""}
    ${field ? `<label for="sheet-text">${esc(label || title)}</label><textarea id="sheet-text" rows="${keep ? 6 : 2}">${esc(value)}</textarea>${hint ? `<p class="quiet small">${esc(hint)}</p>` : ""}` : ""}
    <div class="buttons"><button type="button" value="">Cancel</button>${other ? `<button type="button" value="other">${esc(other)}</button>` : ""}<button class="go${loses ? " loses" : ""}" value="ok">${esc(go)}</button></div></form>`;
  const form = ask.querySelector("form");
  const box = form.querySelector("textarea");
  (box || form.querySelector(".go")).focus();
  countdowns();
  return new Promise((done) => {
    let timer;
    const end = (v) => { clearTimeout(timer); ask.replaceChildren(); done(v); };
    if (due) timer = setTimeout(() => end(wait.other ? "late-other" : "late"), wait.secs * 1000);
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      if (!box) return end(true);
      end(keep ? box.value.trim() : box.value.replace(/\s*\n\s*/g, " ").trim());
    });
    form.addEventListener("click", (e) => {
      const b = e.target.closest("button[type=button]");
      if (b) end(b.value === "other" ? "other" : null);
    });
    form.addEventListener("keydown", (e) => {
      if (e.key === "Escape") end(null);
      else if (e.key === "Enter" && !e.shiftKey && box && !keep) { e.preventDefault(); form.requestSubmit(); }
    });
  });
}

// Ask gerdr to do it; what it asks back is asked here and sent again.
// True when it went.
async function ask(what, body) {
  let answer = await post(what, body);
  // The Ship sheet: its steps, and the squash's commit message to edit.
  if (answer.ship) {
    const sh = answer.ship;
    say(answer.said || []);
    const args = { title: sh.title, body: sh.body, go: sh.go };
    const message = sh.message == null ? ""
      : await sheet({ ...args, field: true, label: sh.field, keep: true, value: sh.message });
    if (message === null || (sh.message == null && !(await sheet(args)))) return false;
    answer = await post("ship", { asked: sh.asked, message });
  }
  while (answer.asks) {
    const a = answer.asks;
    const picked = await sheet({ title: a.title, body: a.body, go: a.go || "Go", loses: a.loses, other: a.other, wait: a.wait });
    if (!picked) return false;
    answer = await post(what, { ...body, ...a.with, confirm: true, other: picked === "other" || picked === "late-other", late: String(picked).startsWith("late") });
  }
  if (answer.error) { say([{ text: answer.error }], true); return false; }
  const said = answer.said || [];
  say(said.length ? said : [{ text: "Done", level: "success" }]);
  return true;
}

const pressing = new Set();
document.addEventListener("click", async (e) => {
  // A toast's button, on any page; a Settings tab's are pressed by settings.js.
  const flow = !document.querySelector(".settings") && e.target.closest("#said button[data-flow]");
  if (flow) {
    const button = JSON.parse(flow.dataset.flow);
    const a = feature() ? await post("button", { button }) : await fetch("/home?do=button",
      { method: "POST", headers: HEADERS, body: JSON.stringify({ button }) })
      .then((r) => r.json()).catch(() => ({ error: "Can't reach gerdr" }));
    say(a.error ? [{ text: a.error }] : a.said || [], !!a.error);
    return;
  }
  const b = e.target.closest(".feature button[data-press], .feature button[data-sendback], .feature button[data-removal]");
  if (!b || b.disabled) return;
  b.closest("details.menu")?.removeAttribute("open");
  const f = feature();
  const stage = f.dataset.stage === undefined ? undefined : Number(f.dataset.stage);
  if (b.dataset.removal) {
    await ask(b.dataset.removal, {});
  } else if (b.dataset.sendback !== undefined) {
    const box = document.getElementById("backText");
    if (!box.value.trim() && b.dataset.lines === "0") return say([{ text: "Say what should change" }], true);
    if (await ask("send-back", { text: box.value })) box.value = "";
  } else {
    const id = b.dataset.press;
    const label = b.textContent.trim().replace(/…$/, "");
    let text;
    if (b.dataset.asks !== undefined) {
      // "Model: default…" sets a value: its sheet saves.
      text = await sheet({ title: b.dataset.asks, field: true, value: b.dataset.value || "", go: label.includes(":") ? "Save" : label });
      if (text === null) return;
    }
    if (pressing.has(id)) return;
    pressing.add(id);
    b.disabled = true;
    try { await ask("press", { stage, id, text }); } finally { pressing.delete(id); b.disabled = false; }
  }
});

// A click outside an open ⋯ menu closes it.
document.addEventListener("pointerdown", (e) => {
  document.querySelectorAll(".feature details.menu[open]").forEach((m) => {
    if (!m.contains(e.target)) m.removeAttribute("open");
  });
});

// A doc waiting for review: Approve, Send back, Comment on file, Clear
// review, as its desktop tab has them.
document.addEventListener("click", async (e) => {
  const b = e.target.closest(".feature button[data-docact]");
  if (!b || b.disabled) return;
  const f = b.closest("[data-doc]").dataset.doc;
  const label = b.textContent.trim().replace(/…$/, "");
  b.disabled = true;
  try {
    switch (b.dataset.docact) {
      case "approve": await ask("doc-approve", { f }); break;
      case "back": {
        const text = await sheet({ title: b.dataset.field, field: true, go: label });
        if (text) await ask("send-back", { text });
        break;
      }
      case "file": {
        const text = await sheet({ title: b.dataset.field, field: true, go: label });
        if (text) await ask("doc-comment", { f, op: "file", text });
        break;
      }
      case "clear":
        if (await sheet({ title: b.dataset.ask, go: label })) await ask("doc-comment", { f, op: "clear" });
        break;
    }
  } finally { b.disabled = false; }
});

// A line comment on a doc that takes them: a press on a block, or on a
// code line, comments on its lines; with text selected across blocks, on
// all of theirs. Its buttons edit or delete one. The flow daemon keeps them.
const spanOf = (el) => {
  if (el.dataset.line) return [+el.dataset.line, +el.dataset.line];
  const m = /^(\d+):\d+-(\d+):/.exec(el.dataset.sourcepos || "");
  return m ? [+m[1], +m[2]] : null;
};
document.addEventListener("click", async (e) => {
  const art = e.target.closest(".feature article.takes");
  if (!art) return;
  const d = art.dataset;
  const b = e.target.closest("button[data-comment-edit], button[data-comment-delete]");
  if (b) {
    const edit = b.dataset.commentEdit !== undefined;
    const at = Number(edit ? b.dataset.commentEdit : b.dataset.commentDelete);
    const was = b.closest(".line-comment").dataset.was;
    b.disabled = true;
    try {
      if (edit) {
        const text = await sheet({ title: d.field, field: true, value: was, go: b.textContent.trim().replace(/…$/, "") });
        if (text) await ask("doc-comment", { f: d.doc, op: "edit", at, was, text });
      } else if (await sheet({ title: d.deleteAsk, body: was, go: d.delete })) {
        await ask("doc-comment", { f: d.doc, op: "delete", at, was });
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
    const at = el?.closest("table") || el?.closest("[data-sourcepos]");
    return at && art.contains(at) && at !== art ? at : null;
  };
  const sel = getSelection();
  const ends = sel && !sel.isCollapsed && art.contains(sel.anchorNode) && art.contains(sel.focusNode)
    ? [blockOf(sel.anchorNode), blockOf(sel.focusNode)] : [blockOf(e.target)];
  const marked = ends.filter(Boolean);
  const spans = marked.map(spanOf).filter(Boolean);
  if (!spans.length) return;
  const first = Math.min(...spans.map((x) => x[0]));
  const last = Math.max(...spans.map((x) => x[1]));
  marked.forEach((x) => x.classList.add("picked"));
  try {
    const text = await sheet({ title: d.field, field: true, go: d.add });
    if (text) await ask("doc-comment", { f: d.doc, op: "add", first, last, text });
  } finally { marked.forEach((x) => x.classList.remove("picked")); }
});

// Code review (`?code=1`): the viewed ticks, a folded run unfolded, the
// review's buttons, comments edited or deleted, and a comment on a line
// pressed or on a selection across lines of one file.
document.addEventListener("click", async (e) => {
  const t = e.target;
  const acts = document.querySelector(".feature .review-acts");
  if (!acts) return;
  const w = acts.dataset;
  const v = t.closest("input.viewed");
  if (v) {
    // Its tick comes back with the page, as gerdr has it.
    e.preventDefault();
    v.disabled = true;
    try { await ask("code-review", { op: "viewed", key: v.dataset.key, blob: v.dataset.blob || null, dirty: !!v.dataset.dirty }); }
    finally { v.disabled = false; }
    return;
  }
  const un = t.closest("button[data-unfold]");
  if (un) {
    const id = un.dataset.unfold;
    document.querySelectorAll("tr[data-run]").forEach((r) => { if (r.dataset.run === id) r.hidden = false; });
    un.closest("tr").hidden = true;
    return;
  }
  const file = t.closest(".rfile");
  const edit = t.closest("button[data-rc-edit]"), del = t.closest("button[data-rc-delete]");
  if (edit || del) {
    const was = t.closest(".line-comment").dataset.was;
    if (edit) {
      const text = await sheet({ title: w.field, field: true, value: was, go: edit.textContent.trim().replace(/…$/, "") });
      if (text) await ask("code-review", { op: "edit", at: Number(edit.dataset.rcEdit), was, text });
    } else if (await sheet({ title: w.deleteAsk, body: was, go: w.delete })) {
      await ask("code-review", { op: "delete", at: Number(del.dataset.rcDelete), was });
    }
    return;
  }
  const onFile = t.closest("button[data-rc-file]");
  if (onFile && file) {
    const text = await sheet({ title: w.field, field: true, go: onFile.textContent.trim().replace(/…$/, "") });
    if (text) await ask("code-review", { op: "add", repo: file.dataset.repo, path: file.dataset.path, lines: [], text });
    return;
  }
  const agent = t.closest("button[data-rc-agent]");
  if (agent) return void ask("code-review", { op: "agent", fresh: !!agent.dataset.rcAgent });
  const b = t.closest("button[data-rc]");
  if (b) {
    if (b.disabled) return;
    const label = b.textContent.trim().replace(/…$/, "");
    b.disabled = true;
    try {
      switch (b.dataset.rc) {
        case "approve":
          if (b.title) say([{ text: b.title, level: "warning" }]);
          else if (await sheet({ title: "Approve Code review?", go: "Approve" })) await ask("code-review", { op: "approve" });
          break;
        case "plan":
        case "make":
          if (await sheet({ title: `${label}?`, body: "Your comments go to the Build agent, and leave the review.", go: label }))
            await ask("code-review", { op: "fixes", unplanned: b.dataset.rc === "make" });
          break;
        case "general": {
          const text = await sheet({ title: w.generalField, field: true, go: w.add });
          if (text) await ask("code-review", { op: "add", lines: [], text });
          break;
        }
        case "clear":
          if (await sheet({ title: w.clearAsk, go: label })) await ask("code-review", { op: "clear" });
          break;
      }
    } finally { b.disabled = false; }
    return;
  }
  if (t.closest("a, button, input, .line-comment") || !file) return;
  const rowOf = (n) => (n?.nodeType === 1 ? n : n?.parentElement)?.closest("tr.dl");
  const sel = getSelection();
  const ends = sel && !sel.isCollapsed && file.contains(sel.anchorNode) && file.contains(sel.focusNode)
    ? [rowOf(sel.anchorNode), rowOf(sel.focusNode)] : [rowOf(t)];
  if (!ends[0] || !ends.every(Boolean)) return;
  const rows = [...file.querySelectorAll("tr.dl")];
  const at = ends.map((r) => rows.indexOf(r));
  const i = Math.min(...at), j = Math.max(...at);
  const picked = rows.slice(i, j + 1).filter((r) => !r.hidden);
  const KIND = { a: "added", r: "removed", c: "context" };
  const lines = picked.map((r) => ({ kind: KIND[r.dataset.k], number: Number(r.dataset.number), text: r.dataset.t }));
  picked.forEach((r) => r.classList.add("picked"));
  try {
    const text = await sheet({ title: w.field, field: true, go: w.add });
    if (text) await ask("code-review", { op: "add", repo: file.dataset.repo, path: file.dataset.path, lines, text });
  } finally { picked.forEach((r) => r.classList.remove("picked")); }
});

// What a browser folded or unfolded on a feature's page (its finding cards,
// files, history) is kept for it, per feature: a reload opens them so.
const foldsKey = () => {
  const f = feature();
  return f && `folds/${f.dataset.project}/${f.dataset.slug}`;
};
const foldsRead = (key) => { try { return JSON.parse(localStorage.getItem(key)) || {}; } catch { return {}; } };
document.addEventListener("toggle", (e) => {
  const d = e.target;
  const key = foldsKey();
  if (!key || !d.matches?.(".feature details[id]:not(.menu)")) return;
  const folds = foldsRead(key);
  folds[d.id] = d.open;
  try { localStorage.setItem(key, JSON.stringify(folds)); } catch {}
}, true);
{
  const key = foldsKey();
  if (key) for (const [id, open] of Object.entries(foldsRead(key))) {
    const d = document.getElementById(id);
    if (d?.matches(".feature details")) d.open = open;
  }
}
