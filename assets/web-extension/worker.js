// gerdr's end of the web pages it shows (see gerdr's `web_control`).
//
// gerdr opens each page at open.html?pane=<code>&url=<page>: the tab is
// then known as that pane's, by the code until gerdr tells its pane's name
// for it, and the page goes on to its own (open.js), in
// place of itself: going back never lands on it. gerdr is told where
// each pane's tab is whenever it changes, whether it can go back or
// forward, and when it closes, over the native messaging host; it can send
// a pane's tab to another page (in a single-page app by the app's own
// router, see `goInApp`), back, forward, or load it again, send back a
// screenshot of it, or of an area of it the user selects there (see
// `pick`).

const HOST = "dev.gerdr.web";
const BOOT = chrome.runtime.getURL("open.html");

// The pane of each tab gerdr opened, by the tab's id. Kept in the
// session's storage too: the worker comes and goes.
let panes = {};
const loaded = chrome.storage.session.get(["panes"]).then((stored) => {
  panes = stored.panes || {};
});

function save() {
  return chrome.storage.session.set({ panes });
}

let port = null;

function send(message) {
  if (port) port.postMessage(message);
}

// Run `func` in `tab`'s page; what it gives, or `fallback` where the page
// can't be reached (the browser's own pages, error pages).
async function inPage(tab, func, fallback) {
  try {
    // Not waiting for the page to load: gerdr shows the pane once told.
    const [frame] = await chrome.scripting.executeScript({
      target: { tabId: tab },
      func,
      injectImmediately: true,
    });
    return frame.result;
  } catch {
    return fallback;
  }
}

// Whether the page can go back and forward. The Navigation API sees only
// the entries of the page's own origin: with others in the history too, a
// way it can't see is not known (null).
function pageHistory() {
  if (!window.navigation) return [null, null];
  const seen = navigation.entries().length === history.length;
  const or = (can) => can || (seen ? false : null);
  return [or(navigation.canGoBack), or(navigation.canGoForward)];
}

// Tell gerdr where `tab` is, if it is a pane's.
async function report(tab) {
  const pane = panes[tab.id];
  if (pane === undefined || !tab.url || tab.url.startsWith(BOOT)) return;
  const [back, forward] = await inPage(tab.id, pageHistory, [null, null]);
  send({ type: "page", pane, url: tab.url, title: tab.title || "", back, forward });
}

// Take `tab` (at `url`) as its pane's, if gerdr opened it; whether it is.
async function boot(tab, url = tab.url || tab.pendingUrl) {
  if (!url || !url.startsWith(BOOT)) return false;
  if (panes[tab.id] !== undefined) return true;
  const pane = new URL(url).searchParams.get("pane");
  if (!pane) return false;
  panes[tab.id] = pane;
  await save();
  return true;
}

// A browser started for a pane opens its page before its extensions are
// there at times, and refuses the boot page then: it is loaded again once
// the worker runs, once. A boot page that did load is one of the
// extension's pages in the tab. A refused one tells of no change when it
// is done loading: one still loading is looked at again a while later.
const retried = new Set();
async function retry(tab, looks = 5) {
  if (!tab.url || !tab.url.startsWith(BOOT) || retried.has(tab.id)) return;
  if (tab.status !== "complete") {
    if (looks > 0) {
      const again = (tab) => retry(tab, looks - 1);
      setTimeout(() => chrome.tabs.get(tab.id).then(again, () => {}), 1000);
    }
    return;
  }
  const pages = await chrome.runtime.getContexts({ contextTypes: ["TAB"], tabIds: [tab.id] });
  if (pages.length) return;
  retried.add(tab.id);
  await chrome.tabs.reload(tab.id);
}

// open.html asks to be taken before it goes on to its page.
chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (!sender.tab || !message) return false;
  if (message.type !== "boot") return false;
  loaded.then(() => boot(sender.tab, sender.url)).then(reply, () => reply(false));
  return true;
});

// The id of `pane`'s tab, if the extension has it.
function tabOf(pane) {
  const tab = Object.keys(panes).find((id) => panes[id] === pane);
  return tab === undefined ? undefined : Number(tab);
}

