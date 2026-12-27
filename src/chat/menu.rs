//! A menu an agent shows while it waits on the user (Claude Code's
//! questions and approvals, Cursor's questions and plans, the like in any
//! agent's pane), read from the pane's screen rows so the waiting panel
//! can show it as gerdr's own: Claude writes a question to its transcript
//! only once it is answered, and herdr doesn't see Cursor's at all.

use crate::panes::scrollback::Styled;

/// What the menu asks and the choices it offers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// The questions' tabs, when it asks more than one.
    pub tabs: Vec<Tab>,
    /// What it asks, a paragraph a line, bold where the screen has it bold.
    pub ask: Vec<(String, bool)>,
    pub choices: Vec<Choice>,
    /// Several choices may be picked: they have check boxes.
    pub multi: bool,
    /// Its choices are picked by moving its arrow onto one, then Enter: an
    /// agent's model menu (`model_menu`), its numbers only gerdr's.
    pub arrows: bool,
    /// Left and Right change something of it: Antigravity's effort.
    pub sideways: bool,
    /// Its arrow moves with Left and Right, not Up and Down: a slider
    /// (Antigravity's effort).
    pub across: bool,
    /// Letters typed search it: an agent's model menu with a search box.
    pub search: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub label: String,
    /// Answered (☒). A step that is no question (✔ Submit) never is.
    pub done: bool,
    /// The one asked now: drawn on a ground of its own.
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Its number, the key that picks it.
    pub n: u8,
    pub label: String,
    /// The rows under it that say more, joined.
    pub detail: String,
    /// The one the menu's arrow is on.
    pub picked: bool,
    /// Its check box, in a menu of several picks: ticked or not.
    pub checked: Option<bool>,
    pub kind: ChoiceKind,
}

/// What a choice does beyond being picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChoiceKind {
    /// One of the options asked about.
    #[default]
    Pick,
    /// The user's own answer, typed on its row ("Type something."): keys
    /// typed while the arrow is on it are its text, a digit too.
    Free,
    /// Past the menu's rule ("Chat about this"): no answer, a talk.
    Chat,
}

/// The most rows above the choices read as what the menu asks.
const ASK_ROWS: usize = 12;
/// The most rows between two choices: more, and they are no one menu.
const CHOICE_GAP: usize = 8;
/// How far short of the screen's widest row its text wraps: the agent
/// keeps a column or two clear at the right.
const WRAP_SLACK: usize = 4;

/// The menu at the bottom of `rows`, if they end in one: numbered choices
/// from 1 up, one of them under the menu's arrow (❯), so a numbered list
/// the agent wrote is no menu.
pub fn menu(rows: &[(String, Styled)]) -> Option<Menu> {
    let width = (rows.iter())
        .map(|(t, _)| t.trim_end_matches(is_edge).chars().count())
        .max()?;
    let mut run: Vec<(usize, Numbered)> = Vec::new();
    for (i, (text, _)) in rows.iter().enumerate() {
        let Some(row) = numbered(text) else {
            continue;
        };
        let follows = run
            .last()
            .is_some_and(|(at, prev)| row.n == prev.n + 1 && i - at <= CHOICE_GAP);
        if row.n == 1 {
            run = vec![(i, row)];
        } else if follows {
            run.push((i, row));
        } else {
            run.clear();
        }
    }
    if run.len() < 2 || !run.iter().any(|(_, row)| row.picked) {
        return radio_menu(rows, width).or_else(|| arrow_menu(rows, width));
    }
    let ends: Vec<usize> = (run.iter().skip(1).map(|(at, _)| *at))
        .chain([rows.len()])
        .collect();
    let multi = run.iter().any(|(_, row)| row.checked.is_some());
    // The choice before the menu's rule is the user's own answer; those
    // after it, a talk.
    let ruled = |at: usize, end: usize| rows[at + 1..end].iter().any(|(t, _)| is_rule(t));
    let free = (run.iter().zip(&ends)).position(|((at, _), end)| ruled(*at, *end));
    let choices = (run.iter().zip(ends).enumerate())
        .map(|(i, ((at, row), end))| {
            let kind = match free {
                Some(f) if i == f => ChoiceKind::Free,
                Some(f) if i > f => ChoiceKind::Chat,
                _ => ChoiceKind::Pick,
            };
            let under: Vec<&str> = (rows[at + 1..end].iter())
                .map(|(text, _)| text.as_str())
                .take_while(|text| indent(text) >= row.col && !trimmed(text).is_empty())
                .map(trimmed)
                .collect();
            // Under a check box's own answer is the step on (Next, Submit),
            // which says nothing more of it.
            let detail = match (kind, row.checked) {
                (ChoiceKind::Free, Some(_)) => String::new(),
                _ => under.join(" "),
            };
            Choice {
                n: row.n,
                label: row.label.clone(),
                detail,
                picked: row.picked,
                checked: row.checked,
                kind,
            }
        })
        .collect();

    let (ask, tabs) = asked(rows, run[0].0, width);
    Some(Menu {
        tabs,
        ask,
        choices,
        multi,
        ..Menu::default()
    })
}

