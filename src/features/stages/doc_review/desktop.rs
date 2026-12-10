//! What a gerdr with a window adds to `doc_review`.

use super::*;
use crate::{Gerdr, features::Job, git::worktrees::diff::FileOwner, ui::toast::Level};

impl Gerdr {
    /// How `file` of feature `slug`, as `text` when read, stands now, by the
    /// latest probe of its files.
    fn doc_stands(
        &self,
        project: &str,
        slug: &str,
        file: DocFile,
        text: Option<&str>,
    ) -> DocStands {
        let feature = self.feature(project, slug);
        let none = Docs::default();
        let docs = self.feature_docs(project, slug).unwrap_or(&none);
        let running = self.busy_with(project, slug, Job::Verify).is_some();
        // Its agent working on it again: nothing to approve or send back yet.
        let writing =
            file == DocFile::Retro && feature.is_some_and(|f| self.view.retro_agent(f).busy());
        let filing = file.filing(feature, text);
        DocStands {
            // A retro's text says whether any of it is left to file.
            state: match file {
                DocFile::Retro => {
                    let progress = filing.as_ref().map(|(_, p)| *p);
                    crate::features::retro::state_as(feature, progress, writing)
                }
                _ => file.state(feature, running, docs, crate::feature::now()),
            },
            // Comments wait while its agent writes it again: none filed yet.
            locked: match &filing {
                Some((_, Progress::Open)) if writing => Some(crate::features::retro::WRITING),
                Some((origin, progress)) => origin.locked(*progress),
                None => file.locked(feature, docs),
            },
            filing: filing.map(|(_, progress)| progress),
            standing: file.standing(feature, docs),
            current: feature.and_then(Feature::current),
        }
    }

    /// Bring what the shown file's tab says of its stage up to date: the
    /// next stage may have just locked it.
    pub(crate) fn doc_stand(&mut self) {
        let Some(doc) = self.doc_of() else {
            return;
        };
        // A chat's plan stands by its agent's ask, not a feature.
        if let Some(chat) = &doc.chat {
            let waits = self.plan_ask_waits(&chat.pane_id, &chat.item_id);
            if let Some(doc) = self.wd_mut().and_then(|wd| wd.doc_mut())
                && let Some(chat) = doc.chat.as_mut()
                && chat.waits != waits
            {
                chat.waits = waits;
                doc.state = chat_plan_state(waits);
            }
            return;
        }
        let stands = self.doc_stands(&doc.project, &doc.slug, doc.file, doc.text.as_deref());
        if let Some(doc) = self.wd_mut().and_then(|wd| wd.doc_mut()) {
            doc.state = stands.state;
            doc.locked = stands.locked;
            doc.filing = stands.filing;
            doc.standing = stands.standing;
            doc.current = stands.current;
        }
    }