// In a single-page app's page, go to `href` (a path of the page's own
// origin) by the app's router, found in React's tree as the `router` of
// its provider (TanStack Router's `navigate`): the page isn't loaded again.
// Whether it went: not at a sign-in page, which a load gets past, nor
// where no router shows within a few seconds. Runs in the page, in its
// own world.
function routeTo(href) {
  const EVERY = 250;
  const LOOKS = 20;
  function router() {
    const root = document.getElementById("root");
    const key = root && Object.keys(root).find((k) => k.startsWith("__reactContainer$"));
    const stack = key && root[key] ? [root[key]] : [];
    let seen = 0;
    while (stack.length && seen++ < 50000) {
      const fiber = stack.pop();
      const found = fiber.memoizedProps?.router;
      if (found && typeof found.navigate === "function" && found.history) return found;
      if (fiber.sibling) stack.push(fiber.sibling);
      if (fiber.child) stack.push(fiber.child);
    }
    return null;
  }
  return new Promise((done) => {
    let looks = 0;
    function look() {
      if (location.pathname.startsWith("/pair")) return done(false);
      let found = null;
      try {
        found = router();
      } catch {}
      if (!found) return ++looks < LOOKS ? void setTimeout(look, EVERY) : done(false);
      try {
        found.navigate({ href });
        done(true);
      } catch {
        done(false);
      }
    }
    look();
  });
}

// Send `tab` to `url` by its app's router when it shows that site already;
// whether it went.
async function goInApp(tab, url) {
  try {
    const target = new URL(url);
    const now = (await chrome.tabs.get(tab)).url;
    if (!now || new URL(now).origin !== target.origin) return false;
    const href = target.pathname + target.search + target.hash;
    const [frame] = await chrome.scripting.executeScript({ target: { tabId: tab }, world: "MAIN", func: routeTo, args: [href] });
    return frame?.result === true;
  } catch {
    // Not a page the extension reaches, or one that loaded meanwhile.
    return false;
  }
}

