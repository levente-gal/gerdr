// The desktop's keys on a wide page (shell.rs WEB_ACTIONS): the prefix,
// then an action's key, both as the config file has them (data-keys).
// Taken before the page's own keys, in fields too.
import { say } from "/feature.js";

const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const data = (name) => { try { return JSON.parse(document.body.dataset[name] || "null"); } catch { return null; } };
const MODS = new Set(["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock"]);
// The key as pressed, Ctrl as `ctrl` says.
const is = (k, e, ctrl = e.ctrlKey) =>
  k && k.code === e.code && k.ctrl === ctrl && k.alt === e.altKey && k.shift === e.shiftKey;
const current = (links) => links.findIndex((a) => a.getAttribute("aria-current") === "page");
const go = (a) => a && location.assign(a.href);
const tell = (text) => say([{ text }]);

let armed = false;
const arm = (on, keys) => {
  armed = on;
  document.body.toggleAttribute("data-armed", on);
  if (on) document.body.dataset.armed = `${keys.prefix.label} … (? for the keys, Esc to cancel)`;
};

window.addEventListener("keydown", (e) => {
  if (e.isComposing || MODS.has(e.key) || e.metaKey) return;
  const keys = data("keys");
  if (!keys?.prefix) return;
  if (!armed && !is(keys.prefix, e)) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  if (!armed) return arm(true, keys);
  arm(false, keys);
  if (e.key === "Escape") return;
  // Ctrl may still be held from the prefix.
  const key = keys.keys.find((k) => is(k, e)) || (e.ctrlKey && keys.keys.find((k) => is(k, e, false)));
  if (key) run(key.action, keys);
}, true);

function step(links, by) {
  if (!links.length) return false;
  const at = current(links);
  const to = at < 0 ? (by > 0 ? 0 : links.length - 1) : (at + by + links.length) % links.length;
  if (to !== at) go(links[to]);
  return true;
}

function run(action, keys) {
  // A feature's tab on its page, Run, then each tab open.
  const tabs = [...document.querySelectorAll("#tabs > a.tab, #tabs > span.tab > a")];
  const spaces = [...document.querySelectorAll("#side li.space a.space-link")];
  const n = action.match(/^go-to-tab-(\d)$/);
  if (n) return tabs[n[1] - 1] ? go(tabs[n[1] - 1]) : tell(`There's no tab ${n[1]}`);
  switch (action) {
    case "next-tab": return step(tabs, 1);
    case "previous-tab": return step(tabs, -1);
    case "close-tab": {
      const close = document.querySelector("#tabs > span.tab.on button.close");
      return close ? close.click() : tell("Run stays open");
    }
    case "next-workspace": return step(spaces, 1) || tell("No workspaces");
    case "previous-workspace": return step(spaces, -1) || tell("No workspaces");
    case "go-back": return history.back();
    case "go-forward": return history.forward();
    case "repos":
    case "project-settings":
    case "new-feature": {
      const to = data("go")?.[action];
      return to && location.assign(to);
    }
    case "features": {
      const first = document.querySelector("#side .features .card a.name");
      if (!first) return tell("No open features");
      document.querySelector('#side [data-fold-toggle="features"][aria-expanded="false"]')?.click();
      return first.focus();
    }
    case "shortcuts": return help(keys);
  }
}

// The keys, as the desktop's help lists them; Esc or Close puts it away.
function help(keys) {
  const ask = document.getElementById("ask");
  if (ask.querySelector(".keys-help")) return ask.replaceChildren();
  const rows = keys.keys.map((k) =>
    `<tr><td><kbd>${esc(keys.prefix.label)} ${esc(k.label)}</kbd></td><td>${esc(k.action === "shortcuts" ? "Show or hide these keys" : k.what)}</td></tr>`).join("");
  ask.innerHTML = `<div class="ask wide keys-help" role="dialog" aria-modal="true" aria-labelledby="ask-title">
    <h2 id="ask-title">Keys</h2><table>${rows}</table>
    <div class="buttons"><button type="button" class="go">Close</button></div></div>`;
  const box = ask.firstElementChild;
  const close = box.querySelector("button");
  close.addEventListener("click", () => ask.replaceChildren());
  box.addEventListener("keydown", (e) => { if (e.key === "Escape") ask.replaceChildren(); });
  close.focus();
}

// A tab's own keys: the button its desktop panel's key presses (data-chord,
// from the panel's key table). Not while a question is open; on a field,
// button or link only a chord with Ctrl or Alt: the rest is typing, or
// that one's own Enter or Space.
window.addEventListener("keydown", (e) => {
  if (e.defaultPrevented || armed || e.isComposing || MODS.has(e.key) || e.metaKey) return;
  if (document.getElementById("ask")?.childElementCount) return;
  const own = e.target.closest?.("input, textarea, select, [contenteditable], button, a, summary");
  if (own && !e.ctrlKey && !e.altKey) return;
  const hit = [...document.querySelectorAll("[data-chord]")].find((b) => {
    if (b.disabled || !b.offsetParent) return false;
    try { return is(JSON.parse(b.dataset.chord), e); } catch { return false; }
  });
  if (!hit) return;
  e.preventDefault();
  hit.click();
});

// The header's Keys button shows the same list.
document.addEventListener("click", (e) => {
  const keys = e.target.closest("[data-keys-help]") && data("keys");
  if (keys?.prefix) help(keys);
});
