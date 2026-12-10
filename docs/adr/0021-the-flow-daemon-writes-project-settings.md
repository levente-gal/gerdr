# 0021: The flow daemon writes a project's settings

Status: accepted

## Context

A project's settings (its `workflow`, start and stop commands and ticket repositories) were in its project file, `projects/<id>.json`, which only the desktop wrote (ADR 0018: "gerdr still writes the project file"). A browser could not change them, and nothing in either client showed `workflow.agents`: the only way to change a stage's agent for every feature was to edit the file by hand. A project settings page is coming to the desktop and to the web client. Two writers of `<id>.json` would clash: the desktop refuses to save over a file changed outside it.

## Decision

The flow daemon is the one writer of a project's settings, kept in a file of their own: `projects/<id>.settings.json` (`projects::settings`).

- `Request::Settings { project }` answers them. `Request::SetSettings { project, settings, base }` replaces them all, unless the file no longer holds the settings of stamp `base`: then it answers what the file holds, and the change is not made. Every client showing the project is sent each change (`Reply::Settings`).
- The desktop does not send each setting itself. After every event it looks for projects whose settings differ from the daemon's last (`Store::settings_to_send`) and sends them. So every place that changes a setting through the store goes through the daemon, with no change at that place.
- `Store::load` puts the settings file over the project file's keys. On a reload, keys edited by hand in `<id>.json` are kept and sent to the daemon, so editing the file still works.
- The first time, the daemon makes the file from `<id>.json` (`settings::held`): every 10 s for each project with no settings file, and on any settings request.
- The settings file also holds the project's `shared_base`, the shared file as the user last took or ported it. It is no setting, but the web client ports and takes too, and an old base would have a desktop take the team's value over the user's. The web server writes the shared file itself on Port, as a desktop does.
- `<id>.json` still holds the same keys, as the desktop last had them. A project removed takes its settings file along.

## Why

- One writer: a change made in a browser is not lost to the desktop's next save, and each file has a single writer, so no merge code is needed.
- Sending what differs after each event reaches every existing writer (machines panel, inbox, shared sync, the project settings panel) with no change to any of them.

## Consequences

- While the daemon is down a change stays in memory and in `<id>.json`, and is sent when it runs again. A gerdr started before that reads the settings file over it, and the change is lost.
- A change sent on settings another client changed first is refused: the desktop takes the daemon's and says so.
- An edit of `<id>.json` made while gerdr is closed is lost on the next start, once the settings file exists.
- A gerdr older than this reads `<id>.json`'s keys, current as of this desktop's last save.
- `PROTOCOL` went to 12.
