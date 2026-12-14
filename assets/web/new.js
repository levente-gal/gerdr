// A New feature tab's form (ADR 0027). The server draws it once; this reads
// the issues and pull requests it can start from, sends the start to
// `/p/<project>/new?do=…` and opens what was started.
import { say } from "/feature.js";

const HEADERS = { "Content-Type": "application/json", "Datastar-Request": "true" };
const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const project = () => document.getElementById("new-feature")?.dataset.project;

async function post(what, body = {}) {
  const p = project();
  if (!p) return { error: "The form is gone" };
  try {
    const res = await fetch(`/p/${encodeURIComponent(p)}/new?do=${what}`,
      { method: "POST", headers: HEADERS, body: JSON.stringify(body) });
    const a = await res.json().catch(() => ({ error: `Bad answer (${res.status})` }));
    return res.ok || a.error ? a : { error: `Bad answer (${res.status})` };
  } catch {
    return { error: "Can't reach gerdr" };
  }
}

// The tab's place with another tab in it: none, the Run tab.
const tabPath = (tab) => location.pathname.replace(/\/new\/feature$/, tab ? `/${tab}` : "");

// The issues assigned to you a feature can start from, read now; a tap
// picks one, and its title and text take the form's place.
let issuesRead = [];
let issue = null;
async function issuesShow(form) {
  const box = form.querySelector("#issues");
  box.innerHTML = `<p class="quiet small">Reading the issues…</p>`;
  const d = await post("issues");
  if (d.error) { box.innerHTML = `<p class="error small">${esc(d.error)}</p>`; return; }
  issuesRead = d.issues;
  const errors = d.errors.length ? `<p class="error small">${d.errors.map(esc).join("<br>")}</p>` : "";
  box.innerHTML = errors + (d.issues.length ? `<div class="group">${d.issues.map((x, i) =>
    `<button type="button" class="row" data-issue="${i}"><span><b>${esc(x.key)}</b> ${esc(x.title)}</span><span class="quiet small">${esc(x.state)}</span></button>`).join("")}</div>`
    : `<p class="quiet small">No open issue is assigned to you here.</p>`);
}

// A pull request review, as the desktop's review dialog starts one: the open
// pull requests of the project's repositories, one per repository, the AI
// review's agent and a title (empty: after the first).
async function pullsShow(form) {
  const box = form.querySelector("#issues");
  box.innerHTML = `<p class="quiet small">Reading the pull requests…</p>`;
  const d = await post("pulls");
  if (!d.repos) { box.innerHTML = `<p class="error small">${esc(d.error)}</p>`; return; }
  const repos = d.repos.map((r) => `<div class="checks"><div class="caption">${esc(r.repo)}</div>
    ${r.error ? `<p class="error small">${esc(r.error)}</p>` : ""}
    ${r.pulls.map((pr) => `<label><input type="radio" name="pull-${esc(r.repo)}" data-repo="${esc(r.repo)}" data-head="${esc(pr.head_ref)}" value="${pr.number}"${pr.failed.length ? " disabled" : ""}>
      #${pr.number} ${esc(pr.title)} <span class="quiet small">${esc(pr.author)}${pr.draft ? " · draft" : ""}${pr.failed.length ? ` · checks failed: ${esc(pr.failed.join(", "))}` : ""}</span></label>`).join("")
      || `<p class="quiet small">No open pull request.</p>`}</div>`).join("");
  const reviewer = form.querySelector("#reviewers")?.innerHTML || "";
  box.innerHTML = `${d.error ? `<p class="error small">${esc(d.error)}</p>` : ""}${repos}${reviewer}
    <label>Title <span class="quiet">(optional)</span><input name="reviewTitle" autocomplete="off"></label>
    <div class="buttons"><button type="button" class="primary" data-review>Start review</button><button type="button" data-issue-drop>Cancel</button></div>`;
}

async function startReview(form, button) {
  const picks = [...form.querySelectorAll("#issues input[type=radio]:checked")]
    .map((x) => ({ repo: x.dataset.repo, number: Number(x.value), head_ref: x.dataset.head }));
  if (!picks.length) return say([{ text: "Pick a pull request to review" }], true);
  button.disabled = true;
  const a = await post("review", { picks, title: form.elements.reviewTitle?.value || "", reviewer: form.elements.reviewer?.value || null });
  button.disabled = false;
  if (a.error) return say([{ text: a.error }], true);
  say(a.said || []);
  // Made off the thread: it shows in the sidebar once its worktrees are.
  location.assign(tabPath(""));
}

function issuePicked(form, picked) {
  issue = picked;
  const box = form.querySelector("#issues");
  box.innerHTML = picked ? `<p class="small">From <b>${esc(picked.key)}</b> ${esc(picked.title)}: it is read, taken and its text goes to Discover.
    <button type="button" class="quiet-chip" data-issue-drop>Not from an issue</button></p>` : "";
  form.elements.title.closest("label").hidden = !!picked;
  form.elements.idea.closest("label").hidden = !!picked;
}

async function startFeature(form) {
  const f = form.elements;
  const title = f.title.value.trim();
  if (!title && !issue) return say([{ text: "Give it a title" }], true);
  const boxes = [...form.querySelectorAll("input[name=repo]")];
  const repos = boxes.filter((b) => b.checked).map((b) => b.value);
  if (boxes.length && !repos.length) return say([{ text: "Pick a repository it changes" }], true);
  // Only a base picked goes: the rest start where they would.
  const bases = Object.fromEntries([...form.querySelectorAll("select[name=base]")]
    .filter((x) => x.value !== x.dataset.found).map((x) => [x.dataset.repo, x.value]));
  const links = {};
  for (const x of form.querySelectorAll("input[name=link]:checked")) (links[x.dataset.project] ||= []).push(x.value);
  const agent = f.agent?.value || null;
  const button = form.querySelector("button[data-start]");
  button.disabled = true;
  button.textContent = "Creating…";
  const a = await post("new", { title, repos, bases, links, idea: f.idea.value, agent, issue });
  button.disabled = false;
  button.textContent = "Start feature";
  if (a.error) return say([{ text: a.error }], true);
  say(a.said || []);
  location.assign(tabPath(`feature/${encodeURIComponent(a.slug)}`));
}

document.addEventListener("click", (e) => {
  const form = e.target.closest?.("#newf");
  const b = e.target.closest?.("button");
  if (!form || !b) return;
  if (b.dataset.start !== undefined) { e.preventDefault(); startFeature(form); }
  else if (b.dataset.issues !== undefined) issuesShow(form);
  else if (b.dataset.pulls !== undefined) pullsShow(form);
  else if (b.dataset.review !== undefined) startReview(form, b);
  else if (b.dataset.issue !== undefined) issuePicked(form, issuesRead[Number(b.dataset.issue)]);
  else if (b.dataset.issueDrop !== undefined) issuePicked(form, null);
});

// Enter in a one-line field goes to the next field, as its key says: only
// Start feature starts it.
document.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || !e.target.matches?.("#newf input:not([type=checkbox]):not([type=radio])")) return;
  e.preventDefault();
  const all = [...e.target.form.elements].filter((x) => !x.disabled && x.offsetParent !== null && x.type !== "checkbox");
  all[all.indexOf(e.target) + 1]?.focus();
});