    /// `file` of feature `slug` read, as a review shows it.
    pub(crate) fn read_doc(
        &self,
        project: &str,
        slug: &str,
        file: DocFile,
    ) -> Result<(DocOf, String), Failed> {
        // Of no feature: it opens from its chat (`open_chat_plan`).
        if let DocFile::ChatPlan(_) = file {
            return Err(Failed::Warning("A chat's plan opens from its chat".into()));
        }
        if let DocFile::Proposal(_) = file {
            return Err(Failed::Warning(
                "Proposals open from the Features menu".into(),
            ));
        }
        let dir = store::dir(None, project, slug);
        let Some(path) = file.path(&dir) else {
            let stage = file.stage().label();
            return Err(Failed::Warning(format!("{stage} has no file to review")));
        };
        let Some(feature) = self.feature(project, slug) else {
            return Err(Failed::Warning("That feature is gone".into()));
        };
        let title = feature.title.clone();
        // Named by its path when its kind has no one name.
        let name = (file.name().map(str::to_owned))
            .or_else(|| Some(path.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_default();
        if file == DocFile::Findings {
            write_findings(feature, &path)?;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Err(match file {
                    DocFile::Evidence => {
                        Failed::Warning("No evidence yet: Run checks first".into())
                    }
                    DocFile::Research(id) => {
                        Failed::Warning(format!("Research R{id} isn't answered yet"))
                    }
                    DocFile::Decisions => {
                        Failed::Warning(format!("No decisions yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::BuildLog => {
                        Failed::Warning(format!("No build log yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::PlanChanges => {
                        Failed::Warning(format!("No final plan yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::Suggestions => {
                        Failed::Warning(format!("No plan yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::DraftChanges(_, k) => {
                        Failed::Warning(format!("Draft {k} of {name} wasn't kept"))
                    }
                    DocFile::Findings => {
                        Failed::Warning(format!("No AI review yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::ConflictPlan(_) => {
                        Failed::Warning("The plan isn't written yet".into())
                    }
                    DocFile::Retro => Failed::Warning(crate::features::retro::NONE_YET.into()),
                    DocFile::Proposal(_) => {
                        Failed::Warning("Its agent hasn't written the proposals yet".into())
                    }
                    DocFile::ChatPlan(_) => {
                        Failed::Warning("A chat's plan opens from its chat".into())
                    }
                    DocFile::Stage(_) | DocFile::FixPlan => {
                        Failed::Error(format!("No {name} yet for \u{201c}{title}\u{201d}"))
                    }
                });
            }
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                return Err(Failed::Error(format!("Couldn't read {name}: {err}")));
            }
        };
        let stands = self.doc_stands(project, slug, file, Some(&text));
        let base = match file {
            DocFile::PlanChanges => Some(read_base(&dir)?),
            DocFile::DraftChanges(stage, k) => Some(read_draft(&dir, stage, k - 1)?),
            _ => None,
        };
        let doc = DocOf {
            project: project.to_owned(),
            slug: slug.to_owned(),
            file,
            path,
            comments: file.comments(&dir),
            title,
            state: stands.state,
            text: None,
            locked: stands.locked,
            filing: stands.filing,
            standing: stands.standing,
            current: stands.current,
            base,
            // Laid on the plan once it is read (`place_suggestions`).
            suggestions: (file == DocFile::Suggestions)
                .then(|| crate::features::stages::plan_doc::SuggestionsOf::of(Some(feature), None)),
            chat: None,
        };
        Ok((doc, text))
    }

    /// Say why a file couldn't be opened.
    pub(crate) fn show_failed(&mut self, failed: Failed) {
        match failed {
            Failed::Warning(text) => self.show_warning(text),
            Failed::Error(text) => self.show_error(text),
        }
    }

    /// Show feature `slug`'s `evidence.md` (see `feature::verify`) in the
    /// same view, read-only, without Approve or Send back.
    pub fn open_evidence(&mut self, project: &str, slug: &str) {
        self.open_doc_tab(project, slug, DocFile::Evidence);
    }

    /// The file under review, if one is open.
    fn doc_of(&self) -> Option<&DocOf> {
        self.wd()?.doc()
    }

    /// Read the file under review again, and where its stage stands: a
    /// new text is shown where it stood, its comments found again.
    pub(crate) fn doc_review_read(&mut self) {
        let Some(doc) = self.doc_of() else {
            return;
        };
        // Written again from the record: its findings may be decided since.
        if doc.file == DocFile::Findings
            && let Some(feature) = self.feature(&doc.project, &doc.slug)
            && let Err(failed) = write_findings(feature, &doc.path)
        {
            return self.show_failed(failed);
        }
        let Some(doc) = self.doc_of() else {
            return;
        };
        // A chat's plan is its card's text: no file to read again.
        if let DocFile::ChatPlan(_) = doc.file {
            return self.doc_stand();
        }
        let read = read(&doc.path, &doc.name());
        // The plan the changes are against may have changed too.
        let base = (doc.file == DocFile::PlanChanges).then(|| {
            let dir = store::dir(None, &doc.project, &doc.slug);
            read_base(&dir).ok()
        });
        self.doc_stand();
        if let Some(Some(base)) = base
            && let Some(doc) = self.wd_mut().and_then(|wd| wd.doc_mut())
            && doc.base.as_ref() != Some(&base)
        {
            doc.base = Some(base);
            doc.text = None;
        }
        let env = self.worktree_env();
        let Some(wd) = self.wd_mut() else {
            return;
        };
        wd.set_doc(read, env);
        // A comment made in a browser shows here too.
        wd.take_saved_review();
    }

    /// Save the review comments on the file under review, if they
    /// changed; a failure says so. A feature's go to the flow daemon, which
    /// writes them (`Act::DocComment`), each change as its own command, and
    /// the tab then shows what it has; those of no feature (a chat's plan,
    /// a run's proposals) are written here.
    pub(crate) fn doc_save_review(&mut self) {
        let Some(wd) = self
            .wd_mut()
            .filter(|wd| wd.diff.review_dirty && wd.doc().is_some())
        else {
            return;
        };
        wd.diff.review_dirty = false;
        let Some(doc) = wd.doc().cloned() else {
            return;
        };
        if !is_feature_file(&doc.slug, doc.file) {
            let review = wd.diff.review.clone();
            return self.doc_write_review(&doc.comments, &review);
        }
        let file = doc.file;
        self.send_comment_changes(&doc.project, &doc.slug, |change| {
            crate::flow::Act::DocComment { file, change }
        });
    }

    /// Send the user's changes to the comments in the open review, each as
    /// the command `act` makes of it, then show the flow daemon's comments.
    /// A change refused keeps its words in the tab, as a comment still to
    /// send; one never done (the daemon down) keeps all the tab's comments,
    /// to send at the next save.
    pub(crate) fn send_comment_changes(
        &mut self,
        project: &str,
        slug: &str,
        act: impl Fn(DocCommentChange) -> crate::flow::Act,
    ) {
        let Some(wd) = self.wd_mut() else {
            return;
        };
        let (own, saved) = (wd.diff.review.without_findings().comments, wd.saved.clone());
        let sent = send_changes(saved, &own, |change| {
            self.comment_act(project, slug, act(change))
        });
        let Some(wd) = self.wd_mut() else {
            return;
        };
        if sent.failed {
            wd.saved = sent.saved;
            wd.diff.review_dirty = true;
        } else {
            wd.take_saved_keeping(sent.kept);
        }
    }

    /// Have the flow daemon make a change to a feature's comments by `act`:
    /// done, or why not, said.
    pub(crate) fn comment_act(
        &mut self,
        project: &str,
        slug: &str,
        act: crate::flow::Act,
    ) -> Result<(), Unsent> {
        let Some(why) = self.flow_try::<Option<String>>(project, slug, act)? else {
            return Ok(());
        };
        match why == COMMENT_CHANGED {
            true => self.show_warning(why),
            false => self.toast(why, Level::Error),
        }
        Err(Unsent::Refused)
    }

    /// Keep `review` as the comments at `path` (an empty one deletes it),
    /// saying so when that fails: of a file of no feature, kept here.
    fn doc_write_review(&mut self, path: &Path, review: &Review) {
        if let Err(err) = review::save_file(path, review) {
            tracing::warn!("saving {}: {err}", path.display());
            let what = match review.is_empty() {
                true => "delete",
                false => "save",
            };
            self.toast(format!("Couldn't {what} the review: {err}"), Level::Error);
        }
    }

    /// Approve the file under review: asked first when comments on it
    /// would go unsent.
    pub(crate) fn doc_approve(&mut self) {
        let Some(wd) = self.wd() else {
            return;
        };
        let Some(doc) = wd.doc().cloned() else {
            return;
        };
        let count = wd.diff.review.comments.len();
        // A project run's proposals, or a feature's retro: filed for the
        // team, or a feature.
        let proposals = match doc.owner() {
            // A chat's plan: allowed as the chat's Allow, while its agent waits.
            FileOwner::Chat(chat) => {
                let (pane, item) = (chat.pane_id.clone(), chat.item_id.clone());
                if !self.plan_ask_waits(&pane, &item) {
                    return self.show_warning(CHAT_PLAN_NOTHING_WAITS.into());
                }
                if count > 0 {
                    return self.ask_allow_plan_unsent(pane, item, count);
                }
                return self.allow_chat_plan_now(&pane, &item);
            }
            FileOwner::Run(_) => true,
            FileOwner::Feature { .. } => doc.file == DocFile::Retro,
        };
        if proposals {
            if let Some(origin) = self.proposals_origin(&doc.project, &doc.slug, doc.file) {
                self.approve_proposals(origin);
            }
            return;
        }
        if doc.file == DocFile::FixPlan {
            if let Some(why) = self.fixes_refusal(&doc.project, &doc.slug) {
                return self.show_warning(why);
            }
            if count > 0 {
                let back = !doc.state.contains(STOPPED);
                return self.ask_make_fixes_unsent(doc.project, doc.slug, count, back);
            }
            return self.make_fixes_now(&doc.project, &doc.slug);
        }
        // The plan is approved already: what its suggestions come to is the
        // final plan.
        if doc.file == DocFile::Suggestions {
            return self.flow_act::<()>(&doc.project, &doc.slug, crate::flow::Act::WriteFinalPlan);
        }
        // A plan of conflicts approved: resolved as planned.
        if let DocFile::ConflictPlan(_) = doc.file {
            return self.approve_conflict_plan(&doc.project, &doc.slug, doc.file);
        }
        self.approve_doc(&doc.project, &doc.slug, doc.file.stage());
    }

    /// Allow the plan of item `item_id` pane `pane_id`'s agent waits on,
    /// from its review: its comments deleted, the pane's tab shown.
    pub(crate) fn allow_chat_plan_now(&mut self, pane_id: &str, item_id: &str) {
        if !self.plan_ask_waits(pane_id, item_id) {
            return self.show_warning(CHAT_PLAN_NOTHING_WAITS.into());
        }
        self.allow_plan(pane_id);
        self.chat_plan_done(item_id);
    }

    /// The comments on plan item `item_id` went to its agent, or were let
    /// go: deleted, as a feature's file's are once done with (`doc_done`).
    fn chat_plan_done(&mut self, item_id: &str) {
        let file = DocFile::ChatPlan(crate::chat::plan_review::key(item_id));
        let project = (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .filter_map(|tab| tab.review()?.wd.doc())
            .find(|d| d.file == file)
            .map(|d| d.project.clone());
        self.doc_done(&project.unwrap_or_default(), "", file);
    }

    /// Approve `stage`'s file of feature `slug`, from its review or from
    /// the stage's page: asked first when comments on it would go unsent,
    /// refused while its tab has one being written.
    pub(crate) fn approve_doc(&mut self, project: &str, slug: &str, stage: Stage) {
        let count = match self.doc_comments(project, slug, DocFile::Stage(stage)) {
            Ok(review) => review.comments.len(),
            Err(why) => return self.show_warning(why.into()),
        };
        // Not ready: said before its comments are asked about.
        if let Some(why) = self.view.approve_refusal(project, slug, stage) {
            return self.show_warning(why);
        }
        if count > 0 {
            let name = artifacts::name(stage).unwrap_or("its file");
            let (project, slug) = (project.to_owned(), slug.to_owned());
            return self.ask_approve_unsent(project, slug, stage, name, count);
        }
        self.approve_doc_now(project, slug, stage);
    }

    /// The comments on `file` of feature `slug`: its open review's, else
    /// those saved with it. Refused while its tab has one being written.
    pub(crate) fn doc_comments(
        &self,
        project: &str,
        slug: &str,
        file: DocFile,
    ) -> Result<Review, &'static str> {
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file == file;
        let tab = (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .filter_map(|tab| tab.review())
            .map(|r| &r.wd)
            .find(|wd| wd.doc().is_some_and(is_it));
        match tab {
            Some(wd) if wd.diff.editing.is_some() => Err(crate::git::worktrees::diff::DRAFT_OPEN),
            Some(wd) => Ok(wd.diff.review.clone()),
            None => {
                let dir = store::dir(None, project, slug);
                Ok(review::load_file(&file.comments(&dir)))
            }
        }
    }

    /// Approve `stage` of feature `slug`: the stage marked done, then its
    /// review comments deleted and its review closed if open. A refused
    /// approval keeps both.
    pub(crate) fn approve_doc_now(&mut self, project: &str, slug: &str, stage: Stage) {
        if self.flow_act::<bool>(project, slug, crate::flow::Act::Approve { stage }) {
            self.doc_done(project, slug, DocFile::Stage(stage));
        }
    }

    /// The fix plan of feature `slug` is approved: the fixes go, then its
    /// comments are deleted and its review closed; the agent shows only if
    /// it waits for its prompt (`show_build_agent`). A refusal keeps them all.
    pub(crate) fn make_fixes_now(&mut self, project: &str, slug: &str) {
        if let Some(why) = self.fixes_refusal(project, slug) {
            return self.show_warning(why);
        }
        if self.flow_act::<bool>(project, slug, crate::flow::Act::MakeFixes) {
            self.doc_done(project, slug, DocFile::FixPlan);
            self.close_done_doc_tabs(project, slug, |file| file == DocFile::FixPlan);
            self.show_build_agent(project, slug);
        }
    }

    /// See `View::fixes_refusal`.
    fn fixes_refusal(&self, project: &str, slug: &str) -> Option<String> {
        self.view.fixes_refusal(project, slug)
    }

    /// Send the file under review back to its agent with `comments`
    /// (Markdown): its comments deleted, the review closed.
    pub(crate) fn doc_send_back(&mut self, comments: String) {
        let Some(doc) = self.doc_of().cloned() else {
            return;
        };
        // A chat's plan: to its agent, as why its ask is denied or a line.
        // One refused keeps the comments.
        if let Some(chat) = doc.chat {
            return match self.send_plan_back(&chat.pane_id, &chat.item_id, &comments) {
                Ok(()) => self.chat_plan_done(&chat.item_id),
                Err(why) => {
                    tracing::warn!("sending plan {} back: {why}", chat.item_id);
                    self.show_error(format!("Couldn't send the comments: {why}"))
                }
            };
        }
        let sent = (self.wd())
            .map(|wd| drafts_comments(&wd.diff.review))
            .unwrap_or_default();
        self.send_back_doc(&doc.project, &doc.slug, doc.file, comments, sent);
    }

    /// Send `file` of feature `slug` back to its agent with `comments`
    /// (Markdown), from its review or the phone: its comments deleted, its
    /// review closed. `sent`: the comments it holds, kept with the draft
    /// they are on, for its card.
    pub(crate) fn send_back_doc(
        &mut self,
        project: &str,
        slug: &str,
        file: DocFile,
        comments: String,
        sent: Vec<crate::feature::fix_round::Asked>,
    ) {
        // Of no feature: its review sends it (`doc_send_back`).
        if let DocFile::ChatPlan(_) = file {
            return;
        }
        if matches!(file, DocFile::Proposal(_) | DocFile::Retro) {
            if let Some(origin) = self.proposals_origin(project, slug, file) {
                self.send_back_proposals(origin, comments);
            }
            return;
        }
        if file == DocFile::FixPlan {
            return self.flow_act::<()>(
                project,
                slug,
                crate::flow::Act::FixPlanSendBack { comments },
            );
        }
        // The suggestions' notes go back to their reviewer.
        if file == DocFile::Suggestions {
            return self.flow_act::<()>(project, slug, crate::flow::Act::AskReviewer);
        }
        if let DocFile::ConflictPlan(_) = file {
            return self.send_back_conflict_plan(project, slug, file, comments);
        }
        // One no longer waiting is refused there: the comments stay.
        let waiting = self
            .feature(project, slug)
            .is_some_and(|f| f.status == Status::Open && f.current() == Some(file.stage()));
        if waiting {
            self.doc_done(project, slug, file);
        }
        self.flow_act::<()>(
            project,
            slug,
            crate::flow::Act::SendBack {
                stage: file.stage(),
                comments,
            },
        );
        let stage = file.stage();
        let act = crate::flow::Act::SentBackComments { stage, sent };
        self.flow_act::<()>(project, slug, act);
    }

    /// `file` of feature `slug` is approved or sent back: its comments
    /// deleted, in the file and in its tab if it has one, and that tab, if
    /// it shows, gives way to the feature's. The tab stays, for the next
    /// look at the file; a run's proposals, of no feature, close theirs.
    pub(crate) fn doc_done(&mut self, project: &str, slug: &str, file: DocFile) {
        let dir = store::dir(None, project, slug);
        if is_feature_file(slug, file) {
            let act = crate::flow::Act::DocComment {
                file,
                change: DocCommentChange::Clear,
            };
            // Why not is said; the comments then stay, to look at again.
            self.comment_act(project, slug, act).ok();
        } else {
            self.doc_write_review(&file.comments(&dir), &Review::default());
        }
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file == file;
        let tabs = self.workspaces.iter_mut().flat_map(|ws| &mut ws.tabs);
        for wd in tabs.filter_map(|tab| tab.review_mut()).map(|r| &mut r.wd) {
            if wd.doc().is_some_and(is_it) {
                wd.diff.review = Review::default();
                wd.diff.review_dirty = false;
                wd.saved.clear();
            }
        }
        let shown = self.doc_of().filter(|d| is_it(d));
        let Some((run, to)) = shown.map(|d| {
            (
                matches!(d.owner(), FileOwner::Run(_)),
                d.owner().gives_way(),
            )
        }) else {
            return;
        };
        self.doc_review_read();
        // A run's proposals are done with: their tab closes, and gives way
        // as it does.
        if run {
            if let Some(t) = self.workspace().map(|ws| ws.active_tab) {
                self.close_tab(t);
            }
        } else {
            self.give_way(to);
        }
    }

    /// Read `file` of feature `slug` again if its tab shows.
    pub(crate) fn doc_reread_shown(&mut self, project: &str, slug: &str, file: DocFile) {
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file == file;
        if self.doc_of().is_some_and(is_it) {
            self.doc_review_read();
        }
    }
}
