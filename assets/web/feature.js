// A feature tab's presses (ADR 0027). The server draws the page; this asks
// what a press asks first (its confirm, its text, the Ship sheet), sends it
// to `/p/<project>/feature?do=…` and says what gerdr said under the header.
// The page itself comes back by its event stream.
const HEADERS = { "Content-Type": "application/json", "Datastar-Request": "true" };
const feature = () => document.querySelector(".feature");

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
function say(lines, bad) {
  const said = document.getElementById("said");
  if (!said || !lines.length) return;
  const level = (l) => l.level || (bad ? "error" : "info");
  said.innerHTML = lines.map((l) => `<p class="said ${esc(level(l))}" role="status">${esc(l.text)}${l.button
    ? ` <button type="button" data-flow="${esc(JSON.stringify(l.button.flow))}">${esc(l.button.label)}</button>` : ""}</p>`).join("");
}

// A question in the page's #ask: its answer, true or "other" (or the text
// written, with `field`), null on Cancel or Escape.
function sheet({ title, body, go, other, field, label, keep, value = "" }) {
  const ask = document.getElementById("ask");
  ask.innerHTML = `<form class="ask" role="dialog" aria-modal="true" aria-labelledby="ask-title">
    <h2 id="ask-title">${esc(title)}</h2>${body ? `<p class="ask-body">${esc(body)}</p>` : ""}
    ${field ? `<label for="sheet-text">${esc(label || title)}</label><textarea id="sheet-text" rows="${keep ? 6 : 2}">${esc(value)}</textarea>` : ""}
    <div class="buttons"><button type="button" value="">Cancel</button>${other ? `<button type="button" value="other">${esc(other)}</button>` : ""}<button class="go" value="ok">${esc(go)}</button></div></form>`;
  const form = ask.querySelector("form");
  const box = form.querySelector("textarea");
  (box || form.querySelector(".go")).focus();
  return new Promise((done) => {
    const end = (v) => { ask.replaceChildren(); done(v); };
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
    const picked = await sheet({ title: a.title, body: a.body, go: a.go || "Go", other: a.other });
    if (!picked) return false;
    answer = await post(what, { ...body, ...a.with, confirm: true, other: picked === "other" });
  }
  if (answer.error) { say([{ text: answer.error }], true); return false; }
  const said = answer.said || [];
  say(said.length ? said : [{ text: "Done", level: "success" }]);
  return true;
}

const pressing = new Set();
document.addEventListener("click", async (e) => {
  const flow = e.target.closest("#said button[data-flow]");
  if (flow) {
    const a = await post("button", { button: JSON.parse(flow.dataset.flow) });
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
    } else if (!b.classList.contains("quiet-press")) {
      const title = document.querySelector("#tabs [aria-current=page]")?.title || "";
      if (!(await sheet({ title: `${label}?`, body: title, go: label }))) return;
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
