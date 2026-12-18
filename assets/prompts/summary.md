Please write a short summary of the feature “{{feature.title}}” for the people who will review and merge it. It becomes the body of its pull requests and the message of its squash commit.

Read the brief at {{brief.path}} and the plan at {{plan.path}}. Then read what the feature changed, in each repository it changes:
{{summary.diffs}}
{{#if summary.context}}

These pull requests are under review, not part of this change: read them for context only, and leave them out of the summary. Say only that the change goes with them.
{{summary.context}}
{{/if}}

Write the summary to exactly {{summary.path}}, in Markdown, and nothing else in that file:
- First a paragraph of two or three sentences: what the feature does for its users, in plain words.
- Then a paragraph on how it is built: the main changes and where they are, and what a reviewer should look at closely.
{{#if summary.danger}}
- Then a last line, word for word: `Merge danger: {{summary.danger}}`
{{/if}}
- No headings, no lists of files, and nothing the diff doesn't show.

Do not change any code, do not commit and do not push. Then stop.