/// What a menu whose first choice is row `first` asks: the rows above it,
/// up to a rule or the questions' tabs; and those tabs.
fn asked(rows: &[(String, Styled)], first: usize, width: usize) -> (Vec<(String, bool)>, Vec<Tab>) {
    let mut top = first;
    while top > 0 && first - top < ASK_ROWS {
        let text = &rows[top - 1].0;
        if is_rule(text) || is_tabs(text) {
            break;
        }
        top -= 1;
    }
    let ask = joined(
        rows[top..first]
            .iter()
            .map(|(text, styles)| (text.as_str(), bold(text, styles))),
        width,
    );
    let tabs = (top.checked_sub(1))
        .map(|i| &rows[i])
        .filter(|(text, _)| is_tabs(text))
        .map(|(text, styles)| tabs_of(text, styles))
        .unwrap_or_default();
    (ask, tabs)
}

// shortcut: the looks of unnumbered menus are as Cursor CLI 2026.11.22
// drew them (its questions, approvals, workspace trust); recheck them when
// an agent draws a menu that isn't read.
/// A menu whose choices have no numbers, as Cursor draws its questions
/// ("› [ ] red"), its approvals ("→ Run (once) (y)") and its workspace
/// trust ("▶ [a] Trust this workspace"): the menu's arrow on one row, the
/// rows next to it that start where its label does, each a choice by its
/// look: a check box, or the key that takes it. Picked with the arrows
/// (`Menu::arrows`, `keys_to`).
fn arrow_menu(rows: &[(String, Styled)], width: usize) -> Option<Menu> {
    let arrows = (0..rows.len())
        .rev()
        .filter(|&i| arrowed(&rows[i].0).is_some());
    arrows.into_iter().find_map(|at| {
        let (col, _) = arrowed(&rows[at].0)?;
        let beside =
            |i: usize| unarrowed(&rows[i].0).filter(|(c, label)| *c == col && looks_chosen(label));
        let mut first = at;
        while first > 0 && beside(first - 1).is_some() {
            first -= 1;
        }
        let mut end = at + 1;
        while end < rows.len() && beside(end).is_some() {
            end += 1;
        }
        if end - first < 2 || !looks_chosen(&arrowed(&rows[at].0)?.1) {
            return None;
        }
        let choices: Vec<Choice> = (first..end)
            .map(|i| {
                let label = match i == at {
                    true => arrowed(&rows[i].0).map(|(_, l)| l),
                    false => unarrowed(&rows[i].0).map(|(_, l)| l),
                };
                let label = label.unwrap_or_default();
                let free = label.contains(FREE);
                let (checked, label) = check_box(&label);
                Choice {
                    n: u8::try_from(i - first + 1).unwrap_or(u8::MAX),
                    label: without_key(label).replace(FREE, "").trim().to_owned(),
                    detail: String::new(),
                    picked: i == at,
                    checked,
                    kind: if free {
                        ChoiceKind::Free
                    } else {
                        ChoiceKind::Pick
                    },
                }
            })
            .collect();
        let (ask, tabs) = asked(rows, first, width);
        let boxes = choices.iter().any(|c| c.checked.is_some());
        let said = |w: &str| ask.iter().any(|(a, _)| a.contains(w));
        Some(Menu {
            tabs,
            multi: boxes
                && (said("multi-select") || choices.iter().any(|c| c.checked == Some(true))),
            ask,
            choices,
            arrows: true,
            ..Menu::default()
        })
    })
}

