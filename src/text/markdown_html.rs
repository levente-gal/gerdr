//! A markdown file rendered as HTML, as GitHub does (tables, task lists,
//! footnotes), by comrak: what the phone view shows of a plan or a file
//! (`phone`). gerdr paints a file itself everywhere else (`md_blocks`,
//! `doc_page`).
//!
//! The markdown is an agent's: raw HTML in it is left out (comrak's
//! `unsafe` stays off), and links to `javascript:` and the like are dropped.
//! Code blocks are coloured as the desktop colours code (`highlight`): each
//! run a class (`c-keyword`) the page's theme colours, each line marked with
//! its line in the file (`data-line`).

/// A file bigger than this isn't rendered: what shows it says so.
pub(crate) const FILE_MAX: u64 = 512 * 1024;

/// `text` rendered as GitHub renders markdown, each block marked with the
/// lines it comes from (`data-sourcepos="3:1-5:20"`). Raw HTML is left
/// out, and links to `javascript:` and the like are dropped.
pub fn render(text: &str) -> String {
    render_doc(text, |_| String::new())
}

/// `render`, each image's address as `image` gives it from the one written:
/// a local file's the route that serves it, else none.
pub fn render_doc<F>(text: &str, image: F) -> String
where
    F: Fn(&str) -> String + Send + Sync + std::panic::RefUnwindSafe,
{
    render_boxed(text, image, &[])
}

/// A box of HTML put among a doc's blocks: a line comment.
pub struct Boxed {
    /// The blocks it goes under (`blocks_at`), innermost first: the first
    /// the doc has.
    pub under: Vec<String>,
    /// Its last line: with none of `under` there, it goes under the last
    /// top block that starts by it; with none, on top.
    pub last: Option<usize>,
    /// Its HTML, gerdr's own.
    pub html: String,
}

/// `render_doc` with `boxes` put among its blocks, in order: each under
/// its block, after the boxes already there; in a list item, under its own
/// words, before a list nested in it.
pub fn render_boxed<F>(text: &str, image: F, boxes: &[Boxed]) -> String
where
    F: Fn(&str) -> String + Send + Sync + std::panic::RefUnwindSafe,
{
    use comrak::nodes::{AstNode, NodeValue};
    let mut options = options();
    options.extension.image_url_rewriter = Some(std::sync::Arc::new(image));
    let arena = comrak::Arena::new();
    let root = comrak::parse_document(&arena, text, &options);
    crate::text::markdown::hard_item_breaks(root);
    let mark = |i: usize| format!("\u{E000}gerdr-box-{i}\u{E000}");
    let by_pos: std::collections::HashMap<String, &AstNode> = (root.descendants())
        .filter(|n| !matches!(n.data.borrow().value, NodeValue::Document))
        .map(|n| (n.data.borrow().sourcepos.to_string(), n))
        .collect();
    let mut after: Vec<(*const AstNode, &AstNode)> = Vec::new();
    let mut top: Option<&AstNode> = None;
    for (i, b) in boxes.iter().enumerate() {
        let node = arena.alloc(NodeValue::Paragraph.into());
        node.append(arena.alloc(NodeValue::Text(mark(i).into()).into()));
        let at = (b.under.iter().find_map(|p| by_pos.get(p).copied())).or_else(|| {
            let last = b.last?;
            (root.children())
                .filter(|n| n.data.borrow().sourcepos.start.line <= last)
                .last()
        });
        let Some(at) = at else {
            match top {
                Some(t) => t.insert_after(node),
                None => root.prepend(node),
            }
            top = Some(node);
            continue;
        };
        let key: *const AstNode = at;
        if let Some(slot) = after.iter_mut().find(|(k, _)| *k == key) {
            slot.1.insert_after(node);
            slot.1 = node;
            continue;
        }
        if matches!(at.data.borrow().value, NodeValue::Item(_) | NodeValue::TaskItem(_)) {
            let nested = at.children().find(|c| {
                matches!(
                    c.data.borrow().value,
                    NodeValue::List(_)
                        | NodeValue::CodeBlock(_)
                        | NodeValue::BlockQuote
                        | NodeValue::Table(_)
                )
            });
            match nested {
                Some(n) => n.insert_before(node),
                None => at.append(node),
            }
        } else {
            at.insert_after(node);
        }
        after.push((key, node));
    }
    let mut html = String::new();
    let mut plugins = comrak::options::Plugins::default();
    plugins.render.codefence_syntax_highlighter = Some(&Coloured);
    // Writing to a String can't fail.
    let _ = comrak::format_html_with_plugins(root, &options, &mut html, &plugins);
    for (i, b) in boxes.iter().enumerate() {
        let m = mark(i);
        // Its paragraph, or bare in a tight list's item.
        let whole = format!("<p>{m}</p>\n");
        let at = if html.contains(&whole) { whole } else { m };
        html = html.replacen(&at, &b.html, 1);
    }
    html
}

