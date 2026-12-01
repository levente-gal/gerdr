//! Tests of what linking projects and moving context repositories decide
//! (`link_model.rs`).

use super::*;

fn context(name: &str) -> feature::ContextRepo {
    feature::ContextRepo {
        name: name.into(),
        main: PathBuf::from(format!("/work/{name}")),
        project: None,
    }
}

#[test]
fn linked_projects_bring_their_repos_and_ignores() {
    let mut f = feature("f", vec![repo("api", true)], 0);
    f.add_context(context("web"));
    let mut infra = repo("infra", true);
    infra.project = Some("ops".into());
    let link = feature::Link {
        project: "ops".into(),
        root: "/ops".into(),
        dir: "/ops/.features/f".into(),
        multi: false,
    };
    let created = Created {
        repos: vec![infra],
        dir: "/ops/.features/f".into(),
        ignores: vec!["/ops/.git/info/exclude".into()],
        links: Vec::new(),
    };
    let (keys, ignores) = f.linked(7, vec![(link, created)], vec![repo("web", true)]);
    let infra = feature::repo_key(Some("ops"), "infra");
    assert_eq!(keys, ["web".to_owned(), infra.clone()]);
    assert_eq!(ignores, [PathBuf::from("/ops/.git/info/exclude")]);
    assert_eq!(f.links.len(), 1);
    assert!(f.repo(&infra).is_some());
    // Held now: it is context no more.
    assert!(f.repo("web").is_some() && f.context.is_empty());
    let logged: Vec<&str> = f.history.iter().map(|e| e.what.as_str()).collect();
    assert!(logged.contains(&"linked project ops"), "{logged:?}");
}

#[test]
fn restoring_context_skips_a_repo_held_since() {
    let mut f = feature("f", vec![repo("api", true)], 0);
    f.add_context(context("web"));
    assert_eq!(f.drop_context(5, "nope"), None);
    let web = f.drop_context(5, "web").unwrap();
    assert!(f.context.is_empty());
    assert!(f.removed.iter().any(|r| r.key() == "web"));
    // Undone: context again, and no more removed.
    assert!(f.restore_context(6, web.clone()));
    assert_eq!(f.context, std::slice::from_ref(&web));
    assert!(f.removed.is_empty());
    // Held since it was dropped: undo leaves it held.
    f.drop_context(7, "web");
    f.insert_repos(vec![repo("web", true)]);
    assert!(!f.restore_context(8, web));
    assert!(f.context.is_empty() && f.repo("web").is_some());
}
