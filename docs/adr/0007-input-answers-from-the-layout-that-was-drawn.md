# 0007: Input answers from the layout that was drawn

## Context

Paint lays out each surface from its view, every frame. Input then laid the same surface out again, in its own code, to find what a press or the pointer was on. The copies took their arguments from wherever input had them, and some drifted from what paint used:

- The welcome screen's hits counted its note only when herdr was missing. Paint also shows it for a store it could not read, so the rows were drawn lower than they were hit.
- The welcome screen's wheel laid out two made-up rows to measure the row height.
- `repos_layout` was rebuilt in about a dozen places, and the sidebar's layout in ten.

A still pointer also kept a stale hover when what was under it moved, for example rows scrolling or buttons numbered anew. That was fixed for the feature tab only (`feature_tab_drawn`), which made building the view change state.

## Decision

Paint keeps what it laid out in `chrome::Drawn`: one typed `Option<Layout>` per surface, written whole each frame and kept on `Chrome`. A surface the frame did not draw is `None`.

Input reads `g.chrome.drawn()` through one accessor per surface, such as `welcome_drawn` or `repos_drawn`. The accessor also checks that the surface is still open. Input never lays a surface out for a hit, a hover, a control, a field or a scrollbar.

Code that runs before a frame does lay out, because it decides the next frame:

- view building;
- scroll bounds;
- scrolling something into view after a key.

After each frame whose `Drawn` differs from the last, `Gerdr::rehover` runs the pointer's hover again where it stands. This is the one place where stale hover is fixed.

## Why

- What takes a click is what was drawn. Nothing can drift, because there is one layout.
- The stale-hover fix reaches every surface.
- Layouts are laid out once per frame instead of several times per event.

## Consequences

- A surface that is open but not yet drawn takes no clicks until its first frame (a sixtieth of a second).
- A new surface adds a field to `Drawn`, fills it where it is painted, and adds an accessor. Its hit code takes the layout, not a rect or a size.
- A painter takes the layout it is given. Goldens keep calling a wrapper that lays out first, so their hashes do not change.
