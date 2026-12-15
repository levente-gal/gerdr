// The sidebar as this browser keeps it: its width, its folded blocks and
// where it was scrolled to. A plain script in the page's head, not a
// module, so they are in place before the page first shows. Its regions
// are morphed in again and again (ADR 0027): folds are a style of their
// own here, which a morph doesn't touch.
(() => {
  const project = document.currentScript?.dataset.project || "";
  const root = document.documentElement;
  const read = (store, key, empty) => {
    try { return JSON.parse(store.getItem(key)) ?? empty; } catch { return empty; }
  };

  // Width: dragged, or ←/→ on the grip; a double click puts it back.
  const WIDTH = "gerdr.side-w";
  const MIN = 180;
  const fit = (w) => Math.round(Math.min(Math.max(w, MIN), Math.max(MIN, innerWidth * 0.45)));
  const widen = (w, keep) => {
    w = fit(w);
    root.style.setProperty("--sidebar-w", `${w}px`);
    document.getElementById("side-grip")?.setAttribute("aria-valuenow", w);
    if (keep) localStorage.setItem(WIDTH, w);
  };
  const kept = () => Number(localStorage.getItem(WIDTH)) || 0;
  if (kept()) widen(kept(), false);
  addEventListener("resize", () => kept() && widen(kept(), false));
  const sideWidth = () => document.getElementById("side")?.getBoundingClientRect().width || MIN;
  document.addEventListener("pointerdown", (e) => {
    const grip = e.target.closest?.("#side-grip");
    if (!grip || e.button !== 0) return;
    e.preventDefault();
    grip.setPointerCapture(e.pointerId);
    root.classList.add("resizing");
    const move = (m) => widen(m.clientX, true);
    const up = () => {
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", up);
      grip.removeEventListener("pointercancel", up);
      root.classList.remove("resizing");
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", up);
    grip.addEventListener("pointercancel", up);
  });
  document.addEventListener("keydown", (e) => {
    const by = { ArrowLeft: -16, ArrowRight: 16 }[e.key];
    if (!by || e.target.id !== "side-grip" || e.ctrlKey || e.altKey || e.metaKey) return;
    e.preventDefault();
    widen(sideWidth() + by, true);
  });
  document.addEventListener("dblclick", (e) => {
    if (e.target.id !== "side-grip") return;
    localStorage.removeItem(WIDTH);
    root.style.removeProperty("--sidebar-w");
    e.target.setAttribute("aria-valuenow", Math.round(sideWidth()));
  });

  // Folds: a block's `data-fold` names it; folded, its `.fold-body`
  // hides and its `.fold-only` shows. Kept per project.
  const FOLDS = `gerdr.folds.${project}`;
  const style = document.createElement("style");
  document.head.append(style);
  const quote = (t) => `"${t.replace(/["\\]/g, "\\$&")}"`;
  const folds = () => read(localStorage, FOLDS, []);
  // A morph puts back the server's `aria-expanded`: set again.
  const sync = () => {
    const all = folds();
    for (const b of document.querySelectorAll("[data-fold-toggle]")) {
      const open = String(!all.includes(b.dataset.foldToggle));
      if (b.getAttribute("aria-expanded") !== open) b.setAttribute("aria-expanded", open);
    }
  };
  const draw = () => {
    style.textContent = folds().map((f) => {
      const at = `[data-fold=${quote(f)}]`;
      return `${at} .fold-body { display: none; } ${at} .fold-only { display: revert; } ${at} .fold .icon { transform: rotate(-90deg); }`;
    }).join("\n");
    sync();
  };
  draw();
  document.addEventListener("click", (e) => {
    const b = e.target.closest?.("[data-fold-toggle]");
    if (!b) return;
    const f = b.dataset.foldToggle;
    const all = folds();
    localStorage.setItem(FOLDS, JSON.stringify(all.includes(f) ? all.filter((x) => x !== f) : [...all, f]));
    draw();
  });
  new MutationObserver(sync).observe(root, { subtree: true, childList: true, attributeFilter: ["aria-expanded"] });

  // Scroll: kept for this tab while it goes from page to page, put back
  // each frame until the page is read (before it shows); then the open
  // workspace, agent or feature is scrolled to, only if out of sight.
  const SCROLL = `gerdr.side-scroll.${project}`;
  const scroller = () => {
    const side = document.getElementById("side");
    return side && document.body.classList.contains("mobile") ? document.scrollingElement : side;
  };
  const was = Number(sessionStorage.getItem(SCROLL)) || 0;
  let read_ = false;
  const back = () => {
    const s = scroller();
    if (s && was && s.scrollTop !== was) s.scrollTop = was;
    if (!read_) requestAnimationFrame(back);
  };
  requestAnimationFrame(back);
  document.addEventListener("DOMContentLoaded", () => {
    read_ = true;
    back();
    const side = document.getElementById("side");
    const here = side?.querySelector(".card.on, li.agent.open, li.space.on");
    if (!here || document.body.classList.contains("mobile")) return;
    const box = side.getBoundingClientRect();
    const at = here.getBoundingClientRect();
    if (at.top < box.top || at.bottom > box.bottom) here.scrollIntoView({ block: "nearest" });
  });
  addEventListener("pagehide", () => {
    const s = scroller();
    if (s) sessionStorage.setItem(SCROLL, Math.round(s.scrollTop));
  });
})();
