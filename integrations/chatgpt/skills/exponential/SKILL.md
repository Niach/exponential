---
name: exponential
description: "Work in Exponential, the issue tracker: find, read, summarize, create and update issues on the person's boards, comment, label, and read their notifications. Use when the person mentions Exponential, an issue key like WEB-12, one of their boards, or asks to track work there."
---

# Exponential

Exponential is an issue tracker. A person belongs to one or more **teams**; each
team keeps its work as **issues** on **boards**. An issue has a key (`WEB-12`:
the board's prefix and a number), a title, a Markdown description, a status, a
priority (`urgent`, `high`, `medium`, `low` or `none`), an assignee, labels, a
due date and comments.

Act on what the person asks for. Read what you need to answer; create, change
or comment only when they asked for exactly that.

## Finding things

- `list_teams` lists the teams this connection may see. If it is empty, the
  person granted no team when connecting: say so, and that they can reconnect
  and choose teams on the consent screen.
- `list_boards` gives each board's id, name and key prefix. Find a board by
  its name or prefix before `create_issue`; if several fit, ask which one.
- `search_issues` finds issues, most recently updated first. It returns open
  issues unless `includeClosed` is true or a `status` is given. `assignee: "me"`
  is the person themselves, `"nobody"` is unassigned.
- `get_issue` reads one issue in full with its latest comments; `list_comments`
  reads the whole discussion when there are more.

An issue's key works wherever a tool takes an issue. Never guess a key, a
board or a person: look them up.

## Changing things

- `create_issue` needs a board and a title. If a very similar open issue
  exists, nothing is created and the similar issues come back: show them and
  ask whether to comment there instead, or create it anyway (`createAnyway`).
- `update_issue` changes only the fields you pass; the old values are
  replaced. A team's own statuses come from `list_statuses` (pass `statusId`);
  the common ones also work by name (`backlog`, `in_progress`, `in_review`,
  `done`, `cancelled`).
- Assign with a member's id from `list_members`. Mention someone in a comment
  or description by their email after an @, for example
  `@sam@example.com`; they get notified.
- Labels belong to a team: `list_labels`, then `add_label` or `remove_label`.

Descriptions and comments are Markdown. Write them in the person's words and
language; do not add content they did not ask for.

## What the plugin does not do

It cannot delete issues, comments or boards, merge or close pull requests,
change team settings, or invite people. Say so plainly when asked, and point to
Exponential itself (app.exponential.at) for those.

## Answering

Name issues by key and title. When you list many, group them the way the
person asked (by status, assignee or board) and keep it short. After a change,
say what changed in one line, with the issue's key.
