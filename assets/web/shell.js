// The shell's own page parts (shell.rs page): the header's working clock
// and the line saying gerdr can't be reached. The phone's parts follow.
const $ = (id) => document.getElementById(id);

// Gone from gerdr: the page's stream (its body's @get) failed and tries
// again. Each time the stream opens it sends this line again, hidden, with
// which run of the web it is: from another run, the page reloads, as its
// scripts are the old run's.
const offline = $("offline");
const run = offline?.dataset.run;
document.addEventListener("datastar-fetch", (e) => {
  const { type, el } = e.detail || {};
  if (!offline || el !== document.body) return;
  if (type === "error" || type === "retrying") {
    offline.textContent = "Can't reach gerdr: trying again";
    offline.hidden = false;
  } else if (type === "retries-failed") {
    offline.textContent = "Can't reach gerdr: reload the page to try again";
    offline.hidden = false;
  }
});
if (offline) {
  new MutationObserver(() => { if (offline.dataset.run !== run) location.reload(); })
    .observe(offline, { attributes: true, attributeFilter: ["data-run"] });
}

// The agent shown works: the header says for how long, a second at a time
// between the server's beats (its row carries the seconds it said).
const work = $("work");
const clock = work?.querySelector(".clock");
let since = null;
const took = (s) => (s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m ${s % 60}s`
  : `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`);
function tick() {
  if (!work) return;
  work.hidden = since === null;
  // Written only when it changes: a write is a mutation readWork hears,
  // and writing the same text again would loop forever.
  const text = since === null ? "" : took(Math.max(0, Math.round((Date.now() - since) / 1000)));
  if (since !== null && clock.textContent !== text) clock.textContent = text;
}
function readWork() {
  const row = document.querySelector("#body .work-row[data-secs]");
  const secs = row ? Number(row.dataset.secs) : NaN;
  const now = Number.isFinite(secs) ? Date.now() - secs * 1000 : null;
  // Kept between beats unless the server's count moved it more than a beat.
  if (now === null || since === null || Math.abs(now - since) > 2500) since = now;
  tick();
}
new MutationObserver(readWork).observe(document.body, { childList: true, subtree: true });
setInterval(tick, 1000);
readWork();

// The phone (/m) only: the page scrolls as a page, the reply box docks.
const phone = document.body.classList.contains("mobile");
const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
const body = document.body;
const header = document.querySelector("body > header");
const composer = () => document.querySelector("gerdr-composer");

// Over the on-screen keyboard: the box sits on it, the header stays in sight.
function onKeyboard() {
  const vv = window.visualViewport;
  if (!vv) return;
  // A keyboard, not a zoom or the browser's own bars coming and going: with
  // none the header sits at the top, whatever offsetTop the browser still
  // reports (it lags a closing keyboard, and then says nothing more).
  const open = vv.scale <= 1.01 && innerHeight - vv.height > 80;
  const under = open ? Math.max(0, innerHeight - vv.height - vv.offsetTop) : 0;
  body.style.setProperty("--kb", `${under}px`);
  body.classList.toggle("on-keyboard", open);
  if (header) header.style.top = open ? `${vv.offsetTop}px` : "";
  docked();
}
// Read again once the browser has settled its keyboard.
let settle = 0;
function onKeyboardSoon() {
  onKeyboard();
  clearTimeout(settle);
  settle = setTimeout(onKeyboard, 350);
}

// iOS draws the caret where the box was before the dock moved it (a file
// chip, the / list or a new line grows the dock): setting the selection
// again draws it where the box is now.
function recaret() {
  const box = document.activeElement;
  if (!box?.matches?.("gerdr-composer textarea")) return;
  const { selectionStart: from, selectionEnd: to, selectionDirection: way } = box;
  box.setSelectionRange(from, to, way);
}

// How high the docked box and the row over it are, for what sits above them.
function docked() {
  const box = composer()?.getBoundingClientRect().height || 0;
  const row = document.querySelector("#body .modes-row")?.getBoundingClientRect().height || 0;
  body.style.setProperty("--box-h", `${box}px`);
  body.style.setProperty("--dock-h", `${box + row}px`);
  body.style.setProperty("--head-h", `${header?.getBoundingClientRect().height || 0}px`);
}

// The reply box grows with what is typed, to ROWS lines, then scrolls,
// shaded on the side with more.
const ROWS = 6;
function fit(box) {
  const cs = getComputedStyle(box);
  const px = (k) => parseFloat(cs[k]) || 0;
  const edges = px("paddingTop") + px("paddingBottom") + px("borderTopWidth") + px("borderBottomWidth");
  box.style.height = "auto";
  const most = (px("lineHeight") || 22) * ROWS + edges;
  box.style.height = `${Math.min(box.scrollHeight + px("borderTopWidth") + px("borderBottomWidth"), most)}px`;
  shade(box);
}
function shade(box) {
  const cs = getComputedStyle(box);
  const [top, bottom] = [parseFloat(cs.paddingTop) || 0, parseFloat(cs.paddingBottom) || 0];
  box.classList.toggle("more-above", box.scrollTop > top + 1);
  box.classList.toggle("more-below", box.scrollTop + box.clientHeight < box.scrollHeight - bottom - 1);
}

// ↓ to the newest output, and the user's last words scrolled past, kept
// under the header (a tap goes to them): only on an agent's or console's page.
const toEnd = Object.assign(document.createElement("button"), { id: "end", type: "button", hidden: true, innerHTML: "↓" });
toEnd.setAttribute("aria-label", "Go to the end");
const saidBar = Object.assign(document.createElement("button"), { id: "said-bar", type: "button", hidden: true });
saidBar.title = "Go to your message";
saidBar.append(document.createElement("span"));
const below = () => document.documentElement.scrollHeight - innerHeight - scrollY;
const following = () => document.querySelector("#body .agent-out, #body .console");
let atEnd = true;
let saidHid = 0;
let lastY = scrollY;

function ends() {
  const on = !!following();
  const far = below();
  atEnd = far < 40;
  toEnd.hidden = !on || far < 120;
  // The last of the user's words whose top went under the header.
  const head = header?.getBoundingClientRect().bottom || 0;
  let last = null;
  let next = null;
  if (on && far >= 120) {
    for (const you of document.querySelectorAll("#body .msg.you")) {
      const top = you.getBoundingClientRect().top;
      if (top >= head) { next = top; break; }
      last = you;
    }
  }
  const moved = scrollY - lastY;
  lastY = scrollY;
  saidBar.said = last;
  if (last) {
    const text = last.textContent.trim();
    if (saidBar.firstChild.textContent !== text) saidBar.firstChild.textContent = text;
    saidBar.hidden = false;
  }
  // Scrolling down slides it up under the header; scrolling up brings it back.
  const full = last ? saidBar.offsetHeight : 0;
  saidHid = moved > 0 ? Math.min(1e6, saidHid + moved) : Math.max(0, Math.min(full, saidHid) + moved);
  if (last) {
    saidBar.style.transform = `translateY(${-saidHid}px)`;
    saidBar.style.clipPath = `inset(${saidHid}px 0 0 0)`;
  }
  const bottom = saidBar.getBoundingClientRect().bottom;
  saidBar.hidden = !last || (next !== null && next < bottom) || bottom <= head;
}
const toBottom = (smooth) => window.scrollTo({ top: document.documentElement.scrollHeight, behavior: smooth && !still() ? "smooth" : "auto" });

if (phone) {
  body.append(toEnd, saidBar);
  window.visualViewport?.addEventListener("resize", onKeyboardSoon);
  window.visualViewport?.addEventListener("scroll", onKeyboardSoon);
  document.addEventListener("focusout", onKeyboardSoon);
  onKeyboard();
  new ResizeObserver(docked).observe(body);
  document.addEventListener("input", (e) => { if (e.target.matches?.("gerdr-composer textarea")) { fit(e.target); docked(); } });
  document.addEventListener("scroll", (e) => { if (e.target.matches?.("gerdr-composer textarea")) shade(e.target); }, true);
  window.addEventListener("scroll", () => { ends(); onKeyboard(); }, { passive: true });
  toEnd.addEventListener("click", () => toBottom(true));
  saidBar.addEventListener("click", () => {
    const you = saidBar.said;
    if (!you) return;
    const head = header?.getBoundingClientRect().bottom || 0;
    window.scrollTo({ top: you.getBoundingClientRect().top + scrollY - head - 8, behavior: still() ? "auto" : "smooth" });
  });
  // A page that was at its end stays there as output comes.
  new MutationObserver(() => {
    docked();
    if (following() && atEnd) toBottom(false);
    ends();
  }).observe(body, { childList: true, subtree: true });
  addEventListener("load", () => { docked(); if (following()) toBottom(false); ends(); });
  const box = document.querySelector("gerdr-composer textarea");
  if (box) { box.rows = 1; fit(box); }
  const dock = composer();
  // The border box: the keyboard changes the dock's padding, not its content.
  if (dock) new ResizeObserver(() => { docked(); recaret(); }).observe(dock, { box: "border-box" });
}

// An open menu closes on a press outside it, or Esc.
document.addEventListener("click", (e) => {
  for (const open of document.querySelectorAll("details.menu[open]")) {
    if (!open.contains(e.target) || (phone && e.target === open)) open.open = false;
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  for (const open of document.querySelectorAll("details.menu[open]")) open.open = false;
});
