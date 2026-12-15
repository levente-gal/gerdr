// <gerdr-composer>: the reply box of an agent tab (ADR 0027). The server
// draws its form; this sends what is typed to `data-action` and keeps the
// draft in the browser's storage under `data-draft` until it is sent.
// Enter sends; Shift+Enter breaks the line. On a touch screen Enter breaks
// the line and only the Send button sends. Files attached go to
// `data-files` first, their paths after the words; `/` lists the agent's
// commands (`data-commands`).
const PIC_SIDE = 2048;
const FILE_MOST = 20 * 1024 * 1024;
const HEADERS = { "Content-Type": "application/json", "Datastar-Request": "true" };

// The answer a POST got, as JSON: `{error}` when it failed.
async function post(url, body, headers = HEADERS) {
  try {
    const res = await fetch(url, { method: "POST", headers, body });
    return await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
  } catch {
    return { error: "Can't reach gerdr" };
  }
}

// A photo the browser can draw, as a JPEG no wider than PIC_SIDE.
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

const composer = () => document.querySelector("gerdr-composer");

class GerdrComposer extends HTMLElement {
  connectedCallback() {
    this.form = this.querySelector("form");
    this.box = this.querySelector("textarea");
    this.error = this.querySelector(".error");
    this.files = [];
    this.how = null;
    if (!this.form || !this.box) return;
    const key = this.dataset.draft;
    try { this.box.value = localStorage.getItem(key) || ""; } catch {}
    this.box.addEventListener("input", () => {
      this.keep();
      this.slash();
    });
    this.box.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && !e.isComposing && !matchMedia("(pointer: coarse)").matches) {
        e.preventDefault();
        this.form.requestSubmit();
      }
    });
    this.box.addEventListener("paste", async (e) => {
      const pasted = [...(e.clipboardData?.files || [])];
      if (!pasted.length) return;
      e.preventDefault();
      for (const file of pasted) await this.attach(file);
    });
    const picker = this.querySelector(".attach-file");
    this.querySelector(".attach")?.addEventListener("click", () => picker?.click());
    picker?.addEventListener("change", async () => {
      const picked = [...(picker.files || [])];
      picker.value = "";
      for (const file of picked) await this.attach(file);
    });
    this.addEventListener("click", (e) => {
      const chip = e.target.closest("[data-unattach]");
      if (chip) {
        this.files.splice(Number(chip.dataset.unattach), 1);
        this.showFiles();
        this.box.focus();
      }
      const command = e.target.closest("[data-command]");
      if (command) this.fill(`${command.dataset.command} `);
    });
    this.form.addEventListener("submit", (e) => {
      e.preventDefault();
      this.sendNow();
    });
  }

  keep() {
    const key = this.dataset.draft;
    try { this.box.value ? localStorage.setItem(key, this.box.value) : localStorage.removeItem(key); } catch {}
  }

  say(why) {
    this.error.hidden = !why;
    this.error.textContent = why || "";
  }

  // Words put in the box, heard as typing: kept, and the box fits them.
  put(text) {
    this.box.value = text;
    this.box.dispatchEvent(new Event("input", { bubbles: true }));
  }

  fill(text) {
    this.put(text);
    this.querySelector(".slash").hidden = true;
    this.box.focus();
  }

  // Words given back, ahead of those written since.
  giveBack(words) {
    this.put(this.box.value.trim() ? `${words}\n\n${this.box.value}` : words);
  }

  async sendNow() {
    const how = this.how;
    this.how = null;
    const state = document.getElementById("agent-state")?.dataset || {};
    // While a reply waits for the compact, Send is Take back.
    if (state.held !== undefined) return this.takeBack();
    const words = this.box.value.trim();
    if (!words && !this.files.length) return;
    // A bare /model or /effort opens that list, as a press on its button does.
    const list = { "/model": "model", "/effort": "effort" }[words];
    const menu = list && !this.files.length && document.querySelector(`details[data-list="${list}"]`);
    if (menu) {
      this.fill("");
      menu.open = true;
      menu.querySelector("input")?.focus();
      return;
    }
    const text = [words, ...this.files.map((f) => f.path)].filter(Boolean).join(" ");
    // Past the limit Send compacts first, a command never; the ▾ picks the other way.
    const compact = how ? how === "compact" : state.compactFirst !== undefined && !text.startsWith("/");
    const send = this.form.querySelector("button[type=submit]");
    send.disabled = true;
    const answer = await post(this.dataset.action, JSON.stringify(compact ? { text, compact_send: "1" } : { text }));
    send.disabled = false;
    this.say(answer.error);
    if (answer.error) return;
    this.put("");
    this.files = [];
    this.showFiles();
    this.querySelector(".slash").hidden = true;
  }

  async takeBack() {
    const answer = await post(this.dataset.action, JSON.stringify({ take_back: "1" }));
    this.say(answer.error);
    if (answer.text) this.giveBack(answer.text);
  }

  // A file saved by gerdr for the reply; a photo scaled down first.
  async attach(file) {
    let [blob, name] = [file, file.name || "file"];
    if (file.type.startsWith("image/") && file.type !== "image/gif" && file.type !== "image/svg+xml") {
      const jpeg = await scaled(file);
      if (jpeg) [blob, name] = [jpeg, `${name.replace(/\.[^.]*$/, "") || "image"}.jpg`];
    }
    if (blob.size > FILE_MOST) return this.say(`${name} is too big to send, over 20 MB`);
    const url = `${this.dataset.files}?name=${encodeURIComponent(name)}`;
    const answer = await post(url, blob, { "Content-Type": "application/octet-stream", "Datastar-Request": "true" });
    this.say(answer.error);
    if (answer.error) return;
    this.files.push({ name, path: answer.path });
    this.showFiles();
  }

  showFiles() {
    const box = this.querySelector(".files");
    box.hidden = !this.files.length;
    box.replaceChildren(...this.files.map((f, i) => {
      const chip = document.createElement("button");
      chip.type = "button";
      chip.className = "quiet-chip";
      chip.dataset.unattach = i;
      chip.setAttribute("aria-label", `Take ${f.name} off the reply`);
      chip.textContent = `${f.name} ×`;
      return chip;
    }));
  }

  // The agent's commands, read once: those that start with what follows
  // the `/` first, then those that hold it.
  async slash() {
    const menu = this.querySelector(".slash");
    const typed = /^\/(\S*)$/.exec(this.box.value);
    if (!typed) { menu.hidden = true; return; }
    this.commands ??= fetch(this.dataset.commands).then((r) => r.json()).then((c) => (Array.isArray(c) ? c : []))
      .catch(() => { this.commands = null; return []; });
    const all = await this.commands;
    if (this.box.value !== typed[0]) return;
    const t = typed[1].toLowerCase();
    const starts = all.filter((c) => c.name.toLowerCase().startsWith(t));
    const holds = all.filter((c) => !starts.includes(c) && c.name.toLowerCase().includes(t));
    const shown = [...starts, ...holds].slice(0, 8);
    menu.replaceChildren(...shown.map((c) => {
      const li = document.createElement("li");
      const b = document.createElement("button");
      b.type = "button";
      b.dataset.command = c.line;
      const name = document.createElement("b");
      name.textContent = c.line;
      b.append(name);
      for (const more of [c.hint, c.about].filter(Boolean)) {
        const span = document.createElement("span");
        span.className = "quiet";
        span.textContent = ` ${more}`;
        b.append(span);
      }
      li.append(b);
      return li;
    }));
    menu.hidden = !shown.length;
  }
}

