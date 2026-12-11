//! Pixel-identity checks: every chrome surface painted from a fixed view,
//! at scale 1 and 2 in both themes, hashed. The hashes change only when
//! the drawing does; they are kept in `golden/hashes.txt`, and a change
//! made on purpose records the new ones with `GERDR_BLESS=1`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use super::{
    AgentLine, AgentView, BarButton, BarButtons, BarStatus, FormField, FormView, Help, HelpHit,
    HelpPress, InboxButton, InboxDetailView, InboxIcon, InboxLine, InboxRow, InboxTone, InboxView,
    ItemIcon, MenuEntry, MenuHit, MenuRow, MenuView, Painter, PaneBarView, PlaceholderButton,
    PlaceholderView, ProjectMenuView, ProjectRow, QuitHit, QuitRow, QuitView, Rect, RowState,
    SidebarState, SidebarView, SwitcherRow, SwitcherView, TabStripView, TabView, Theme, ThemeMode,
    ToastView, TooltipView, WelcomeHit, WelcomeView, WorkspaceView,
};
use super::{CardTone, FeatureCard, NodeMark, Standing};
use crate::feature::{Stage, page::Stat};
use crate::{
    Action, WorkspaceKind, git::GitStatus, panes::herdr::AgentStatus, ui::text_field::Line,
    ui::toast::Level,
};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

mod chat;
mod dialogs;
mod docs;
mod feature_tab;
mod features;
mod repos_review;
mod shell;

use chat::*;
use dialogs::*;
use docs::*;
use feature_tab::*;
pub(super) use feature_tab::{feature_tab, feature_tab_fix_picks};
use features::*;
use repos_review::*;
use shell::*;

/// FNV-1a over the buffer's bytes.
fn hash(mut buffer: MemoryRenderBuffer) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let _ = buffer.render().draw(|mem| {
        for byte in mem.iter() {
            h ^= *byte as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        Ok::<_, ()>(Vec::new())
    });
    h
}

const CASES: [(Theme, f64); 4] = [
    (Theme::Dark, 1.0),
    (Theme::Dark, 2.0),
    (Theme::Light, 1.0),
    (Theme::Light, 2.0),
];

/// How many threads the tests may keep busy: `RUST_TEST_THREADS`, which
/// `.cargo/config.toml` sets, else every core.
fn test_threads() -> usize {
    std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|n| n.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
}

/// Paint threads at work now, in all the tests running together.
static PAINTING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// A paint thread's turn: it waits until fewer than `limit` are at work,
/// and gives the turn back when dropped, also on a panic.
struct PaintTurn;

impl PaintTurn {
    fn take(limit: usize) -> Self {
        let (painting, freed) = &PAINTING;
        let mut painting = painting.lock().unwrap();
        while *painting >= limit {
            painting = freed.wait(painting).unwrap();
        }
        *painting += 1;
        Self
    }
}

impl Drop for PaintTurn {
    fn drop(&mut self) {
        let (painting, freed) = &PAINTING;
        *painting.lock().unwrap() -= 1;
        freed.notify_one();
    }
}