// shortcut: the looks are as Grok 2.0.7 drew them (probed 2026-12-02,
// rechecked on 2.0.13 2026-12-05 and 2.0.25 2026-12-27);
// recheck when `check_screens` says Grok updated.
/// A menu of radio buttons in a "┃" gutter, as Grok draws its questions
/// ("1 (○) Red", "z (○) Type your answer here") and its approvals
/// ("2 (●) Yes, proceed", "  (○) Yes, and don't ask again"). A digit
/// picks and sends its choice; the letter's row is the user's own answer,
/// which a paste fills. An approval's arrow (●) moves with Up and Down,
/// and its unnumbered rows are reached only so (`Menu::arrows`).
fn radio_menu(rows: &[(String, Styled)], width: usize) -> Option<Menu> {
    let end = rows.iter().rposition(|(t, _)| radio(t).is_some())? + 1;
    let first = (0..end)
        .rev()
        .take_while(|&i| radio(&rows[i].0).is_some())
        .last()?;
    if end - first < 2 {
        return None;
    }
    let read: Vec<Radio> = rows[first..end]
        .iter()
        .filter_map(|(t, _)| radio(t))
        .collect();
    let mut spare = read.iter().filter_map(|r| r.n).max().unwrap_or(0);
    let choices: Vec<Choice> = (read.into_iter())
        .map(|r| Choice {
            n: r.n.unwrap_or_else(|| {
                spare = spare.saturating_add(1);
                spare
            }),
            label: r.label,
            detail: String::new(),
            picked: r.picked,
            checked: None,
            kind: if r.free {
                ChoiceKind::Free
            } else {
                ChoiceKind::Pick
            },
        })
        .collect();
    let in_gutter = |t: &str| t.trim_start().starts_with(GUTTER);
    let ask = match in_gutter(&rows[first].0) {
        true => {
            let mut top = first;
            while top > 0 && first - top < ASK_ROWS && in_gutter(&rows[top - 1].0) {
                top -= 1;
            }
            let above = rows[top..first].iter();
            joined(above.map(|(t, s)| (t.as_str(), bold(t, s))), width)
        }
        false => asked(rows, first, width).0,
    };
    Some(Menu {
        ask,
        arrows: choices.iter().any(|c| c.picked),
        choices,
        ..Menu::default()
    })
}

/// The bar down the left of Grok's menus.
const GUTTER: char = '┃';

/// A radio button's row.
struct Radio {
    /// The digit that picks it; none for a letter's row or a row of none.
    n: Option<u8>,
    label: String,
    /// Its button is on (●): the menu's arrow is on it.
    picked: bool,
    /// A letter picks it: it is the user's own answer.
    free: bool,
}

fn radio(text: &str) -> Option<Radio> {
    let rest = text.trim_start_matches(is_edge);
    let (key, rest) = match rest.split_once(' ') {
        Some((key, after))
            if !rest.starts_with('(')
                && key.chars().count() <= 2
                && key.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            (Some(key), after.trim_start())
        }
        _ => (None, rest),
    };
    let (picked, label) = match (rest.strip_prefix("(●)"), rest.strip_prefix("(○)")) {
        (Some(after), _) => (true, after),
        (None, Some(after)) => (false, after),
        (None, None) => return None,
    };
    // Its own answer's row, being typed: "z (●) ❯ Mango".
    let label = trimmed(label).trim_start_matches(ARROWS).trim();
    Some(Radio {
        n: key.and_then(|k| k.parse().ok()),
        label: label.to_owned(),
        picked,
        free: key.is_some_and(|k| k.chars().all(|c| c.is_ascii_alphabetic())),
    })
}

/// What a choice's row says where the user's own answer goes.
const FREE: &str = "(type to answer)";

/// Row `text` under a menu's arrow: where its label starts, in characters,
/// and the label.
fn arrowed(text: &str) -> Option<(usize, String)> {
    let rest = text.trim_start_matches(is_edge);
    let after = rest.strip_prefix(ARROWS)?.trim_start();
    Some((
        text.chars().count() - after.chars().count(),
        trimmed(after).to_owned(),
    ))
}

/// Row `text` with no arrow: where its words start, and them.
fn unarrowed(text: &str) -> Option<(usize, String)> {
    let rest = text.trim_start_matches(is_edge);
    (!rest.is_empty() && !rest.starts_with(ARROWS)).then(|| {
        (
            text.chars().count() - rest.chars().count(),
            trimmed(rest).to_owned(),
        )
    })
}

