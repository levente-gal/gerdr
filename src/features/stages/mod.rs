//! gerdr's side of each feature stage: starting its agent, its page's
//! cards and dialogs, its checks, sandbox and manual test.

pub(crate) mod agents;
pub(crate) mod build;
pub(crate) mod checks;
pub(crate) mod code_check;
pub(crate) mod code_review;
pub(crate) mod code_review_flow;
pub(crate) mod criteria_strip;
pub(crate) mod doc_review;
pub(crate) mod finding_dialog;
pub(crate) mod fix;
pub(crate) mod gerdr_sandbox;
pub(crate) mod lock;
pub(crate) mod manual_test;
pub(crate) mod models;
pub(crate) mod plan_doc;
pub(crate) mod plan_review;
pub(crate) mod research;
pub(crate) mod research_change;
pub(crate) mod review;
pub(crate) mod review_cards;
pub(crate) mod sandbox_change;
pub(crate) mod sandbox_model;
pub(crate) mod shot_images;
pub(crate) mod shot_viewer;
pub(crate) mod tell;
