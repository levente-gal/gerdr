# 0039: Each Act declares its answer

Status: accepted.

## Context

ADR 0038 typed every request to the flow daemon except `Command`, whose answer came back as JSON in `Done { value }`. About 50 places read that value by guessing its type: `flow_act::<Option<String>>(…)` on the desktop, family wrappers such as `review_change::<bool>` and `shipped_change::<Option<Shipped>>`, and `done.value.as_str()` on the web. The engine wrote the answers with `json!(…)`, so the daemon and its readers could disagree and nothing would show it until run time. `press::why_not` kept a list of the five Acts that answer a reason, apart from the Acts themselves.

## Decision

- Each Act, or change of a record (`RecordChange`, `ShipChange`, `PrChange`, `ManualChange`, `PlanChange`, `ReviewChange`, `ResearchChange`), whose answer a client reads has a struct in `flow::acted` that implements `Acted`: its `Answer`, and `Into<Act>`. One `acted!` table declares them, one line each.
- The engine answers each through `answer::<A>(…)`, so a wrong type fails to compile on the daemon's side too.
- Every reader reads it as `A::Answer`: the desktop's `flow_act` and `flow_try`, the web's `flow_link::act`, the daemon's own `Engine::changed`, and `sandbox-run`. Null still reads as the answer's default (a refusal that said why).
- An Act whose answer nobody reads has no struct: it is sent as `Act` by `flow_do` or a press. The family wrappers are gone.
- `Act::answers()` says what every Act answers (`Nothing`, `Done`, `WhyNot`, `Other`), in a match with no catch-all; `press::why_not` and `press::stopped` read it.
- `Act` and `Reply` stay as they were on the wire: protocol 25.

## Why

- An answer's type is written once, where its Act is, and both the engine and every client are checked against it.
- A new Act doesn't compile until it says what it answers, so a press can't miss a reason or a "not done".

## Consequences

- A client that reads a new answer adds a line to the table, not a turbofish.
- A change of a record answered by the engine but read by nobody is still `json!` there: typing it is one table line when a reader comes.
