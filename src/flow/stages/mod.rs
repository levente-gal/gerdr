//! The stage flows of stages (ADR 0034): each file the `Engine` half of
//! `features::stages`'s file of the same name.
mod code_check;
mod code_review;
mod code_review_flow;
mod doc_review;
mod fix;
pub(super) mod fix_request;
mod lock;
mod manual_test;
mod plan_review;
mod research;
mod research_change;
mod review;
mod shot_viewer;
mod tell;
mod after_setup;
mod build;
mod checks;
mod agents;
mod gerdr_sandbox;
mod sandbox_change;
