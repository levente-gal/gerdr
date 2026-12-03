//! Proposals, as a retro or an architecture review writes them: one
//! `## Proposal N: <title>` section each, a small brief of its own
//! (`### Outcome`, `### In scope`, `### Out of scope`, `### Acceptance
//! criteria`, `### Evidence`), so a teammate can take any one alone. A
//! team files each as an issue; else they become one feature, their
//! sections merged into its brief (`brief`).

/// Each proposal's sections, in order.
pub const SECTIONS: [&str; 5] = [
    "Outcome",
    "In scope",
    "Out of scope",
    "Acceptance criteria",
    "Evidence",
];

/// The whole proposals file of a run that proposes nothing: kept so its
/// umbrella issue can still be filed.
pub const NONE: &str = "No proposals.";

/// `n` issues, said: "1 issue", "3 issues".
pub fn issues(n: usize) -> String {
    match n {
        1 => "1 issue".into(),
        n => format!("{n} issues"),
    }
}

/// One proposal: its title and what is under its heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub title: String,
    pub body: String,
}

impl Proposal {
    /// What its section `name` says, trimmed; empty when it has none.
    pub fn section(&self, name: &str) -> String {
        let mut lines = self.body.lines().skip_while(|l| !is_heading(l, name));
        if lines.next().is_none() {
            return String::new();
        }
        let text: Vec<&str> = lines.take_while(|l| !l.starts_with("### ")).collect();
        text.join("\n").trim().to_owned()
    }

    /// Its text as an issue's body: its sections, then `footer`.
    pub fn issue_body(&self, footer: &str) -> String {
        format!("{}\n\n---\n{footer}\n", self.body.trim())
    }
}

fn is_heading(line: &str, name: &str) -> bool {
    (line.strip_prefix("### ")).is_some_and(|h| h.trim().eq_ignore_ascii_case(name))
}

/// The proposals in `text`, or what is wrong with it: none at all, or one
/// missing a section or its title.
pub fn parse(text: &str) -> Result<Vec<Proposal>, Vec<String>> {
    let mut found: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("## Proposal") {
            let title = match rest.split_once(':') {
                Some((_, title)) => title.trim(),
                None => "",
            };
            found.push((title.to_owned(), Vec::new()));
        } else if let Some((_, body)) = found.last_mut() {
            body.push(line);
        }
    }
    if found.is_empty() {
        return Err(vec![
            "no \u{201c}## Proposal 1: <title>\u{201d} section".into(),
        ]);
    }
    let mut lacks = Vec::new();
    let proposals: Vec<Proposal> = (found.into_iter())
        .map(|(title, body)| Proposal {
            title,
            body: body.join("\n").trim().to_owned(),
        })
        .collect();
    for (i, p) in proposals.iter().enumerate() {
        let n = i + 1;
        if p.title.is_empty() {
            lacks.push(format!(
                "proposal {n} has no title after its \u{201c}:\u{201d}"
            ));
        }
        for name in SECTIONS {
            if !p.body.lines().any(|l| is_heading(l, name)) {
                lacks.push(format!("proposal {n} has no \u{201c}### {name}\u{201d}"));
            }
        }
    }
    if lacks.is_empty() {
        Ok(proposals)
    } else {
        Err(lacks)
    }
}

/// `proposals` as one feature's brief: each section of the brief holds that
/// section of every proposal, under its title when there are several. Their
/// citations, `(D7)`, are of `from`'s decisions, not the new feature's: they
/// are kept as words, `(D7 of from)`, which cite none.
pub fn brief(proposals: &[Proposal], from: &str) -> String {
    let mut out = String::new();
    for name in SECTIONS {
        out.push_str(&format!("## {name}\n\n"));
        for p in proposals {
            let text = p.section(name);
            if proposals.len() > 1 {
                out.push_str(&format!("**{}**\n\n", p.title));
            }
            if !text.is_empty() {
                out.push_str(&text);
                out.push_str("\n\n");
            }
        }
    }
    cited_from(out.trim_end(), from) + "\n"
}

