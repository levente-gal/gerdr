//! What a gerdr with a window adds to `code_review`.

use super::*;
use crate::{
    Gerdr,
    features::stages::doc_review::DocFile,
    git::diff_read::{self, Arrived, Got, Target},
};

impl Gerdr {
    /// Show feature `slug`'s diff across the repositories panel, as a
    /// worktree's diff shows; Esc goes back to the feature panel when it
    /// was opened from there. With `finding`, the cursor goes to that AI
    /// review finding.
    pub fn open_feature_diff(&mut self, project: &str, slug: &str, finding: Option<&str>) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        if feature.touched().next().is_none() {
            let text = format!(
                "\u{201c}{}\u{201d} hasn't changed any code yet",
                feature.title
            );
            return self.show_warning(text);
        }
        // Elsewhere on the tab the popup leaves the page where it is.
        let on_page = (self.ui.overlays.feature_tab.panel.as_ref()).is_some_and(|panel| {
            panel.project == project
                && panel.slug == slug
                && panel.page_stage(feature) == Stage::CodeReview
        });
        let at_hand = feature.current() == Some(Stage::CodeReview) || on_page;
        if at_hand && review_views(feature) && self.show_inline_review(project, slug, finding) {
            return;
        }
        let Some(wd) = self.new_feature_diff(project, slug, finding) else {
            return;
        };
        self.show_feature_diff(wd);
    }

    /// Show what fix round `n` of feature `slug` changed, across the
    /// repositories panel as its code review shows, only to read: from where
    /// each repository's code stood before its fixes to after them, or to now
    /// while they go on. Esc goes back to the feature panel.
    pub fn open_round_diff(&mut self, project: &str, slug: &str, n: u32) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        let found = (feature.fix_round.iter())
            .chain(&feature.last_fix_round)
            .chain(feature.past_rounds.iter().rev())
            .find(|r| r.n == n)
            .cloned();
        let label = crate::feature::fix_round::label(n);
        let Some(round) = found else {
            return self.show_warning(format!("{label} is gone"));
        };
        if round.trail.went.is_none() {
            return self.show_warning(format!(
                "The fixes of {label} haven't gone to the agent yet"
            ));
        }
        if round.trail.from.is_empty() {
            return self.show_warning(format!(
                "gerdr didn't read the code before the fixes of {label}: it can't tell what they changed"
            ));
        }
        let ends: BTreeMap<String, (String, Option<String>)> =
            (crate::feature::fix_round::span(&round).into_iter())
                .map(|(key, from, to)| (key, (from, to)))
                .collect();
        if ends.is_empty() {
            return self.show_warning(format!("The fixes of {label} changed no code"));
        }
        let state = crate::features::round_state_words(&round, crate::feature::now());
        let Some(mut wd) = self.new_feature_diff(project, slug, None) else {
            return;
        };
        wd.diff.review = Review::default();
        if let Some(fe) = wd.feature_mut() {
            fe.findings.clear();
            fe.viewed = Viewed::default();
            fe.comments = PathBuf::new();
            fe.repos.retain(|r| ends.contains_key(&r.name));
            fe.span = Some(SpanOf {
                n,
                label,
                state,
                ends,
            });
        }
        self.show_feature_diff(wd);
    }

    /// Show `wd`, a feature's diff, across the repositories panel.
    fn show_feature_diff(&mut self, mut wd: WorktreeDiff) {
        wd.tree = Some(FileTree::new(self.projects.repo_grouping));
        // It covers the other panels: they close, the repositories panel
        // kept as it was.
        self.ui.overlays.switcher = None;
        self.ui.overlays.project_menu = None;
        self.ui.overlays.tasks_panel = None;
        if self.ui.overlays.inbox.is_open() {
            self.close_inbox();
        }
        self.ui.overlays.scrollback = None;
        self.ui.overlays.worktrees.close();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        if self.wd().is_some() {
            self.worktree_save_review();
            self.repos.close_worktree();
        }
        if let Some(panel) = self.repos.panel.take() {
            self.repos.kept = Some((self.project.clone(), panel));
        }
        self.repos.worktree = Some(wd);
        self.worktree_diff_read();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Show feature `slug`'s Code review page with the keys on its review,
    /// the cursor on finding `finding` if any; whether it shows.
    fn show_inline_review(&mut self, project: &str, slug: &str, finding: Option<&str>) -> bool {
        self.close_panels_for_tab();
        if !self.show_feature_tab(project, slug) {
            return false;
        }
        self.sync_feature_panel();
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        let Some(panel) = self.ui.overlays.feature_tab.on_mut(project, slug) else {
            return false;
        };
        match feature.current() == Some(Stage::CodeReview) {
            true => panel.unpick(),
            false => panel.pick(&feature, Stage::CodeReview),
        }
        panel.show_review_view(crate::chrome::ReviewView::Code);
        self.sync_inline_review();
        let env = self.worktree_env();
        let Some(wd) = self.inline_wd_mut() else {
            return false;
        };
        if let Some(fe) = wd.feature_mut() {
            fe.focus = finding.map(str::to_owned);
        }
        // Once read it goes there now; before, when it is.
        if finding.is_some() && wd.read {
            wd.place_findings(env);
        }
        self.refresh_pointer_focus();
        true
    }

    /// The diff of feature `slug`, not read yet.
    fn new_feature_diff(
        &self,
        project: &str,
        slug: &str,
        finding: Option<&str>,
    ) -> Option<WorktreeDiff> {
        let feature = self.feature(project, slug)?;
        let fe = FeatureOf {
            back: (self.ui.overlays.feature_tab.panel.as_ref())
                .is_some_and(|p| p.project == project && p.slug == slug),
            focus: finding.map(str::to_owned),
            ..FeatureOf::of(feature, &self.projects.names(feature))
        };
        let root = feature.root.clone();
        // A Zed opened from it goes to the feature's own workspace.
        let w = (self.feature_workspace(project, slug)).unwrap_or(self.active_workspace);
        let review = review::load_file(&fe.comments).without_findings();
        Some(WorktreeDiff::of_feature(fe, root, w, review))
    }

    /// The code review on the feature tab's Code review page, while that
    /// page shows.
    pub(crate) fn inline_wd(&self) -> Option<&WorktreeDiff> {
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        let feature = self.feature(&panel.project, &panel.slug)?;
        let shows = self.tab().is_some_and(crate::Tab::is_feature) && review_page(panel, feature);
        shows.then_some(panel.review.as_deref())?
    }

    /// `inline_wd`, to change.
    pub(crate) fn inline_wd_mut(&mut self) -> Option<&mut WorktreeDiff> {
        self.inline_wd()?;
        self.ui.overlays.feature_tab.panel.as_mut()?.review_mut()
    }

    /// Whether the diff the keys and clicks go to is the one on the page.
    pub(crate) fn on_inline_review(&self) -> bool {
        self.diff_shown() == crate::git::worktrees::diff::Shown::Inline
    }

    /// Bring the feature tab's review up to date, every frame: made when its
    /// page first shows, read when it comes to show, as what was over it or
    /// another page took its reads, and laid out where the tab leaves room.
    /// What it paints, while its page shows.
    pub(crate) fn sync_inline_review(&mut self) -> Option<crate::chrome::ReposView> {
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        let (project, slug) = (panel.project.clone(), panel.slug.clone());
        let feature = self.feature(&project, &slug)?;
        let at_it = review_views(feature);
        let wanted = review_page(panel, feature) && self.tab().is_some_and(crate::Tab::is_feature);
        let made = panel.review.is_some();
        if !wanted {
            // The feature moved on: it starts anew if it comes back.
            self.ui
                .overlays
                .feature_tab
                .panel
                .as_mut()?
                .review_hidden(at_it);
            return None;
        }
        if !made {
            let mut wd = self.new_feature_diff(&project, &slug, None)?;
            wd.tree = Some(FileTree::new(self.projects.repo_grouping));
            if let Some(fe) = wd.feature_mut() {
                fe.inline = true;
            }
            self.ui.overlays.feature_tab.panel.as_mut()?.hold_review(wd);
        }
        // Laid out anew only as it comes to show, the tab's size changes or
        // the repositories unfold or fold: this runs every frame, and the
        // tab's view isn't cheap.
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        let area = (self.content_rect(), panel.expanded);
        if !panel.review_shown || panel.review_area != Some(area) {
            let (_, layout) = self.feature_tab_parts()?;
            let panel = self.ui.overlays.feature_tab.panel.as_mut()?;
            panel.review_laid_out(layout.review, area);
        }
        let open = self.repos.is_open();
        let fresh = self
            .ui
            .overlays
            .feature_tab
            .panel
            .as_mut()?
            .review_shows(open);
        let grouping = self.projects.repo_grouping;
        let workspace = self.active_workspace;
        let env = self.inline_env();
        let sent = self.sent_notes(&project, &slug);
        let wd = self.inline_wd_mut()?;
        wd.workspace = workspace;
        wd.set_grouping(grouping, env);
        wd.with_diff(env, |diff, ctx| diff.rewrap(ctx));
        if fresh && !open {
            // What was left on its code from elsewhere meanwhile.
            if !wd.diff.review_dirty {
                wd.take_saved_review();
                if let Some(fe) = wd.feature_mut() {
                    fe.sent_notes = sent;
                }
                if wd.read {
                    wd.place_findings(env);
                }
            }
            self.worktree_diff_read();
        }
        self.inline_review_view()
    }

    /// Show `view` of Code review's page, the tab's own keys and all going to
    /// it.
    pub(crate) fn show_review_view(&mut self, view: crate::chrome::ReviewView) {
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.show_review_view(view);
        }
        self.refresh_pointer_focus();
    }

    /// What the feature tab's review needs of the chrome, wherever the keys
    /// are.
    pub(crate) fn inline_env(&self) -> Env {
        let area = (self.ui.overlays.feature_tab.panel.as_ref())
            .and_then(|panel| panel.review_rect)
            .unwrap_or_else(|| self.content_rect());
        // The review has no header row there (`ReposView::no_header`).
        let mut area = area;
        area.size.h += crate::chrome::repos_header();
        self.env_in(area, true)
    }

    /// What the feature tab's review paints.
    pub(crate) fn inline_review_view(&self) -> Option<crate::chrome::ReposView> {
        let wd = self.inline_wd()?;
        let mut view = wd.repos_view(self.inline_env());
        view.flat = true;
        view.no_header = true;
        // The rail has the keys, or a panel over it does.
        let rail = self
            .ui
            .overlays
            .feature_tab
            .panel
            .as_ref()
            .is_some_and(|p| p.rail_keys);
        view.detail.focused &= !rail && !self.repos.is_open();
        Some(view)
    }

    /// The record of `project`'s `slug` changed: its code review, if
    /// open, reads where its stage stands again.
    pub(crate) fn feature_diff_changed(&mut self, project: &str, slug: &str) {
        let Some(wd) = self.wd_mut() else {
            return;
        };
        if !(wd.feature()).is_some_and(|fe| fe.project == project && fe.slug == slug) {
            return;
        }
        self.worktree_diff_read();
    }

    /// The record of `project`'s `slug` changed: its open diff, if any,
    /// goes by where the feature stands now, and ticks the files viewed as
    /// the record has them (a browser's ticks too), with no reading.
    pub(crate) fn feature_diff_stands(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let (standing, viewed) = (Standing::of(feature), feature.viewed.clone());
        let Some(fe) = (self.wd_mut().and_then(|wd| wd.feature_mut()))
            .filter(|fe| fe.project == project && fe.slug == slug)
        else {
            return;
        };
        fe.stands(standing);
        // A fix round's diff has no ticks.
        if fe.span.is_none() && fe.viewed != viewed {
            fe.viewed = viewed;
            self.code_review_counted();
        }
    }

    /// The feature code review open, if one is.
    pub(crate) fn feature_of(&self) -> Option<&FeatureOf> {
        self.wd()?.feature()
    }

    /// Read the feature's touched repositories again, off the event
    /// loop; where its stage stands, its ticks and findings, from the
    /// record now.
    pub(crate) fn feature_diff_read(&mut self) {
        let Some(fe) = self.feature_of() else {
            return;
        };
        let (project, slug) = (fe.project.clone(), fe.slug.clone());
        let Some(feature) = self.feature(&project, &slug) else {
            return;
        };
        let span = fe.span.as_ref().map(|span| span.ends.clone());
        let repos: Vec<Repo> = (feature.touched())
            .filter(|r| span.as_ref().is_none_or(|ends| ends.contains_key(&r.key())))
            .cloned()
            .collect();
        let (standing, mut viewed) = (Standing::of(feature), feature.viewed.clone());
        let mut findings = (feature.review.as_ref())
            .map(|r| r.findings.clone())
            .unwrap_or_default();
        // A fix round's diff has none of the review's.
        if span.is_some() {
            (viewed, findings) = (Viewed::default(), Vec::new());
        }
        // The blobs each repository's files were viewed on, by path.
        let kept = |key: &str| -> BTreeMap<String, String> {
            let prefix = format!("{key}/");
            (viewed.0.iter())
                .filter_map(|(k, blob)| Some((k.strip_prefix(&prefix)?.to_owned(), blob.clone())))
                .collect()
        };
        let kept: BTreeMap<String, BTreeMap<String, String>> =
            (repos.iter()).map(|r| (r.key(), kept(&r.key()))).collect();
        let Some(tx) = self.repos_sender() else {
            return;
        };
        // One read at a time: the next once it is in.
        let target = Target::Feature(project.clone(), slug.clone());
        let Some(ticket) = self.repos.wd_reads.want(&target) else {
            return;
        };
        let env = self.worktree_env();
        // What each repository's last read came from, by `Repo::key`.
        let mut seen: BTreeMap<String, Seen> = BTreeMap::new();
        if let Some(wd) = self.wd_mut()
            && let Some(fe) = wd.feature_mut()
        {
            seen = (fe.repos.iter())
                .filter_map(|r| Some((r.name.clone(), r.seen.clone()?)))
                .collect();
            let changed = fe.findings != findings;
            fe.stands(standing);
            (fe.viewed, fe.findings) = (viewed, findings);
            if changed {
                wd.place_findings(env);
            }
        }
        diff_read::spawn(tx, move || {
            let read = |r: &Repo| match span.as_ref().and_then(|ends| ends.get(&r.key())) {
                Some((from, to)) => Some(viewed::read_span(&r.worktree, from, to.as_deref())),
                None => viewed::read(
                    r,
                    kept.get(&r.key()).unwrap_or(&BTreeMap::new()),
                    seen.get(&r.key()),
                ),
            };
            // A repository standing as last read is left as it shows.
            let repos = (repos.iter())
                .filter_map(|r| Some((r.key(), r.worktree.clone(), read(r)?)))
                .collect();
            let read = Read {
                project,
                slug,
                ticket,
                repos,
            };
            crate::git::repos::RepoEvent::FeatureDiff(Box::new(read))
        });
    }

    /// A read of a feature's repositories came back: shown if its code
    /// review is still the one open.
    pub(crate) fn feature_diff_event(&mut self, read: Read) {
        let env = self.worktree_env();
        let target = Target::Feature(read.project.clone(), read.slug.clone());
        // A repository standing as last read comes back without its read:
        // the read as a whole is always fresh.
        let again = match self
            .repos
            .wd_reads
            .arrived(&target, read.ticket, Got::Fresh(None, ()))
        {
            Arrived::Show(_, _, again) => again,
            // Read from before an edit: the read after it is the one to show.
            Arrived::ReadAgain => return self.worktree_diff_read(),
            Arrived::Unchanged(_) | Arrived::Stale => return,
        };
        let Some(wd) = self.wd_mut() else {
            return;
        };
        let open = (wd.feature()).is_some_and(|f| f.project == read.project && f.slug == read.slug);
        if !open {
            return;
        }
        wd.set_feature(read.repos, env);
        self.code_review_counted();
        self.worktree_replay();
        // Git status was read again, or the record changed, meanwhile.
        if again {
            self.worktree_diff_read();
        }
    }

    /// Keep the open code review's counts for the feature panel.
    /// Comments of feature `slug`'s Code review are back from a dropped fix
    /// plan, `own` the user's own now: in its review if it is open, and in
    /// its count.
    pub(crate) fn code_review_comments_back(&mut self, project: &str, slug: &str, own: usize) {
        // Its file has them already: the open review takes them in from it.
        self.code_comments_saved(project, slug);
        let key = (project.to_owned(), slug.to_owned());
        if let Some(counts) = self.code_reviews.get_mut(&key) {
            counts.comments = own;
        }
    }

    fn code_review_counted(&mut self) {
        let Some(wd) = self.wd().filter(|wd| wd.read) else {
            return;
        };
        let Some(fe) = wd.feature().filter(|fe| fe.span.is_none()) else {
            return;
        };
        let counts = fe.counts(wd.diff.review.own());
        let key = (fe.project.clone(), fe.slug.clone());
        self.code_reviews.insert(key, counts);
    }

    /// Tick file `path` of the repository at `root` viewed, or untick it:
    /// kept in the feature's record.
    pub(crate) fn feature_toggle(&mut self, root: &Path, path: &str) {
        let locked = (self.wd().and_then(|wd| wd.feature())).and_then(FeatureOf::locked);
        if let Some(why) = locked {
            return self.show_warning(why.to_owned());
        }
        let Some(fe) = self.feature_of() else {
            return;
        };
        let Some(repo) = fe.repo(root) else {
            return;
        };
        let key = viewed::key(&repo.name, path);
        let file = (
            key,
            repo.blobs.get(path).cloned(),
            repo.dirty.contains(path),
        );
        let (project, slug) = (fe.project.clone(), fe.slug.clone());
        self.tick_viewed(&project, &slug, vec![file], true);
    }

    /// Have the flow tick `files` viewed (`one`: toggle it), and the open
    /// diff show them as the record has them now: how many were left out,
    /// none when refused (why is said).
    fn tick_viewed(
        &mut self,
        project: &str,
        slug: &str,
        files: Vec<viewed::ManyFile>,
        one: bool,
    ) -> Option<usize> {
        let act = crate::flow::Act::Viewed { files, one };
        let left = self.flow_act::<Option<usize>>(project, slug, act)?;
        let viewed = self.feature(project, slug).map(|f| f.viewed.clone());
        if let Some(fe) = self.wd_mut().and_then(|wd| wd.feature_mut())
            && let Some(viewed) = viewed
        {
            fe.viewed = viewed;
        }
        self.code_review_counted();
        Some(left)
    }

    /// Tick files `paths` of the repository at `root` viewed, or untick them,
    /// as a folder's or a repository's checkbox does: kept in the feature's
    /// record, and said when some have changes not committed.
    pub(crate) fn feature_toggle_many(&mut self, root: &Path, paths: &[String]) {
        let locked = (self.wd().and_then(|wd| wd.feature())).and_then(FeatureOf::locked);
        if let Some(why) = locked {
            return self.show_warning(why.to_owned());
        }
        let Some(fe) = self.feature_of() else {
            return;
        };
        let Some(repo) = fe.repo(root) else {
            return;
        };
        let files: Vec<viewed::ManyFile> = (paths.iter())
            .map(|path| {
                let key = viewed::key(&repo.name, path);
                (
                    key,
                    repo.blobs.get(path).cloned(),
                    repo.dirty.contains(path),
                )
            })
            .collect();
        let (project, slug) = (fe.project.clone(), fe.slug.clone());
        let Some(left) = self.tick_viewed(&project, &slug, files, false) else {
            return;
        };
        match left {
            0 => {}
            1 => self.show_warning("1 file left out: commit it first".into()),
            n => self.show_warning(format!("{n} files left out: commit them first")),
        }
    }

    /// Finding `id` decided in the open code review: kept in the record,
    /// shown again as the record has it.
    pub(crate) fn feature_decide(&mut self, id: String, decision: Decision) {
        let Some(fe) = self.feature_of() else {
            return;
        };
        let (project, slug) = (fe.project.clone(), fe.slug.clone());
        // Decided, the cursor goes on to what is left to decide; refused,
        // it stays.
        let next = (!matches!(decision, Decision::Reopen))
            .then(|| self.wd()?.diff.next_undecided(&id))
            .flatten();
        let finding = |g: &Self| {
            g.feature(&project, &slug)?
                .review
                .as_ref()?
                .finding(&id)
                .cloned()
        };
        let before = finding(self);
        self.decide_finding(&project, &slug, &id, decision);
        if finding(self) != before
            && let Some(fe) = self.wd_mut().and_then(|wd| wd.feature_mut())
        {
            fe.focus = next;
        }
        self.feature_findings_changed(&project, &slug);
    }

    /// The project and slug of the feature whose diff is open.
    fn feature_open(&self) -> Option<(String, String)> {
        let fe = self.feature_of()?;
        Some((fe.project.clone(), fe.slug.clone()))
    }

    /// Plan fixes in the open diff, at AI review: the findings to fix go to
    /// a fix plan, or it says what they wait for.
    pub(crate) fn feature_plan_fixes(&mut self) {
        if self.feature_of().is_some_and(|fe| fe.posts) {
            return self.show_warning(POSTED_LATER.into());
        }
        if let Some((project, slug)) = self.feature_open() {
            self.send_findings(&project, &slug);
        }
    }

    /// Make fixes in the open diff, at AI review: the findings to fix go to
    /// the Build agent, or it says what they wait for.
    pub(crate) fn feature_make_fixes(&mut self) {
        if self.feature_of().is_some_and(|fe| fe.posts) {
            return self.show_warning(POSTED_LATER.into());
        }
        if let Some((project, slug)) = self.feature_open() {
            self.make_finding_fixes(&project, &slug);
        }
    }

    /// Mark every undecided finding of the open diff to fix.
    pub(crate) fn feature_fix_all(&mut self) {
        if let Some((project, slug)) = self.feature_open() {
            self.fix_all_findings(&project, &slug);
        }
    }

    /// Ask for a comment on no line or file, in the open diff.
    pub(crate) fn feature_ask_comment(&mut self) {
        if let Some((project, slug)) = self.feature_open() {
            self.ask_add_comment(&project, &slug);
        }
    }

    /// Leave the open diff for the fix plan waiting for the user.
    pub(crate) fn feature_review_fix_plan(&mut self) {
        if let Some((project, slug)) = self.feature_open() {
            self.close_feature_diff(false);
            self.open_doc_tab(&project, &slug, DocFile::FixPlan);
        }
    }

    /// A comment of the user's on no line or file of feature `slug`, kept
    /// with their other comments to go with the fixes they plan at Code
    /// review; shown first in its diff if open.
    pub(crate) fn add_general_comment(&mut self, project: &str, slug: &str, text: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let Some(root) = feature.touched().next().map(|r| r.worktree.clone()) else {
            return self.show_warning("Nothing was changed yet to comment on".into());
        };
        let comment = Comment {
            root,
            path: String::new(),
            lines: Vec::new(),
            text: text.trim().to_owned(),
            made_in: Default::default(),
            flag: None,
        };
        let env = self.worktree_env();
        let open = self
            .wd_mut()
            .filter(|wd| (wd.feature()).is_some_and(|fe| fe.project == project && fe.slug == slug));
        if let Some(wd) = open {
            wd.diff.review.comments.push(comment);
            wd.diff.review_dirty = true;
            wd.place_findings(env);
            let at = wd.diff.review.own() - 1;
            wd.with_diff(env, |diff, ctx| diff.show_comment(at, ctx));
            self.feature_save_review();
        } else {
            if !self.code_comment_act(project, slug, DocCommentChange::Insert { comment }) {
                return;
            }
            let own = review::load_file(&store::dir(None, project, slug).join(COMMENTS));
            let key = (project.to_owned(), slug.to_owned());
            if let Some(counts) = self.code_reviews.get_mut(&key) {
                counts.comments = own.own();
            }
            // With no diff open its file is what counts them.
            self.probe_feature(project, slug);
        }
        self.show_success("Comment added, to go to Build when you make or plan fixes".into());
    }

    /// The findings of `project`'s `slug` changed: the open code review, if
    /// it is of that feature, shows them as the record has them.
    pub(crate) fn feature_findings_changed(&mut self, project: &str, slug: &str) {
        let findings = (self.feature(project, slug))
            .and_then(|f| f.review.as_ref())
            .map(|r| r.findings.clone())
            .unwrap_or_default();
        let env = self.worktree_env();
        if let Some(wd) = self.wd_mut()
            && let Some(fe) =
                (wd.feature_mut()).filter(|fe| fe.project == project && fe.slug == slug)
        {
            fe.findings = findings;
            wd.place_findings(env);
        }
    }

    /// Set the user's comment on finding `id` of the open code review; empty
    /// deletes it.
    pub(crate) fn feature_note_finding(&mut self, id: &str, text: &str) {
        let Some((project, slug)) = self.feature_open() else {
            return;
        };
        match text.is_empty() {
            true => self.delete_finding_comment(&project, &slug, id),
            false => {
                self.note_finding(&project, &slug, id, text);
            }
        }
    }

    /// Delete the user's own item `id` of the open code review.
    pub(crate) fn feature_delete_own(&mut self, id: &str) {
        let Some((project, slug)) = self.feature_open() else {
            return;
        };
        self.delete_own_finding(&project, &slug, id);
    }

    /// Edit finding `id` of the open code review, in the finding dialog.
    pub(crate) fn feature_edit_finding(&mut self, id: &str) {
        let Some(fe) = self.feature_of() else {
            return;
        };
        let (project, slug) = (fe.project.clone(), fe.slug.clone());
        self.ask_edit_finding(&project, &slug, id);
    }

    /// Approve Code review, unless something holds it up (said why).
    pub(crate) fn feature_approve(&mut self) {
        let Some(wd) = self.wd() else {
            return;
        };
        let Some(fe) = wd.feature() else {
            return;
        };
        let stage = self
            .feature(&fe.project, &fe.slug)
            .and_then(Feature::current);
        let Some(mut gate) = wd.approve_gate(stage) else {
            return;
        };
        // A press waits out a read under way: its files may have changed.
        let target = Target::Feature(fe.project.clone(), fe.slug.clone());
        gate.read &= !self.repos.wd_reads.busy(&target);
        if let Some(why) = approve_refusal(&gate) {
            return self.show_warning(why);
        }
        let (project, slug, back) = (fe.project.clone(), fe.slug.clone(), fe.back);
        self.flow_act::<()>(
            &project,
            &slug,
            crate::flow::Act::ReadAndTick {
                stage: Stage::CodeReview,
            },
        );
        self.close_feature_diff(back);
    }

    /// Send the user's comments (`text`, Markdown) to the Build agent, to
    /// plan their fixes first or, `unplanned`, to make them at once from a
    /// plan gerdr writes of them: once sent, they are deleted and the review
    /// closed. The agent shows only if it waits for its prompt
    /// (`show_build_agent`).
    pub(crate) fn feature_send_back(&mut self, text: String, unplanned: bool) {
        let Some(fe) = self.feature_of() else {
            return;
        };
        if fe.posts {
            return self.show_warning(POSTED_LATER.into());
        }
        let (project, slug, path) = (fe.project.clone(), fe.slug.clone(), fe.comments.clone());
        let stage = self.feature(&project, &slug).and_then(Feature::current);
        if let Some(why) = stage_refusal(stage) {
            return self.show_warning(why);
        }
        // What is kept to give back must be all that was sent. Saved now: once
        // the round is open the review on the page is no longer `wd`.
        self.feature_save_review();
        let again = Some(crate::features::stages::fix::FixStart::CodeReview {
            text: text.clone(),
            unplanned,
        });
        let what = "review comments";
        let started = match unplanned {
            true => self.comment_fixes_unplanned(&project, &slug, &path, &text, again),
            false => self.flow_act::<bool>(
                &project,
                &slug,
                crate::flow::Act::SendToBuild {
                    asked: Stage::CodeReview,
                    what: (what).into(),
                    text,
                    again,
                },
            ),
        };
        if !started {
            return;
        }
        let kept = self.flow_act::<Option<std::path::PathBuf>>(
            &project,
            &slug,
            crate::flow::Act::KeepComments,
        );
        let opened = kept.is_some();
        if let Some(copy) = kept {
            let ids = (0..review::load_file(&copy).comments.len())
                .map(review::comment_id)
                .collect();
            let back = crate::feature::fix_round::GiveBack::Comments { copy, ids };
            self.flow_act::<()>(
                &project,
                &slug,
                crate::flow::Act::FixRoundGivesBack { back },
            );
        }
        self.code_review_round_opened(&project, &slug, opened);
        self.code_comment_act(&project, &slug, DocCommentChange::Clear);
        self.sent_comments_gone(&project, &slug);
        self.close_feature_diff(false);
        // Not sent: its plan waits on the page, with what was said of why.
        if !unplanned
            || self.flow_act::<bool>(&project, &slug, crate::flow::Act::MakeUnplannedFixes)
        {
            self.show_build_agent(&project, &slug);
        }
    }

    /// Open feature `slug`'s round of its Code review comments (saved at
    /// `path`, `text` as sent) with the plan gerdr writes of them, one fix
    /// each, as written. Whether it opened; a failure says so.
    fn comment_fixes_unplanned(
        &mut self,
        project: &str,
        slug: &str,
        path: &Path,
        text: &str,
        again: Option<crate::features::stages::fix::FixStart>,
    ) -> bool {
        let Some(f) = self.feature(project, slug) else {
            return false;
        };
        let names = self.projects.names(f);
        let label =
            |root: &Path| (f.touched().find(|r| r.worktree == root)).map(|r| names.label(r));
        let mut plan = crate::feature::fix_round::header(
            &f.title,
            "Code review's comments, sent to fix with no plan asked for: each is the user's, as written. Read the code each is about before you change it.",
        );
        plan.push_str(&review::plan_items(&review::load_file(path), label));
        let what = "review comments";
        (self.flow_act::<Option<std::path::PathBuf>>(
            project,
            slug,
            crate::flow::Act::FixInput {
                what: (what).into(),
                text: text.into(),
                again,
            },
        ))
        .is_some_and(|input| {
            self.flow_act::<bool>(
                project,
                slug,
                crate::flow::Act::StartUnplannedFixRound {
                    asked: Stage::CodeReview,
                    what: (what).into(),
                    input,
                    plan: (&plan).into(),
                },
            )
        })
    }

    /// Feature `slug`'s comments went to Build: they are gone from its diff
    /// wherever that is, the one on its page included, which `wd` can't reach
    /// with the round open, and from what counts them.
    fn sent_comments_gone(&mut self, project: &str, slug: &str) {
        let of = |wd: &mut crate::git::worktrees::diff::WorktreeDiff| {
            (wd.feature()).is_some_and(|fe| fe.project == project && fe.slug == slug)
        };
        let popup = self.repos.worktree.as_mut();
        let page = (self.ui.overlays.feature_tab.panel.as_mut()).and_then(|p| p.review_mut());
        let open = (popup.into_iter().chain(page)).filter_map(|wd| of(wd).then_some(wd));
        for wd in open {
            wd.diff.review.comments.retain(|c| c.flag.is_some());
            wd.diff.review_dirty = false;
        }
        self.notes_are(project, slug, Vec::new());
    }

    /// Whether a diff of feature `slug` is open, over the app or on its page:
    /// only then does `code_reviews` know more than its file does.
    pub(crate) fn diff_open_of(&self, project: &str, slug: &str) -> bool {
        let of = |wd: &crate::git::worktrees::diff::WorktreeDiff| {
            (wd.feature())
                .is_some_and(|fe| fe.project == project && fe.slug == slug && fe.span.is_none())
        };
        self.repos.worktree.as_ref().is_some_and(of)
            || (self.ui.overlays.feature_tab.panel.as_ref())
                .and_then(|panel| panel.review.as_deref())
                .is_some_and(of)
    }

    /// Feature `slug`'s Code review just started a fix round, its comments
    /// `kept` for the page to show: the page goes to its fixes whatever view was
    /// picked last, and they show at once.
    fn code_review_round_opened(&mut self, project: &str, slug: &str, kept: bool) {
        if kept {
            self.flow_act::<()>(project, slug, crate::flow::Act::CommentFixRound);
        }
        if let Some(panel) = self.ui.overlays.feature_tab.on_mut(project, slug) {
            panel.review_view_by_stand();
        }
        self.probe_feature(project, slug);
    }

    /// Send the user's changes to the comments in the open code review, if
    /// any: the flow daemon writes them (`Act::CodeComment`), each change
    /// as its own command, and the review then shows what it has; why not
    /// is said.
    pub(crate) fn feature_save_review(&mut self) {
        let Some(wd) = self.wd_mut().filter(|wd| {
            wd.diff.review_dirty && (wd.feature()).is_some_and(|fe| fe.span.is_none())
        }) else {
            return;
        };
        wd.diff.review_dirty = false;
        let Some((project, slug)) = wd.feature().map(|f| (f.project.clone(), f.slug.clone()))
        else {
            return;
        };
        self.send_comment_changes(&project, &slug, |change| crate::flow::Act::CodeComment {
            change,
        });
        self.code_review_counted();
    }

    /// Have the flow daemon make `change` to feature `slug`'s Code review
    /// comments; whether it did, why not said.
    pub(crate) fn code_comment_act(
        &mut self,
        project: &str,
        slug: &str,
        change: DocCommentChange,
    ) -> bool {
        let act = crate::flow::Act::CodeComment { change };
        self.comment_act(project, slug, act).is_ok()
    }

    /// Feature `slug`'s Code review comments changed at the flow daemon (a
    /// browser's, or comments back from a dropped round): its open review
    /// takes them in, unless one is being written there, and what counts
    /// them says so.
    pub(crate) fn code_comments_saved(&mut self, project: &str, slug: &str) {
        let (popup_env, page_env) = (self.worktree_env(), self.inline_env());
        let of = |wd: &&mut crate::git::worktrees::diff::WorktreeDiff| {
            (wd.feature()).is_some_and(|fe| fe.project == project && fe.slug == slug)
        };
        let popup = self.repos.worktree.as_mut().map(|wd| (wd, popup_env));
        // Its tab's review too while another tab shows (its panel parked).
        let page = (self.ui.overlays.feature_tab)
            .panel_of_mut(project, slug)
            .and_then(|p| p.review_mut())
            .map(|wd| (wd, page_env));
        for (wd, env) in popup.into_iter().chain(page).filter(|(wd, _)| of(wd)) {
            wd.take_saved_review();
            if wd.read {
                wd.place_findings(env);
            }
        }
        let path = store::dir(None, project, slug).join(COMMENTS);
        self.notes_are(project, slug, review::load_file(&path).comments);
    }

    /// Close the open code review: back to the page of the feature panel it
    /// was opened from when `back`.
    pub(crate) fn close_feature_diff(&mut self, back: bool) {
        let Some(fe) = self.feature_of() else {
            return;
        };
        let (project, slug) = (fe.project.clone(), fe.slug.clone());
        self.close_worktree_diff();
        if back {
            self.back_to_feature(&project, &slug);
        }
    }

    /// Close the open code review as Esc does.
    pub(crate) fn close_feature_review(&mut self) {
        let back = self.feature_of().is_some_and(|f| f.back);
        self.close_feature_diff(back);
    }

    /// What the feature panel's Code review row says of feature `slug`:
    /// "3 of 7 files viewed · 2 comments", once its diff was read; before,
    /// how many files were viewed, if any.
    pub fn code_review_line(&self, project: &str, slug: &str) -> Option<String> {
        if let Some(counts) = self
            .code_reviews
            .get(&(project.to_owned(), slug.to_owned()))
        {
            return line(counts);
        }
        match self.feature(project, slug)?.viewed.0.len() {
            0 => None,
            1 => Some("1 file viewed".into()),
            n => Some(format!("{n} files viewed")),
        }
    }
}