customElements.define("gerdr-composer", GerdrComposer);

// <gerdr-give-back>: a reply that couldn't go after the compact, back in
// the box.
customElements.define("gerdr-give-back", class extends HTMLElement {
  connectedCallback() { composer()?.giveBack(this.dataset.text); }
});

// A quiz's answer to one question, as gerdr's `Answers` take it: the
// picked labels joined by ", ", what was typed for Other in its place.
const quizAnswer = (q) => [...q.querySelectorAll("input:checked")]
  .map((x) => (x.dataset.other === undefined ? x.value : x.nextElementSibling.value.trim())).filter(Boolean).join(", ");

// Buttons of the tab drawn by the server that act on the reply box.
document.addEventListener("click", async (e) => {
  const c = composer();
  const how = e.target.closest("[data-send-how]");
  if (how && c) {
    c.how = how.dataset.sendHow;
    how.closest("details")?.removeAttribute("open");
    c.form.requestSubmit();
  }
  const suggest = e.target.closest(".suggest");
  if (suggest && c) c.fill(suggest.dataset.text);
  if (e.target.closest("[data-take-back]") && c) c.takeBack();
  const submit = e.target.closest("[data-quiz-submit]");
  if (submit) {
    const card = submit.closest(".quiz");
    const qs = [...card.querySelectorAll(".q")];
    const error = card.querySelector(".error");
    const missing = qs.some((q) => !quizAnswer(q));
    error.hidden = !missing;
    error.textContent = missing ? "Answer every question first" : "";
    if (missing) return;
    const answers = Object.fromEntries(qs.map((q) => [q.dataset.question, quizAnswer(q)]));
    submit.disabled = true;
    const answer = await post(card.dataset.action, JSON.stringify({ ask: card.dataset.ask, answers }));
    submit.disabled = false;
    error.hidden = !answer.error;
    error.textContent = answer.error || "";
  }
});

// Typing in a quiz's Other picks it.
document.addEventListener("input", (e) => {
  if (e.target.matches?.(".quiz input.other") && e.target.value.trim()) e.target.previousElementSibling.checked = true;
});