// Let the user select an area of the page: a box dragged over it, or one
// element clicked. What it gives: `{ url, rect, elements, view }`, the
// elements being the page's main ones in the area (see gerdr's
// `manual::Picked`), every number whole CSS pixels of the viewport; or
// `{ cancelled: true }` for Esc, or another select or unselect (they call
// `window.__gerdrPick`). Runs in the page, in its own world: React's
// fibers are on the page's own DOM nodes.
// shortcut: viewport only, no scrolling while selecting; upgrade if long pages need it
function pick() {
  window.__gerdrPick?.();
  const MOST = 12;
  const area = (r) => ({ x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) });
  const shown = (el, r = el.getBoundingClientRect()) => {
    if (!r.width || !r.height) return false;
    const s = getComputedStyle(el);
    return s.display !== "none" && s.visibility !== "hidden";
  };
  // `#id` or `[data-testid]` ends the path; else `tag.class:nth-of-type(n)`
  // steps. Classes a build made up (`a__b`, long hashes) aren't taken.
  function selector(el) {
    const steps = [];
    for (let e = el; e && steps.length < 5; e = e.parentElement) {
      if (e.id) {
        steps.unshift(`#${CSS.escape(e.id)}`);
        break;
      }
      const test = e.getAttribute("data-testid");
      if (test) {
        steps.unshift(`[data-testid="${CSS.escape(test)}"]`);
        break;
      }
      let step = CSS.escape(e.localName);
      const classes = [...e.classList].filter((c) => !c.includes("__") && c.length <= 40).slice(0, 3);
      for (const c of classes) step += `.${CSS.escape(c)}`;
      const same = e.parentElement ? [...e.parentElement.children].filter((s) => s.localName === e.localName) : [];
      if (same.length > 1) step += `:nth-of-type(${same.indexOf(e) + 1})`;
      steps.unshift(step);
    }
    return steps.join(" > ");
  }
  // A component's name: memo and forwardRef wrap theirs.
  function named(type) {
    if (typeof type === "function") return type.displayName || type.name || null;
    if (type && typeof type === "object") return type.displayName || named(type.type || type.render);
    return null;
  }
  // The React components `el` is in, innermost first, and where its JSX
  // (or the nearest one above with a place) is written: dev builds only.
  function react(el) {
    const key = Object.keys(el).find((k) => k.startsWith("__reactFiber$"));
    const component = [];
    let source = null;
    for (let f = key && el[key], i = 0; f && (component.length < 2 || !source) && i < 2000; f = f.return, i++) {
      const at = f._debugSource;
      if (!source && at?.fileName) source = `${at.fileName}:${at.lineNumber}`;
      const name = component.length < 2 && named(f.type);
      // A memo's fiber and its function's both name it.
      if (name && component[component.length - 1] !== name) component.push(name);
    }
    return { component, source };
  }
  function styles(el) {
    const s = getComputedStyle(el);
    const family = s.fontFamily.split(",")[0].trim().replace(/^["']|["']$/g, "");
    const all = {
      margin: s.margin,
      padding: s.padding,
      font: `${s.fontWeight} ${s.fontSize} ${family}`,
      color: s.color,
      background: s.backgroundColor === "rgba(0, 0, 0, 0)" ? "" : s.backgroundColor,
      gap: s.gap === "0px" ? "" : s.gap,
      radius: s.borderRadius === "0px" ? "" : s.borderRadius,
    };
    return Object.fromEntries(Object.entries(all).filter(([, v]) => v && v !== "normal"));
  }
  function describe(el) {
    const out = {
      tag: el.localName,
      selector: selector(el),
      text: (el.innerText ?? el.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, 200),
      rect: area(el.getBoundingClientRect()),
    };
    const { component, source } = react(el);
    if (component.length) out.component = component;
    if (source) out.source = source;
    out.styles = styles(el);
    return out;
  }
  // The elements wholly in `box`, the outermost of them; else the smallest
  // one holding it.
  function inBox(box) {
    const inside = new Set();
    for (const el of document.body?.querySelectorAll("*") || []) {
      const r = el.getBoundingClientRect();
      const fits = r.left >= box.x && r.top >= box.y && r.right <= box.x + box.w && r.bottom <= box.y + box.h;
      if (fits && shown(el, r)) inside.add(el);
    }
    const outer = [...inside].filter((el) => {
      for (let p = el.parentElement; p; p = p.parentElement) if (inside.has(p)) return false;
      return true;
    });
    if (outer.length) return outer;
    let el = document.elementFromPoint(box.x + box.w / 2, box.y + box.h / 2);
    for (; el?.parentElement; el = el.parentElement) {
      const r = el.getBoundingClientRect();
      if (r.left <= box.x && r.top <= box.y && r.right >= box.x + box.w && r.bottom >= box.y + box.h) break;
    }
    return el ? [el] : [];
  }

  // Its own styles, each kept over the page's: the page's CSS reaches it
  // only through the host's, and the shadow root keeps out the rest.
  const host = document.createElement("div");
  host.style.cssText =
    "all:initial!important;position:fixed!important;inset:0!important;z-index:2147483647!important;cursor:crosshair!important";
  const shadow = host.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = `
    .bar { position: fixed; top: 8px; left: 50%; transform: translateX(-50%); padding: 6px 12px;
      border-radius: 6px; background: #1c1c1e; color: #fff; font: 13px/1.4 system-ui, sans-serif;
      white-space: nowrap; pointer-events: none; box-shadow: 0 2px 8px rgba(0, 0, 0, .3); }
    .box { position: fixed; display: none; outline: 2px solid #ff3b30; background: rgba(255, 59, 48, .08);
      pointer-events: none; }`;
  const bar = document.createElement("div");
  bar.className = "bar";
  bar.textContent = "Drag over an area or click an element · Esc cancels";
  const drawn = document.createElement("div");
  drawn.className = "box";
  shadow.append(style, bar, drawn);

  return new Promise((resolve) => {
    let start = null;
    const boxTo = (e) => {
      const [x, y] = start;
      return { x: Math.min(x, e.clientX), y: Math.min(y, e.clientY), w: Math.abs(e.clientX - x), h: Math.abs(e.clientY - y) };
    };
    function end() {
      host.remove();
      window.removeEventListener("keydown", key, true);
      if (window.__gerdrPick === cancel) delete window.__gerdrPick;
    }
    function cancel() {
      end();
      resolve({ cancelled: true });
    }
    function key(e) {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      cancel();
    }
    // With the overlay gone, so the page shows as it is and is found under
    // it; two frames on, so it is gone from the screen too.
    function done(e) {
      const moved = Math.hypot(e.clientX - start[0], e.clientY - start[1]) >= 4;
      const box = boxTo(e);
      end();
      let rect, found;
      if (moved) {
        rect = area({ x: box.x, y: box.y, width: box.w, height: box.h });
        found = inBox(box);
      } else {
        const el = document.elementsFromPoint(e.clientX, e.clientY).find((el) => el !== host && shown(el));
        found = el ? [el] : [];
        rect = el ? area(el.getBoundingClientRect()) : { x: Math.round(e.clientX), y: Math.round(e.clientY), w: 0, h: 0 };
      }
      const size = (el) => {
        const r = el.getBoundingClientRect();
        return r.width * r.height;
      };
      const elements = found.sort((a, b) => size(b) - size(a)).slice(0, MOST).map(describe);
      const view = window.innerWidth;
      requestAnimationFrame(() => requestAnimationFrame(() => resolve({ url: location.href, rect, elements, view })));
    }
    // The page gets none of the pointer: no clicks, no hover, no scrolling.
    for (const type of ["mousedown", "mousemove", "mouseup", "click", "dblclick", "contextmenu", "wheel", "touchstart", "touchmove"]) {
      host.addEventListener(type, (e) => (e.preventDefault(), e.stopPropagation()), { passive: false });
    }
    host.addEventListener("pointerdown", (e) => {
      e.stopPropagation();
      if (e.button !== 0) return;
      start = [e.clientX, e.clientY];
      host.setPointerCapture(e.pointerId);
    });
    host.addEventListener("pointermove", (e) => {
      e.stopPropagation();
      if (!start) return;
      const b = boxTo(e);
      Object.assign(drawn.style, { display: "block", left: `${b.x}px`, top: `${b.y}px`, width: `${b.w}px`, height: `${b.h}px` });
    });
    host.addEventListener("pointerup", (e) => {
      e.stopPropagation();
      if (start) done(e);
    });
    window.addEventListener("keydown", key, true);
    window.__gerdrPick = cancel;
    document.documentElement.append(host);
  });
}

// The selection asked of each tab, by tab id, until answered: `{ pane }`.
// Each is answered once, as selected or unselected.
const selecting = new Map();

const why = (err) => String((err && err.message) || err);

// End the selection asked of `tab` with `unselected` for `reason`, if one is
// asked; whether one was.
function unselect(tab, reason) {
  const asked = selecting.get(tab);
  if (!asked) return false;
  selecting.delete(tab);
  send({ type: "unselected", pane: asked.pane, reason });
  return true;
}

// Take the page's selection away, if it is still there.
function unpick(tab) {
  const func = () => window.__gerdrPick?.();
  return chrome.scripting.executeScript({ target: { tabId: tab }, world: "MAIN", func }).catch(() => {});
}

// What the tab shows of `rect` (CSS px of a viewport `view` wide), with a
// margin round it and the area outlined: a PNG data URL.
async function crop(tab, rect, view) {
  const MARGIN = 16;
  const { windowId } = await chrome.tabs.get(tab);
  const shot = await chrome.tabs.captureVisibleTab(windowId, { format: "png" });
  const image = await createImageBitmap(await (await fetch(shot)).blob());
  // The shot's pixels per CSS pixel: the page's device pixel ratio, as the
  // browser took it.
  const scale = view > 0 ? image.width / view : 1;
  const left = Math.max(0, Math.floor((rect.x - MARGIN) * scale));
  const top = Math.max(0, Math.floor((rect.y - MARGIN) * scale));
  const right = Math.min(image.width, Math.ceil((rect.x + rect.w + MARGIN) * scale));
  const bottom = Math.min(image.height, Math.ceil((rect.y + rect.h + MARGIN) * scale));
  if (right <= left || bottom <= top) throw new Error("the area is outside the page's view");
  const canvas = new OffscreenCanvas(right - left, bottom - top);
  const draw = canvas.getContext("2d");
  draw.drawImage(image, left, top, right - left, bottom - top, 0, 0, right - left, bottom - top);
  // Just outside the area, so none of it is hidden.
  const line = 2 * scale;
  draw.strokeStyle = "#ff3b30";
  draw.lineWidth = line;
  draw.strokeRect(rect.x * scale - left - line / 2, rect.y * scale - top - line / 2, rect.w * scale + line, rect.h * scale + line);
  const bytes = new Uint8Array(await (await canvas.convertToBlob({ type: "image/png" })).arrayBuffer());
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return `data:image/png;base64,${btoa(binary)}`;
}

// Let the user select an area of `tab`'s page for `pane` (see `pick`), and
// tell gerdr what was selected, with a shot of it. One asked already is
// cancelled: the new pick takes its overlay away.
async function select(tab, pane) {
  unselect(tab, "cancelled");
  const asked = { pane };
  selecting.set(tab, asked);
  // Answered already otherwise: cancelled, or the page went elsewhere.
  const current = () => selecting.get(tab) === asked;
  let picked;
  try {
    const [frame] = await chrome.scripting.executeScript({ target: { tabId: tab }, world: "MAIN", func: pick });
    picked = frame?.result;
  } catch (err) {
    if (current()) unselect(tab, `error: ${why(err)}`);
    return;
  }
  if (!current()) return;
  if (!picked) return void unselect(tab, "error: no answer from the page");
  if (picked.cancelled) return void unselect(tab, "cancelled");
  selecting.delete(tab);
  const { url, rect, elements, view } = picked;
  const message = { type: "selected", pane, url, rect, elements };
  try {
    message.data = await crop(tab, rect, view);
  } catch (err) {
    message.error = why(err);
  }
  send(message);
}

async function command(message) {
  await loaded;
  // A tab is known by its boot page's code until gerdr tells it the
  // pane's own name (see `boot`): from then on, by that.
  if (message.type === "pane") {
    for (const id of Object.keys(panes)) {
      if (panes[id] === message.code) panes[id] = message.pane;
    }
    return save();
  }
  const tab = tabOf(message.pane);
  if (tab === undefined) return;
  try {
    switch (message.type) {
      case "navigate":
        if (!(message.soft && (await goInApp(tab, message.url)))) {
          await chrome.tabs.update(tab, { url: message.url });
        }
        break;
      // From the page, as its own links would: the browser's goBack skips
      // the entries a page made without a click.
      case "back":
        if (!(await inPage(tab, () => (history.back(), true), false))) {
          await chrome.tabs.goBack(tab);
        }
        break;
      case "forward":
        if (!(await inPage(tab, () => (history.forward(), true), false))) {
          await chrome.tabs.goForward(tab);
        }
        break;
      case "reload":
        await chrome.tabs.reload(tab, { bypassCache: !!message.bypassCache });
        break;
      // What the pane's tab shows, for a manual test's failure: a PNG,
      // or why there is none, goes back either way.
      case "capture": {
        const pane = message.pane;
        try {
          const { windowId } = await chrome.tabs.get(tab);
          const data = await chrome.tabs.captureVisibleTab(windowId, { format: "png" });
          send({ type: "shot", pane, data });
        } catch (err) {
          send({ type: "shot", pane, error: String((err && err.message) || err) });
        }
        break;
      }
      // An area of the pane's page, for a manual test's comment: answered
      // once the user selected it, or gave up.
      case "select":
        await select(tab, message.pane);
        break;
      case "unselect":
        if (unselect(tab, "cancelled")) await unpick(tab);
        break;
    }
  } catch {
    // Nothing that way: gerdr is told where the tab is anyway.
  }
}

// Connect to gerdr, and tell it where the panes' tabs are. A lost
// connection is tried again a while later.
async function connect() {
  await loaded;
  port = chrome.runtime.connectNative(HOST);
  port.onMessage.addListener(command);
  port.onDisconnect.addListener(() => {
    port = null;
    setTimeout(connect, 5000);
  });
  const tabs = await chrome.tabs.query({});
  const open = new Set(tabs.map((tab) => String(tab.id)));
  for (const id of Object.keys(panes)) {
    if (!open.has(id)) delete panes[id];
  }
  await save();
  for (const tab of tabs) {
    await boot(tab);
    await retry(tab);
    await report(tab);
  }
}

chrome.tabs.onCreated.addListener(async (tab) => {
  await loaded;
  await boot(tab);
});

chrome.tabs.onUpdated.addListener(async (id, change, tab) => {
  // A page that went elsewhere while selecting (in a single-page app, on
  // its own) has no area to give.
  if (change.url && unselect(id, "navigated")) unpick(id);
  await loaded;
  await boot(tab);
  if (change.status === "complete") await retry(tab);
  // A load done is when the page's history can be asked for sure.
  if (change.url || change.title || change.status === "complete") await report(tab);
});

chrome.tabs.onRemoved.addListener(async (id) => {
  unselect(id, "navigated");
  await loaded;
  const pane = panes[id];
  if (pane === undefined) return;
  delete panes[id];
  await save();
  send({ type: "closed", pane });
});

// The worker starts with the browser, not only once a tab changes.
chrome.runtime.onStartup.addListener(() => {});

connect();