/// Whether `label` looks like a menu's choice: it has a check box, or the
/// key that takes it, or is where the user's own answer goes.
fn looks_chosen(label: &str) -> bool {
    check_box(label).0.is_some() || without_key(label) != label || label.contains(FREE)
}

/// `label`'s check box, ticked or not, and the label after it. A letter in
/// brackets is no box but the key that takes it ("[a] Trust").
fn check_box(label: &str) -> (Option<bool>, &str) {
    match label.strip_prefix('[').and_then(|l| l.split_once(']')) {
        Some((mark, after)) if mark.chars().count() <= 1 => {
            let key = mark
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() && !matches!(c, 'x' | 'X'));
            match key {
                true => (None, label),
                false => (Some(!mark.trim().is_empty()), after.trim()),
            }
        }
        _ => (None, label),
    }
}

/// `label` without the key that takes it: "[a] Trust this workspace",
/// "Run (once) (y)", "No, propose changes (p or Esc)".
fn without_key(label: &str) -> &str {
    let label = match label.strip_prefix('[').and_then(|l| l.split_once("] ")) {
        Some((key, after)) if key.chars().count() == 1 => after,
        _ => label,
    };
    let Some(open) = label.strip_suffix(')').and_then(|l| l.rfind(" (")) else {
        return label;
    };
    let keys = &label[open + 2..label.len() - 1];
    let one_key = |k: &str| !k.is_empty() && k.chars().count() <= 9 && !k.contains(' ');
    match keys.split(" or ").all(one_key) {
        true => label[..open].trim_end(),
        false => label,
    }
}

/// The keys that pick choice `n` of menu `m` (`Menu::arrows`), as herdr
/// names them: its arrow moved onto it, then Enter, or Space to tick its
/// box in a menu of several picks. None for the user's own answer, or
/// when it shows no such choice.
pub fn keys_to(m: &Menu, n: u8) -> Option<Vec<&'static str>> {
    let at = m.choices.iter().position(|c| c.picked)?;
    let to = m.choices.iter().position(|c| c.n == n)?;
    let choice = &m.choices[to];
    if choice.kind == ChoiceKind::Free {
        return None;
    }
    let way = if to > at { "Down" } else { "Up" };
    let mut keys = vec![way; to.abs_diff(at)];
    keys.push(match m.multi && choice.checked.is_some() {
        true => "Space",
        false => "Enter",
    });
    Some(keys)
}

/// A choice's row: "❯ 2. Label" or "  2. Label".
struct Numbered {
    n: u8,
    label: String,
    picked: bool,
    /// "[ ] Label" or "[✔] Label": a check box, ticked or not.
    checked: Option<bool>,
    /// Where its label starts, in characters: the rows that say more about
    /// it start there too.
    col: usize,
}

/// The marks of a menu's arrow, on the row it is on.
const ARROWS: [char; 5] = ['❯', '›', '>', '→', '▶'];

fn numbered(text: &str) -> Option<Numbered> {
    let rest = text.trim_start_matches(is_edge);
    let (picked, rest) = match rest.strip_prefix(ARROWS) {
        Some(after) => (true, after.trim_start()),
        None => (false, rest),
    };
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let n: u8 = rest.get(..digits)?.parse().ok()?;
    let label = trimmed(rest[digits..].strip_prefix(". ")?);
    let col = text.chars().count() - rest[digits + 2..].trim_start().chars().count();
    let (checked, label) = check_box(label);
    let label = without_key(label);
    if n == 0 || label.is_empty() {
        return None;
    }
    Some(Numbered {
        n,
        label: label.to_owned(),
        picked,
        checked,
        col,
    })
}

/// `text` without the blanks and box edges (│) around it.
fn trimmed(text: &str) -> &str {
    text.trim_matches(is_edge)
}

/// A blank, or a box's edge (│): the screen draws one at the end of each
/// row of a question, blank ones and its tabs' too.
fn is_edge(c: char) -> bool {
    c.is_whitespace() || matches!(c, '│' | '┃' | '|' | '▏' | '▕')
}

fn indent(text: &str) -> usize {
    text.chars().take_while(|c| c.is_whitespace()).count()
}