/// Run `job` for every index below `count`, on `test_threads` threads, and
/// give the results in index order. The limit holds across tests: without
/// it, tests running together would each take that many, and fill every
/// core. A `Painter` is not `Sync`, so each thread makes its own; the slow
/// surfaces take most of the test run in a dev build.
pub(super) fn fan_out<T: Send>(count: usize, job: impl Fn(&Painter, usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let limit = test_threads();
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..limit.min(count))
            .map(|_| {
                scope.spawn(|| {
                    let _turn = PaintTurn::take(limit);
                    let painter = Painter::new();
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            return done;
                        }
                        done.push((i, job(&painter, i)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

/// A golden case: one picture of a chrome surface, by name, painted at
/// each of `CASES`, and how many pixels wide the picture is.
struct Case {
    name: String,
    paint: Box<Paint>,
}

/// What paints a case: its picture and how many pixels wide it is.
type Paint = dyn Fn(&Painter, Theme, f64) -> (MemoryRenderBuffer, usize) + Sync;

/// A named fixture, for a group that paints several views the same way.
type Named<T> = (&'static str, fn() -> T);

fn case(
    name: impl Into<String>,
    paint: impl Fn(&Painter, Theme, f64) -> (MemoryRenderBuffer, usize) + Sync + 'static,
) -> Case {
    Case {
        name: name.into(),
        paint: Box::new(paint),
    }
}

/// `w` logical pixels at `scale`.
fn px(w: i32, scale: f64) -> usize {
    (w as f64 * scale).round() as usize
}

/// A popup's picture width: its panel's `w` and the shadow either side.
fn shadowed(w: i32, scale: f64) -> usize {
    px(w + 2 * super::SHADOW, scale)
}

/// Every group of cases, for the tests that need them all.
const GROUPS: [fn() -> Vec<Case>; 22] = [
    surface_cases,
    overlay_cases,
    pinned_cases,
    status_cases,
    feature_cases,
    identity_cases,
    home_setup_cases,
    machine_cases,
    machines_panel_cases,
    restart_cases,
    feature_tab_cases,
    findings_cases,
    plan_review_cases,
    doc_tab_cases,
    doc_page_cases,
    review_view_cases,
    check_card_cases,
    stats_cases,
    strip_cases,
    viewer_cases,
    ship_squash_cases,
    chat_cases,
];

/// The recorded hashes, a line `name theme scale 0xhash` per case and
/// theme and scale, sorted.
const HASHES: &str = include_str!("golden/hashes.txt");

/// Where a bless run writes the hashes.
fn hashes_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/chrome/golden/hashes.txt")
}

/// The line a case's hash is recorded on, but for the hash.
fn key(name: &str, theme: Theme, scale: f64) -> String {
    format!("{name} {} {scale}", theme.name())
}

/// The hashes recorded in `text`, by key.
fn recorded(text: &str) -> BTreeMap<String, u64> {
    (text.lines().filter(|line| !line.trim().is_empty()))
        .map(|line| {
            let parsed = line.rsplit_once(' ').and_then(|(key, hash)| {
                let hash = u64::from_str_radix(hash.strip_prefix("0x")?, 16).ok()?;
                Some((key.to_owned(), hash))
            });
            parsed.unwrap_or_else(|| panic!("hashes.txt: a bad line {line:?}"))
        })
        .collect()
}

/// Group tests run together in one process: one at a time rewrites the file.
static BLESSING: Mutex<()> = Mutex::new(());

/// Record `got` in hashes.txt, keeping every other line. It reads the
/// file again under the lock, as another group may have just written it.
fn bless(got: &[(String, u64)]) {
    let _one = BLESSING.lock().unwrap_or_else(|e| e.into_inner());
    let path = hashes_path();
    let mut hashes = recorded(&std::fs::read_to_string(&path).unwrap_or_default());
    hashes.extend(got.iter().cloned());
    let text: String = (hashes.iter())
        .map(|(key, hash)| format!("{key} {hash:#018x}\n"))
        .collect();
    std::fs::write(&path, text).expect("write hashes.txt");
}

/// How many bytes `buffer` holds.
fn bytes(buffer: &mut MemoryRenderBuffer) -> usize {
    let mut len = 0;
    let _ = buffer.render().draw(|mem| {
        len = mem.len();
        Ok::<_, ()>(Vec::new())
    });
    len
}

/// Paint each of `cases` at each of `CASES`, a job each, and check its
/// hash against the recorded one. With `GERDR_BLESS=1`, record them.
fn run(cases: &[Case]) {
    let got = fan_out(cases.len() * CASES.len(), |painter, i| {
        assert!(painter.has_font(), "the golden hashes need a font");
        let case = &cases[i / CASES.len()];
        let (theme, scale) = CASES[i % CASES.len()];
        let key = key(&case.name, theme, scale);
        let (mut buffer, w) = (case.paint)(painter, theme, scale);
        // A wrong width would only show as a garbled dump.
        let len = bytes(&mut buffer);
        assert!(
            w > 0 && len.is_multiple_of(4 * w),
            "{key}: {w} pixels wide, but {len} bytes"
        );
        (key, hash(buffer))
    });
    if std::env::var_os("GERDR_BLESS").is_some_and(|v| v == "1") {
        return bless(&got);
    }
    let want = recorded(HASHES);
    let wrong: Vec<String> = (got.iter())
        .filter_map(|(key, hash)| match want.get(key) {
            None => Some(format!("{key}: no hash recorded, run with GERDR_BLESS=1")),
            Some(w) if w != hash => Some(format!("{key}: {hash:#018x}, recorded {w:#018x}")),
            Some(_) => None,
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "the chrome paints differently; if on purpose, run with GERDR_BLESS=1:\n{}",
        wrong.join("\n")
    );
}

/// Every name in hashes.txt is a case's, and no two cases share one.
#[test]
fn every_recorded_hash_has_a_case() {
    let mut names = std::collections::BTreeSet::new();
    for case in GROUPS.iter().flat_map(|group| group()) {
        assert!(
            names.insert(case.name.clone()),
            "two cases named {}",
            case.name
        );
    }
    let stale: Vec<String> = (recorded(HASHES).into_keys())
        .filter(|key| !names.contains(key.split(' ').next().unwrap_or_default()))
        .collect();
    assert!(
        stale.is_empty(),
        "hashes.txt holds hashes no case paints; delete them:\n{}",
        stale.join("\n")
    );
}

#[test]
fn surfaces_paint_the_same_pixels() {
    run(&surface_cases());
}

#[test]
fn overlays_paint_the_same_pixels() {
    run(&overlay_cases());
}

#[test]
fn a_pinned_tab_paints_the_same_pixels() {
    run(&pinned_cases());
}

#[test]
fn the_footer_paints_the_same_pixels() {
    run(&status_cases());
}

#[test]
fn the_feature_surfaces_paint_the_same_pixels() {
    run(&feature_cases());
}

#[test]
fn the_identity_dialog_paints_the_same_pixels() {
    run(&identity_cases());
}

#[test]
fn the_home_setup_form_paints_the_same_pixels() {
    run(&home_setup_cases());
}

#[test]
fn the_machine_dialog_paints_the_same_pixels() {
    run(&machine_cases());
}

#[test]
fn the_machines_panel_paints_the_same_pixels() {
    run(&machines_panel_cases());
}

#[test]
fn the_restart_dialog_paints_the_same_pixels() {
    run(&restart_cases());
}

#[test]
fn the_feature_tab_paints_the_same_pixels() {
    run(&feature_tab_cases());
}

#[test]
fn ai_reviews_findings_paint_the_same_pixels() {
    run(&findings_cases());
}

#[test]
fn plan_reviews_suggestions_paint_the_same_pixels() {
    run(&plan_review_cases());
}

#[test]
fn the_doc_tab_paints_the_same_pixels() {
    run(&doc_tab_cases());
}

#[test]
fn the_doc_page_paints_the_same_pixels() {
    run(&doc_page_cases());
}

#[test]
fn code_reviews_views_paint_the_same_pixels() {
    run(&review_view_cases());
}

#[test]
fn verifys_check_cards_paint_the_same_pixels() {
    run(&check_card_cases());
}

#[test]
fn the_stats_panel_paints_the_same_pixels() {
    run(&stats_cases());
}

#[test]
fn criteria_strip_paints_the_same_pixels() {
    run(&strip_cases());
}

#[test]
fn the_shot_viewer_paints_the_same_pixels() {
    run(&viewer_cases());
}

#[test]
fn the_ship_sheet_with_a_message_paints_the_same_pixels() {
    run(&ship_squash_cases());
}

#[test]
fn the_chats_paint_the_same_pixels() {
    run(&chat_cases());
}

/// Write `buffer` (`w` pixels wide) as `<dir>/<name>.ppm`, laid over a
/// grey ground where it is clear, to look at it.
fn dump(dir: &std::path::Path, name: &str, mut buffer: MemoryRenderBuffer, w: usize) {
    let mut out = Vec::new();
    let _ = buffer.render().draw(|mem| {
        let h = mem.len() / 4 / w;
        out.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
        for px in mem.as_chunks::<4>().0 {
            let a = px[3] as u32;
            // Premultiplied over a grey ground.
            for c in [px[2], px[1], px[0]] {
                out.push((c as u32 + 0x80 * (255 - a) / 255) as u8);
            }
        }
        Ok::<_, ()>(Vec::new())
    });
    let _ = std::fs::write(dir.join(format!("{name}.ppm")), out);
}

/// With `GERDR_DUMP_DIR` set, write every case there as
/// `{name}_{theme}_{scale}.ppm`; `GERDR_DUMP_ONLY=tab_discover` writes only
/// the cases named so, as all of them take minutes and gigabytes.
#[test]
fn dump_cases() {
    let Some(dir) = std::env::var_os("GERDR_DUMP_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let only = std::env::var("GERDR_DUMP_ONLY").ok();
    let cases: Vec<Case> = (GROUPS.iter().flat_map(|group| group()))
        .filter(|case| only.as_deref().is_none_or(|o| case.name.starts_with(o)))
        .collect();
    fan_out(cases.len() * CASES.len(), |painter, i| {
        let case = &cases[i / CASES.len()];
        let (theme, scale) = CASES[i % CASES.len()];
        let (buffer, w) = (case.paint)(painter, theme, scale);
        let name = format!("{}_{}_{scale}", case.name, theme.name());
        dump(&dir, &name, buffer, w);
    });
}

#[cfg(test)]
mod drawn_check;
