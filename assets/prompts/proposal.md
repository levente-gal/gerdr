Write your proposals to {{proposal.path}}, one section per proposal, each a
small brief of its own, so a teammate can take any one without the others:

```
## Proposal 1: <short title, as an issue's title>

### Outcome
What the next features gain, in a few sentences.

### In scope
What changes, and where.

### Out of scope
What you considered and left out, and why.

### Acceptance criteria
- **<name>**: Given …, when …, then … — a line a reviewer can check, such
  as "Given code like finding r2-3, when the lint runs, then it fails".

### Evidence
The ids that show the problem: findings (`r2-3`), comments (`C1`), fix
rounds ("fix round 2"), criteria that failed (`AC-4`), files and lines.
```

Number them in order of what they are worth. Once the user approves them,
each becomes an issue on the team's tracker for anyone to start, or they
all become one feature.
{{#if proposal.open}}

The team's open issues, ready for anyone to start, are listed in
{{proposal.open}}. Read it before you write: leave out a proposal one of
them already covers, and name that issue in the chat instead.
{{/if}}