/// A row that is a line across: the menu's edge.
fn is_rule(text: &str) -> bool {
    let t = trimmed(text);
    !t.is_empty()
        && t.chars().all(|c| {
            matches!(
                c,
                '─' | '━' | '═' | '╌' | '┌' | '┐' | '╭' | '╮' | '└' | '┘' | '╰' | '╯'
            )
        })
}

/// The marks of the questions' tabs: not yet answered, answered, a step.
const TAB_MARKS: [char; 5] = ['☐', '☒', '☑', '✔', '✓'];

/// A row of the questions' tabs: "←  ☒ What  ☐ How  ✔ Submit  →".
fn is_tabs(text: &str) -> bool {
    let t = trimmed(text);
    (t.starts_with('←') || t.ends_with('→')) && t.contains(TAB_MARKS)
}

fn tabs_of(text: &str, styles: &Styled) -> Vec<Tab> {
    let grounded = |i: usize| styles.iter().any(|(r, s)| s.ground && r.contains(&i));
    let mut tabs: Vec<Tab> = Vec::new();
    for (i, c) in text.chars().enumerate() {
        if TAB_MARKS.contains(&c) {
            tabs.push(Tab {
                label: String::new(),
                done: matches!(c, '☒' | '☑'),
                current: grounded(i),
            });
        } else if let Some(tab) = tabs.last_mut()
            && c != '→'
        {
            tab.label.push(c);
            tab.current |= !c.is_whitespace() && grounded(i);
        }
    }
    for tab in &mut tabs {
        tab.label = trimmed(&tab.label).to_owned();
    }
    tabs.retain(|tab| !tab.label.is_empty());
    tabs
}

/// Whether row `text` is bold where its words start.
fn bold(text: &str, styles: &Styled) -> bool {
    let start = indent(text);
    styles.iter().any(|(r, s)| s.bold && r.contains(&start))
}