/// `text` with each parenthesis made only of citations, outside fenced
/// code, said to be `from`'s: `(D7, R2)` is `(D7, R2 of from)`.
fn cited_from(text: &str, from: &str) -> String {
    let mut fenced = false;
    let lines = text.lines().map(|line| {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            return line.to_owned();
        }
        let mut parts = line.split('(');
        let mut out = parts.next().unwrap_or_default().to_owned();
        for group in parts {
            out.push('(');
            match group.split_once(')') {
                Some((inside, rest)) if super::artifacts::citation_ids(inside).is_some() => {
                    out.push_str(&format!("{inside} of {from}){rest}"));
                }
                _ => out.push_str(group),
            }
        }
        out
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(n: u32, title: &str) -> String {
        format!(
            "## Proposal {n}: {title}\n\n### Outcome\n\nGains {n}.\n\n### In scope\n\n- change {n}\n\n\
             ### Out of scope\n\n- nothing\n\n### Acceptance criteria\n\n- **Check {n}**: Given x, \
             when y, then z.\n\n### Evidence\n\n- r{n}-1\n"
        )
    }

    #[test]
    fn proposals_are_read_section_by_section() {
        let text = format!(
            "Intro the agent wrote.\n\n{}\n{}",
            one(1, "A lint"),
            one(2, "A hook")
        );
        let ps = parse(&text).unwrap();
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].title, "A lint");
        assert_eq!(ps[1].section("Outcome"), "Gains 2.");
        assert_eq!(ps[1].section("Evidence"), "- r2-1");
        assert_eq!(ps[0].section("Nope"), "");
        let body = ps[0].issue_body("From the retro of \u{201c}X\u{201d}.");
        assert!(
            body.starts_with("### Outcome")
                && body.ends_with("---\nFrom the retro of \u{201c}X\u{201d}.\n")
        );
    }

    #[test]
    fn what_a_proposal_lacks_is_said() {
        assert!(parse("## Outcome\n\nx\n").unwrap_err()[0].contains("## Proposal 1"));
        let lacks = parse("## Proposal 1\n\n### Outcome\n\nx\n").unwrap_err();
        assert!(lacks.iter().any(|l| l.contains("no title")), "{lacks:?}");
        assert!(
            lacks.iter().any(|l| l.contains("### Evidence")),
            "{lacks:?}"
        );
        assert!(
            !lacks.iter().any(|l| l.contains("### Outcome")),
            "{lacks:?}"
        );
    }

    #[test]
    fn proposals_merge_into_one_brief() {
        let ps = parse(&format!("{}\n{}", one(1, "A lint"), one(2, "A hook"))).unwrap();
        let brief = brief(&ps, "old");
        assert!(
            brief.starts_with("## Outcome\n\n**A lint**\n\nGains 1.\n\n**A hook**\n\nGains 2."),
            "{brief}"
        );
        assert!(
            brief.contains("## Acceptance criteria\n\n**A lint**\n\n- **Check 1**"),
            "{brief}"
        );
        // One alone needs no title over its sections.
        let single = super::brief(&ps[..1], "old");
        assert!(
            single.starts_with("## Outcome\n\nGains 1.\n\n## In scope"),
            "{single}"
        );
        assert_eq!(
            crate::feature::artifacts::check(crate::feature::Stage::Discover, &single),
            Ok(())
        );
    }

    #[test]
    fn citations_of_the_old_feature_cite_none_in_the_new_brief() {
        let text = one(1, "A lint").replace(
            "Gains 1.",
            "Gains 1 (D7). Open (D24, a question). Both (D1, R2).\n\n```\nf(D3)\n```",
        );
        let brief = brief(&parse(&text).unwrap(), "old-feature");
        assert!(brief.contains("Gains 1 (D7 of old-feature)."), "{brief}");
        assert!(brief.contains("Open (D24, a question)."), "{brief}");
        assert!(brief.contains("Both (D1, R2 of old-feature)."), "{brief}");
        assert!(brief.contains("f(D3)"), "{brief}");
        assert_eq!(crate::feature::artifacts::cited(&brief), Default::default());
    }
}
