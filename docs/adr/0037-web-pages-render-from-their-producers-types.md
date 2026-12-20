# 0037: Web pages render from their producer's types

Status: accepted.

## Context

The web view renders on the server (ADR 0027). Before this decision, many of its tabs drew pages from JSON that the same process had just built. `settings::page`, `pane` and `diff` each made a `serde_json::Value`, wrapped it in a `Reply`, and the tab parsed the body back. The tab then read about 220 `v["…"]` lookups, none of them checked by the compiler. The review diff was the same `Value` all the way from the flow daemon (`Reply::Diff`).

Presses went the same roundabout way. A tab's handler took the browser's body, re-encoded it as JSON, and called `phone::act("/api/{what}")`. That string router decoded it again and sent it to the handler that did the work. A field renamed on one side broke the other only at run time, and a misspelt `do=` reached the router before it was refused.

## Decision

- A page's data is a Rust type made by its producer: `settings::SettingsPage`, the agent tab's `AgentPage`, and the review's `DiffPage`. Its tab draws HTML from that type's fields. No tab parses JSON that its own process made.
- The flow daemon sends the review diff as that type (`Reply::Diff { diff: DiffPage }`). The daemon and the web are one binary, so the wire needs no versions.
- What a press gives back is `Answer { said, asks, error }`, built from `SaidLine` and `Question`. It is serialized once, for the browser.
- A tab's press goes straight to its handler. Each tab's `do=` is an enum, and a value it doesn't name gets 400. `/api` keeps only the routes the browser itself calls: `/api/repo`, `/api/image`, `/api/commands`, `/api/file`, `/api/push` and `/api/push-test`.
- JSON stays only at the browser's edge: what a script reads from the page (`#set-data`), what a press answers, and what the browser sends back as it got it (`Question::with`).
- The web's "{machine} writes it: act there…" refusal is one function, `View::writer_refusal`.

## Why

- The compiler checks a page's fields where they are made and where they are drawn, so renaming one is a compile error, not a blank page.
- A press has one path from the browser to its handler, so a typo in `do=` is refused at the tab.
- Tests build typed pages, not hand-written JSON that can drift from what the producer makes.

## Consequences

- A new page or press adds a type and a handler, not an `/api` route.
- The JSON a browser gets is serialized from these types, so a field's name is now a Rust field's name. Renaming one changes what the browser reads, so check the scripts in `assets/web` when you rename.
