// <gerdr-composer>: the reply box of an agent tab (ADR 0027). The server
// draws its form; this sends what is typed to `data-action` and keeps the
// draft in the browser's storage under `data-draft` until it is sent.
// Enter sends; Shift+Enter breaks the line.
class GerdrComposer extends HTMLElement {
  connectedCallback() {
    const form = this.querySelector("form");
    const box = this.querySelector("textarea");
    const error = this.querySelector(".error");
    if (!form || !box) return;
    const key = this.dataset.draft;
    try { box.value = localStorage.getItem(key) || ""; } catch {}
    box.addEventListener("input", () => {
      try { box.value ? localStorage.setItem(key, box.value) : localStorage.removeItem(key); } catch {}
    });
    box.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        form.requestSubmit();
      }
    });
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const text = box.value;
      if (!text.trim()) return;
      const send = form.querySelector("button");
      send.disabled = true;
      const why = await this.send(text);
      send.disabled = false;
      error.hidden = !why;
      error.textContent = why || "";
      if (why) return;
      box.value = "";
      try { localStorage.removeItem(key); } catch {}
    });
  }

  // Why it wasn't sent, if it wasn't.
  async send(text) {
    try {
      const res = await fetch(this.dataset.action, {
        method: "POST",
        headers: { "Content-Type": "application/json", "Datastar-Request": "true" },
        body: JSON.stringify({ text }),
      });
      const answer = await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
      return answer.error || "";
    } catch {
      return "Can't reach gerdr";
    }
  }
}

customElements.define("gerdr-composer", GerdrComposer);