/// What `render` marks the blocks with that hold line `line` of `text`
/// (their `data-sourcepos`), the innermost first: a comment on that line
/// shows under the first a page has. A table or code block is one block,
/// its rows and lines not apart.
pub fn blocks_at(text: &str, line: usize) -> Vec<String> {
    use comrak::nodes::NodeValue;
    let options = options();
    let arena = comrak::Arena::new();
    let root = comrak::parse_document(&arena, text, &options);
    let whole = |v: &NodeValue| matches!(v, NodeValue::Table(_) | NodeValue::CodeBlock(_));
    let mut out: Vec<String> = (root.descendants())
        .filter(|n| {
            let data = n.data.borrow();
            let at = data.sourcepos;
            data.value.block()
                && !matches!(data.value, NodeValue::Document)
                && (at.start.line..=at.end.line).contains(&line)
                && !n.ancestors().skip(1).any(|a| whole(&a.data.borrow().value))
        })
        .map(|n| n.data.borrow().sourcepos.to_string())
        .collect();
    out.reverse();
    out
}

/// How gerdr renders markdown as GitHub does.
fn options<'c>() -> comrak::Options<'c> {
    let mut options = comrak::Options::default();
    let ext = &mut options.extension;
    ext.table = true;
    ext.strikethrough = true;
    ext.tasklist = true;
    ext.autolink = true;
    ext.footnotes = true;
    ext.header_id_prefix = Some(String::new());
    options.render.sourcepos = true;
    options.render.github_pre_lang = true;
    options
}

/// `code`, the lines of `lang_or_path` (a fence's language, a file's path)
/// from line `first` of its file, as HTML: each line a `span` with its
/// `data-line`, each run syntect or the light highlighter knows a class
/// `c-<kind>`; plain where neither knows the language.
pub fn code_html(lang_or_path: &str, code: &str, first: usize) -> String {
    let lines: Vec<&str> = code.lines().collect();
    let mut budget = crate::text::highlight::GRAMMAR_LINES;
    let spans = (!lang_or_path.is_empty())
        .then(|| crate::text::highlight::lines(lang_or_path, lines.iter().copied(), &mut budget))
        .flatten()
        .unwrap_or_default();
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        out.push_str(&format!(
            "<span class=\"line\" data-line=\"{}\">",
            first + i
        ));
        spans_into(
            line,
            spans.get(i).map(Vec::as_slice).unwrap_or_default(),
            &mut out,
        );
        out.push_str("</span>\n");
    }
    out
}

/// `line` as HTML, each run of `spans` (by char index) a class `c-<kind>`
/// the page's theme colours: a diff line, coloured as the desktop has it.
pub fn spans_html(
    line: &str,
    spans: &[(std::ops::Range<usize>, crate::text::syntax::Kind)],
) -> String {
    let mut out = String::new();
    spans_into(line, spans, &mut out);
    out
}