/// `rows` as paragraphs: the rows the screen wrapped (`width` wide) joined
/// again, the others each its own, blank ones left out. A paragraph is
/// bold as its first row.
fn joined<'a>(rows: impl Iterator<Item = (&'a str, bool)>, width: usize) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    // How long the row before was, 0 after a blank one.
    let mut before = 0;
    for (text, bold) in rows {
        let t = trimmed(text);
        // The screen moved a word down when it didn't fit the row before.
        let first = t.split_whitespace().next().map_or(0, |w| w.chars().count());
        let wrapped = before > 0 && before + 1 + first + WRAP_SLACK > width;
        before = text.trim_end_matches(is_edge).chars().count();

        match out.last_mut() {
            _ if t.is_empty() => before = 0,
            Some((para, _)) if wrapped => {
                para.push(' ');
                para.push_str(t);
            }
            _ => out.push((t.to_owned(), bold)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panes::scrollback::parse_ansi;

    /// Claude Code asking its second question of three, as herdr reads the
    /// screen, the current tab on a ground of its own.
    fn asking() -> Vec<(String, Styled)> {
        let rule = "─".repeat(120);
        let text = format!(
            "● Agent \"Find font size\" finished · 53s\n\
             \n  Searched for 1 pattern, ran 2 shell commands\n\
             {rule}\n\
             Planning: /home/u/.claude/plans/x.md\n\
             {rule}\n\
             ←  ☒ What grows  \x1b[48;2;87;105;247m☐ GUI control\x1b[0m  ✔ Submit  →\n\
             \n\
             \x1b[1mgerdr is the Wayland compositor, so the cheapest fix is to scale its output (like a desktop's display scale). That\x1b[0m\n\
             \x1b[1mmakes everything bigger. Which do you want?\x1b[0m\n\
             \n\
             ❯ 1. Switcher rows + keys (Recommended)\n\
             \x20    Switcher rows 'Bigger UI', 'Smaller UI', 'Reset UI size' (steps of 10%), plus Prefix keys (e.g. Prefix + /\n\
             \x20    Prefix -). Saved to config.toml.\n\
             \x20 2. Switcher rows only\n\
             \x20    Only the three switcher rows, no new keys.\n\
             \x20 3. Type something.\n\
             {rule}\n\
             \x20 4. Chat about this\n\
             \n\
             Enter to select · Tab/Arrow keys to navigate · Esc to cancel\n"
        );
        parse_ansi(&text)
    }

    #[test]
    fn a_question_reads_as_its_tabs_ask_and_choices() {
        let m = menu(&asking()).expect("a menu");
        let tabs: Vec<(&str, bool, bool)> = (m.tabs.iter())
            .map(|t| (t.label.as_str(), t.done, t.current))
            .collect();
        assert_eq!(
            tabs,
            [
                ("What grows", true, false),
                ("GUI control", false, true),
                ("Submit", false, false)
            ]
        );
        assert_eq!(m.ask.len(), 1, "{:?}", m.ask);
        assert!(m.ask[0].1, "bold");
        assert!(
            m.ask[0]
                .0
                .ends_with("scale). That makes everything bigger. Which do you want?")
        );
        let choices: Vec<(u8, &str, bool, ChoiceKind)> = (m.choices.iter())
            .map(|c| (c.n, c.label.as_str(), c.picked, c.kind))
            .collect();
        use ChoiceKind::*;
        assert_eq!(
            choices,
            [
                (1, "Switcher rows + keys (Recommended)", true, Pick),
                (2, "Switcher rows only", false, Pick),
                (3, "Type something.", false, Free),
                (4, "Chat about this", false, Chat),
            ]
        );
        assert!(!m.multi);
        assert!(m.choices.iter().all(|c| c.checked.is_none()));
        assert!(
            m.choices[0]
                .detail
                .ends_with("Prefix + / Prefix -). Saved to config.toml.")
        );
        assert_eq!(
            m.choices[1].detail,
            "Only the three switcher rows, no new keys."
        );
        assert_eq!(m.choices[2].detail, "");
        assert_eq!(m.choices[3].detail, "");
    }

    #[test]
    fn codexs_queued_question_reads_once_shift_left_opened_it() {
        // Codex 0.171, its question asked while it works on, opened.
        let text = "• Working (30s • esc to interrupt)\n\n• Queued follow-up inputs\n  Pick a colour?\n  › 1. red\n    2. blue\n    3. Other\n\n  enter submit   ^] skip   shift+→ main prompt\n";
        let m = menu(&parse_ansi(text)).expect("a menu");
        let labels: Vec<&str> = m.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["red", "blue", "Other"]);
        assert!(m.choices[0].picked);
        assert!(
            m.ask.iter().any(|(line, _)| line == "Pick a colour?"),
            "{:?}",
            m.ask
        );
    }

    #[test]
    fn an_approval_asks_its_lines_apart() {
        let text = "\x1b[1mBash command\x1b[0m\n\n  rm -rf target\n  Remove the build\n\nDo you want to proceed?\n❯ 1. Yes\n  2. Yes, and don't ask again\n  3. No\n\nEsc to cancel\n";
        let m = menu(&parse_ansi(text)).expect("a menu");
        assert!(m.tabs.is_empty());
        let ask: Vec<(&str, bool)> = m.ask.iter().map(|(t, b)| (t.as_str(), *b)).collect();
        assert_eq!(
            ask,
            [
                ("Bash command", true),
                ("rm -rf target", false),
                ("Remove the build", false),
                ("Do you want to proceed?", false),
            ]
        );
        assert_eq!(m.choices.len(), 3);
        assert_eq!(m.choices[2].detail, "");
        assert!(m.choices.iter().all(|c| c.kind == ChoiceKind::Pick));
    }

    /// Claude Code asking a question of several picks, as a probe read it
    /// (2.1.332), the arrow on its own answer, edges on the right.
    #[test]
    fn a_question_of_several_picks_reads_its_check_boxes() {
        let rule = "─".repeat(60);
        let text = format!(
            "←  ☒ Fruits  ✔ Submit  →
             Pick fruits
               1. [ ] Apple   │
                      Apple fruit   │
               2. [✔] Banana
                      Banana fruit
               3. [ ] Grape
                      Grape fruit
             ❯ 4. [ ] Type something
                  Submit
             {rule}
               5. Chat about this
             Enter to select · ↑/↓ to navigate · Esc to cancel
"
        );
        let m = menu(&parse_ansi(&text)).expect("a menu");
        assert!(m.multi);
        let choices: Vec<(&str, Option<bool>, ChoiceKind, &str)> = (m.choices.iter())
            .map(|c| (c.label.as_str(), c.checked, c.kind, c.detail.as_str()))
            .collect();
        use ChoiceKind::*;
        assert_eq!(
            choices,
            [
                ("Apple", Some(false), Pick, "Apple fruit"),
                ("Banana", Some(true), Pick, "Banana fruit"),
                ("Grape", Some(false), Pick, "Grape fruit"),
                ("Type something", Some(false), Free, ""),
                ("Chat about this", None, Chat, ""),
            ]
        );
        assert!(m.choices[3].picked);
    }

    /// The edge at the end of every row of the question, blank ones and the
    /// tabs' too (as the user's screen had it), is no word of it.
    #[test]
    fn a_questions_edges_are_no_words() {
        let rows = [
            "←  ☐ Langs  ☐ Fruits  ✔ Submit  →",
            "",
            "Which languages do you write? Pick all.",
            "",
            "  1. [ ] Rust",
            "     Systems code",
            "❯ 2. [ ] Go",
            "     Services",
            "  3. [ ] Type something",
            "─────────────────",
            "  4. Chat about this",
            "",
            "Enter to select · ↑/↓ to navigate · Esc to cancel",
        ];
        let text: String = (rows.iter()).map(|row| format!("{row:<60}│\n")).collect();
        let m = menu(&parse_ansi(&text)).expect("a menu");
        let tabs: Vec<&str> = m.tabs.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(tabs, ["Langs", "Fruits", "Submit"]);
        assert_eq!(
            m.ask,
            [("Which languages do you write? Pick all.".to_owned(), false)]
        );
        let kinds: Vec<ChoiceKind> = m.choices.iter().map(|c| c.kind).collect();
        use ChoiceKind::*;
        assert_eq!(kinds, [Pick, Pick, Free, Chat]);
        assert_eq!(m.choices[0].detail, "Systems code");
        assert_eq!(m.choices[3].detail, "");

        assert!(m.choices.iter().all(|c| !c.label.contains('│')));
    }

    #[test]
    fn a_numbered_list_without_the_arrow_is_no_menu() {
        let text = "Steps:\n  1. Build it\n  2. Test it\n";
        assert_eq!(menu(&parse_ansi(text)), None);
        // Choices not counted from 1 aren't one either.
        assert_eq!(menu(&parse_ansi("❯ 2. Two\n  3. Three\n")), None);
        assert_eq!(menu(&[]), None);
    }

    /// What Cursor CLI 2026.11.22's screen showed (probed 2026-11-28),
    /// a box around it.
    fn cursor(rows: &[&str]) -> Vec<(String, Styled)> {
        let text: String = rows.iter().map(|r| format!(" │ {r:<60} │\n")).collect();
        parse_ansi(&format!(
            " ┌{}┐\n{text} └{}┘\n",
            "─".repeat(62),
            "─".repeat(62)
        ))
    }

    #[test]
    fn cursors_questions_are_picked_with_its_arrow() {
        let one = cursor(&[
            "Quick picks",
            "",
            "Question 1 of 2",
            "",
            "1. What is your favourite colour?",
            "",
            "  › [ ] red",
            "    [ ] blue",
            "    [ ] Other: (type to answer)",
            "",
            "↑/↓ option · ←/→ question · Space select · Enter next/submit · Esc to skip",
        ]);
        let m = menu(&one).expect("a menu");
        assert!(m.arrows && !m.multi);
        let labels: Vec<&str> = m.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["red", "blue", "Other:"]);
        assert_eq!(m.choices[2].kind, ChoiceKind::Free);
        assert!(
            m.ask
                .iter()
                .any(|(a, _)| a == "1. What is your favourite colour?")
        );
        assert_eq!(keys_to(&m, 2), Some(vec!["Down", "Enter"]));
        assert_eq!(keys_to(&m, 3), None);
        let several = cursor(&[
            "2. Which fruits? (multi-select)",
            "",
            "    [x] apple",
            "  › [ ] pear",
        ]);
        let m = menu(&several).expect("a menu");
        assert!(m.multi && m.choices[0].checked == Some(true));
        assert_eq!(keys_to(&m, 1), Some(vec!["Up", "Space"]));
    }

    #[test]
    fn cursors_approval_trust_and_plan_menus_read_without_their_keys() {
        let rule = "─".repeat(80);
        let approval = parse_ansi(&format!(
            "{rule}\n $  echo hi in .\n\n Run this command?\n Not in allowlist: echo\n  \
             → Run (once) (y)\n    Add Shell(echo) to allowlist? (tab)\n    Run Everything (shift+tab)\n    \
             Skip & tell the agent what to do instead (esc or n)\n\n"
        ));
        let m = menu(&approval).expect("a menu");
        let labels: Vec<&str> = m.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Run (once)",
                "Add Shell(echo) to allowlist?",
                "Run Everything",
                "Skip & tell the agent what to do instead"
            ]
        );
        assert!(m.ask.iter().any(|(a, _)| a == "Run this command?"));
        let trust = cursor(&[
            "Do you trust the contents of this directory?",
            "",
            "▶ [a] Trust this workspace",
            "  [q] Quit",
        ]);
        let m = menu(&trust).expect("a menu");
        assert_eq!(m.choices[0].label, "Trust this workspace");
        assert_eq!(m.choices[1].checked, None);
        let plan = cursor(&[
            "3. Test",
            "Ready to build?",
            "",
            " → 1. Yes, build locally (b)",
            "   2. Yes, build in cloud (c)",
            "   3. No, propose changes (p or Esc)",
        ]);
        let m = menu(&plan).expect("a menu");
        assert!(!m.arrows);
        assert_eq!(m.choices[2].label, "No, propose changes");
        assert!(m.choices[0].picked);
        // Its reply box, under the arrow too, is no menu.
        assert_eq!(
            menu(&parse_ansi("  → Add a follow-up\n  Composer 2.5 · 11%\n")),
            None
        );
    }

    /// What Grok 2.0.7's screen showed (probed 2026-12-02).
    fn grok(rows: &[&str], footer: &str) -> Vec<(String, Styled)> {
        let text: String = rows.iter().map(|r| format!("  ┃  {r}\n")).collect();
        parse_ansi(&format!(
            "   ◆ Waiting for answers: 2 questions…   9.0s ⇣26.0k [stop]\n\n{text}\n  {footer}\n"
        ))
    }

    #[test]
    fn groks_questions_are_picked_by_digit_its_letter_row_is_typed() {
        let rows = grok(
            &[
                "",
                "What is your favourite colour?",
                "",
                "1 (○) Red",
                "2 (○) Blue",
                "z (○) Type your answer here",
                "",
                "[1/2] ↑/↓ navigate · ←/→ question · y copy    Enter:select",
            ],
            "Tab:next answer  │  Esc:scrollback  │  Shift+x:dismiss",
        );
        let m = menu(&rows).expect("a menu");
        assert!(!m.arrows);
        assert_eq!(
            m.ask,
            [("What is your favourite colour?".to_owned(), false)]
        );
        let got: Vec<(u8, &str, ChoiceKind)> = (m.choices.iter())
            .map(|c| (c.n, c.label.as_str(), c.kind))
            .collect();
        use ChoiceKind::*;
        assert_eq!(
            got,
            [
                (1, "Red", Pick),
                (2, "Blue", Pick),
                (3, "Type your answer here", Free)
            ]
        );
    }

    #[test]
    fn groks_approval_moves_its_button_and_keeps_its_unnumbered_row() {
        let rows = grok(
            &[
                "›  Push commit to origin main",
                "│ git push origin HEAD",
                "e edit pattern",
                "",
                "1 (○) Always allow: git push origin HEAD",
                "3 (●) Yes, proceed",
                "4 (○) No, reject (type to add feedback)",
                "5 (○) Never allow: git push",
                "  (○) Yes, and don't ask again for anything (always-approve mode)",
            ],
            "1/5:select  │  Tab:next option  │  Ctrl+c:cancel",
        );
        let m = menu(&rows).expect("a menu");
        assert!(m.arrows);
        let got: Vec<(u8, &str, bool)> = (m.choices.iter())
            .map(|c| (c.n, c.label.as_str(), c.picked))
            .collect();
        assert_eq!(got[1], (3, "Yes, proceed", true));
        assert_eq!(
            got[4],
            (
                6,
                "Yes, and don't ask again for anything (always-approve mode)",
                false
            )
        );
        assert!(m.ask.iter().any(|(a, _)| a == "git push origin HEAD"));
        assert_eq!(keys_to(&m, 1), Some(vec!["Up", "Enter"]));
        assert_eq!(keys_to(&m, 6), Some(vec!["Down", "Down", "Down", "Enter"]));
        // One row of a button is no menu.
        assert_eq!(menu(&parse_ansi("  2 (●) Yes, proceed\n")), None);
    }
}
