# 0027: The web renders on the server, with maud and Datastar

Status: accepted

## Context

The web client (`gerdr --web`, ADR 0018) is one plain JS file, `assets/phone/app.js`, of about 3100 lines. It fetches JSON per route, rebuilds the page on each SSE tick or timer, and keeps its own state for folds, drafts, scroll and keys. The web is to grow toward the desktop's layout: a sidebar of workspaces, tabs per workspace, run consoles, agents, feature pages and the git panel. A single untyped file does not hold that, and its JSON shapes drift from the Rust types without an error.

## Decision

The web renders its HTML on the server, with no front-end build step.

- Components are Rust functions returning `maud::Markup`, built from the flow view and the daemon's replies. Types are checked by the compiler; text is escaped by default.
- The browser runs Datastar, vendored as one pinned file and embedded in the binary: v1.0.5, `bundles/datastar.js` at its tag, in `assets/web/datastar.js`. The server pushes changed regions (sidebar, tab bar, the open tab's body) over SSE, each only when its input hash changed; Datastar morphs them in. Nothing polls.
- Throwaway client state (open card, drafts being typed, toggles) is in Datastar signals; state that survives a reload (project, workspace, open tab, file) is in the URL, and each workspace's open tabs in localStorage. The server keeps no per-tab session.
- What must stay in the browser is a native web component: `<gerdr-diff>` (cursor, hunks, line selection, line comments) and `<gerdr-composer>` (the agent composer).
- A POST must carry `Datastar-Request`, a known Host and a matching Origin. The new routes' CSP allows `'unsafe-eval'`, which Datastar's expressions need; user text never lands in a `data-*` expression unescaped.
- `/` stays today's simple feature list. A project opens at `/p/<project>` in the wide shell; the phone has its own shell at `/m`, built from the same components.
- Keys come from the desktop's key tables, through one remap table for the chords the browser keeps (Ctrl+P, Ctrl+L, Ctrl+R, Ctrl+W, Ctrl+T). The `?` page is generated from them.
- The new client ran beside `app.js` until it covered it; then `app.js`, `ansi_up.js` and their routes went. A notification or a toast's link opens `/go?…`, which finds the tab's workspace when pressed.

## Why

- Rendering where the types are keeps one source of truth, with no TS mirror of the wire types and no Node in the build.
- SSE down and POST up is the shape the server already has; Datastar is built for it.
- A web component only where latency shows keeps the browser code small.

## Consequences

- This replaces the web client plan's "plain JS front end".
- Every click goes to the server; what must feel instant needs signals or a web component.
- Console output is read by the daemon and turned into HTML spans on the server.