fn spans_into(
    line: &str,
    spans: &[(std::ops::Range<usize>, crate::text::syntax::Kind)],
    out: &mut String,
) {
    let chars: Vec<char> = line.chars().collect();
    let mut at = 0;
    let text = |from: usize, to: usize, out: &mut String| {
        let run: String = chars[from.min(chars.len())..to.min(chars.len())]
            .iter()
            .collect();
        escape_into(&run, out);
    };
    for (range, kind) in spans {
        text(at, range.start, out);
        out.push_str(&format!("<span class=\"c-{}\">", kind_word(*kind)));
        text(range.start, range.end, out);
        out.push_str("</span>");
        at = range.end;
    }
    text(at, chars.len(), out);
}

/// What a kind of code is called in the page's classes and theme.
pub fn kind_word(kind: crate::text::syntax::Kind) -> &'static str {
    use crate::text::syntax::Kind;
    match kind {
        Kind::Keyword => "keyword",
        Kind::String => "string",
        Kind::Comment => "comment",
        Kind::Constant => "constant",
        Kind::Type => "type",
        Kind::Function => "function",
    }
}

fn escape_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// Code blocks coloured by `code_html`, their lines numbered from the
/// block's first in the file.
struct Coloured;

impl comrak::adapters::SyntaxHighlighterAdapter for Coloured {
    fn write_highlighted(
        &self,
        output: &mut dyn std::fmt::Write,
        lang: Option<&str>,
        code: &str,
    ) -> std::fmt::Result {
        let first = FIRST.with(std::cell::Cell::take);
        output.write_str(&code_html(lang.unwrap_or_default(), code, first))
    }

    fn write_pre_tag(
        &self,
        output: &mut dyn std::fmt::Write,
        attributes: std::collections::HashMap<&'static str, std::borrow::Cow<'_, str>>,
    ) -> std::fmt::Result {
        // The code's first line is the one after the fence.
        let first = (attributes.get("data-sourcepos"))
            .and_then(|at| at.split(':').next()?.parse::<usize>().ok())
            .map_or(1, |n| n + 1);
        FIRST.with(|f| f.set(first));
        write_tag(output, "pre", &attributes)
    }

    fn write_code_tag(
        &self,
        output: &mut dyn std::fmt::Write,
        attributes: std::collections::HashMap<&'static str, std::borrow::Cow<'_, str>>,
    ) -> std::fmt::Result {
        write_tag(output, "code", &attributes)
    }
}

thread_local! {
    /// The line in the file of the code block being written: its `pre` tag
    /// says it, then its code is written.
    static FIRST: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}

/// An opening tag with `attributes`, escaped, in a steady order.
fn write_tag(
    output: &mut dyn std::fmt::Write,
    tag: &str,
    attributes: &std::collections::HashMap<&'static str, std::borrow::Cow<'_, str>>,
) -> std::fmt::Result {
    let mut names: Vec<&&str> = attributes.keys().collect();
    names.sort();
    let mut out = format!("<{tag}");
    for name in names {
        out.push_str(&format!(" {name}=\""));
        escape_into(&attributes[*name], &mut out);
        out.push('"');
    }
    out.push('>');
    output.write_str(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_go_under_their_blocks_in_order() {
        let text = "# T\n\nOne para.\n\n- item a\n  - nested\n- item b\n\nLast.\n";
        let b = |under: &[&str], last: Option<usize>, html: &str| Boxed {
            under: under.iter().map(|s| (*s).to_owned()).collect(),
            last,
            html: html.to_owned(),
        };
        let a_item = blocks_at(text, 5)[0].clone();
        let boxes = [
            b(&["3:1-3:9"], Some(3), "<div>P1</div>"),
            b(&["3:1-3:9"], Some(3), "<div>P2</div>"),
            b(&[&a_item], Some(5), "<div>A</div>"),
            b(&["99:1-99:2"], Some(9), "<div>L</div>"),
            b(&[], None, "<div>TOP</div>"),
        ];
        let html = render_boxed(text, |_| String::new(), &boxes);
        let at = |s: &str| html.find(s).unwrap_or_else(|| panic!("{s} not in {html}"));
        assert!(at("<div>TOP</div>") < at("<h1"), "{html}");
        assert!(at("One para.") < at("<div>P1</div>"), "{html}");
        assert!(at("<div>P1</div>") < at("<div>P2</div>"), "{html}");
        assert!(at("<div>P2</div>") < at("<ul"), "{html}");
        assert!(at("item a") < at("<div>A</div>"), "{html}");
        assert!(at("<div>A</div>") < at("nested"), "{html}");
        assert!(at("Last.") < at("<div>L</div>"), "{html}");
        assert!(!html.contains('\u{E000}'), "{html}");
        assert!(!html.contains("<p><div"), "{html}");
        assert_eq!(render_boxed(text, |_| String::new(), &[]), render(text));
    }

    #[test]
    fn raw_html_and_script_links_are_left_out() {
        let html = render(
            "<script>alert(1)</script>\n\n[x](javascript:alert(1)) <img src=x onerror=alert(1)>\n",
        );
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(!html.contains("onerror"), "{html}");
    }

    #[test]
    fn tables_and_task_lists_render_with_their_lines() {
        let html =
            render("# Goal\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n- [x] done\n- [ ] not yet\n");
        assert!(html.contains("<table"), "{html}");
        assert!(html.contains("type=\"checkbox\""), "{html}");
        assert!(html.contains("data-sourcepos=\"1:1-1:6\""), "{html}");
        assert!(html.contains("data-sourcepos=\"3:1-5:9\""), "{html}");
        assert!(html.contains("id=\"goal\""), "{html}");
    }

    #[test]
    fn code_is_coloured_and_each_line_knows_its_place() {
        let html = render("# T\n\n```rust\nfn main() {}\nlet x = \"<b>\";\n```\n");
        assert!(
            html.contains("<span class=\"line\" data-line=\"4\">"),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"line\" data-line=\"5\">"),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"c-keyword\">fn</span>"),
            "{html}"
        );
        assert!(html.contains("&lt;b&gt;"), "{html}");
        assert!(html.contains("data-sourcepos=\"3:1-6:3\""), "{html}");
    }

    #[test]
    fn images_go_where_they_are_sent_and_raw_html_shows_as_text_or_not_at_all() {
        let html = render_doc("![shot](shots/a.png)\n\n<b onclick=x>hi</b>\n", |url| {
            format!("/api/image?f={url}")
        });
        assert!(html.contains("src=\"/api/image?f=shots/a.png\""), "{html}");
        assert!(!html.contains("onclick"), "{html}");
        // An image of no route has no address.
        assert!(render("![x](http://t.example/x.png)").contains("src=\"\""));
    }

    #[test]
    fn a_comment_on_a_list_items_line_goes_under_that_item() {
        let text = "# T\n\n- one\n- two\n- three\n\n| a |\n|---|\n| b |\n";
        let html = render(text);
        let at = blocks_at(text, 4);
        // The innermost first, the list's last.
        assert_eq!(at.last().map(String::as_str), Some("3:1-5:7"), "{at:?}");
        // The first the page has is that item: a tight list's item has no
        // paragraph of its own.
        let shown = at
            .iter()
            .find(|p| html.contains(&format!("data-sourcepos=\"{p}\"")));
        assert_eq!(shown.map(String::as_str), Some("4:1-4:5"), "{html}");
        assert!(html.contains("<li data-sourcepos=\"4:1-4:5\">"), "{html}");
        // A table's row is the table's.
        assert_eq!(blocks_at(text, 9), ["7:1-9:5"]);
        assert!(blocks_at(text, 99).is_empty());
    }

    #[test]
    fn lines_in_a_list_item_break_there() {
        let html = render("- [ ] M1\n  Files: a.py\n  Check: tests\n\nOne\nline.\n");
        assert!(
            html.contains("M1<br data-sourcepos=\"1:9-1:9\" />\nFiles: a.py<br"),
            "{html}"
        );
        assert!(html.contains("One\nline."), "{html}");
    }
}
