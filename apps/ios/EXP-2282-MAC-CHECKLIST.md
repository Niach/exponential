# EXP-2282 Mac checklist (temporary; the iOS child deletes it in its final commit)

Goal: prove on iOS that a genUI chat card's `href`s open in-app, including a
`~/sessions/<id>` Row whose session lives in ANOTHER of the viewer's teams
(the new `sessionTeamCases` rule in `LinkOpener.sessionLanding`).

1. `df -h /System/Volumes/Data` first; report if < 15 GB.
2. ExpCore: `cd apps/ios/ExpCore && swift test --filter AppLinkTests` (must pass,
   incl. `testEverySessionTeamCaseLandsTheSame`).
3. Compile the app target (the LinkOpener change): xcodebuild build for a simulator.
4. Isolated stack (own compose project + ports, never the shared one), `bun run migrate`,
   apply `apps/web/src/db/out/custom/0001_triggers.sql` by hand, `bun run seed:screenshots`,
   web dev server; demo login demo@exponential.at / screenshots-demo.
5. Scenario SQL: the block below (psql into the isolated DB). It adds an Acme Labs chat
   "Benchmark the image pipeline" (id a2282000-…-0001) and an agent card
   "Needs you: 2 open decisions" in Acme's "Sort today's widget reports" chat
   (be4bcc34-…) with: Row → `~/sessions/<Acme Labs chat>` (cross-team), Row →
   `~/sessions/<Acme chat>`, Link → `~/issues/APP-1`, Markdown links (in-app + docs.rs),
   Button href → the Acme Labs chat.
6. In the iOS simulator signed in to the stack: open the widget-reports chat, tap each;
   expected: Row 1 / Button / markdown "benchmark chat" open "Benchmark the image
   pipeline"; Row 2 opens "Spike: offline queue"; Link opens APP-1; "serde docs" opens
   the in-app browser. Capture: the card, and the landing after tapping Row 1
   (and the Button). Upload as pictures (labels `ios card`, `ios row opens session`,
   `ios button opens session`) via exponential_show with `result: false` is NOT
   needed: attach them to your end report (attachment ids).
7. Tear down your stack + simulator clones; delete this file in your final commit.

```sql
-- EXP-2282 rig: a chat in Acme Labs, and an Assistant card (Acme) linking to it with every href-taking component.
insert into sessions (id, team_id, root_id, depth, user_id, device_id, status, shared, title, created_at, updated_at, started_at, last_activity_at)
select 'a2282000-0000-4000-8000-000000000001', (select id from teams where slug='acme-labs'), 'a2282000-0000-4000-8000-000000000001', 0, user_id, device_id, 'idle', true, 'Benchmark the image pipeline', now() - interval '2 hours', now() - interval '2 hours', now() - interval '2 hours', now() - interval '2 hours'
from sessions where id = '373e1d40-91a5-4b4e-9cd9-0a5cd82df514';
-- then, with C = the conversation id the trigger created for that session:
-- select id from conversations where session_id='a2282000-0000-4000-8000-000000000001';
insert into messages (root_id, team_id, shared, owner_id, author_kind, author_id, body, conversation_id, session_id, created_at, updated_at, consumed_at) values ('a2282000-0000-4000-8000-000000000001','<acme-labs team id>', true, 'screenshot-demo-alex','user','screenshot-demo-alex','Benchmark the new image pipeline on the Pixel 6a and the CI device.', '<C>','a2282000-0000-4000-8000-000000000001', now() - interval '2 hours', now() - interval '2 hours', now() - interval '2 hours');
-- the card, in the widget-reports chat (its conversation id from its messages):
insert into messages (root_id, team_id, shared, owner_id, author_kind, author_id, body, card, conversation_id, session_id, author_session_id, created_at, updated_at)
select 'be4bcc34-92de-4ea0-a87f-c4f1d160348c'::uuid, team_id, true, owner_id, 'agent', null, '', '{"kind":"surface","title":"Needs you: 2 open decisions","surface":{"version":"1.0","root":{"id":"s","component":"Stack","children":[
 {"id":"r1","component":"Row","props":{"title":"Image pipeline benchmark (Acme Labs)","subtitle":"Plan card from 08:04: devices, budget","href":"~/sessions/a2282000-0000-4000-8000-000000000001","chevron":"right"}},
 {"id":"r2","component":"Row","props":{"title":"Spike: offline queue","subtitle":"Question from 09:50: ship APP-1 first?","href":"~/sessions/373e1d40-91a5-4b4e-9cd9-0a5cd82df514","chevron":"right"}},
 {"id":"l1","component":"Link","props":{"label":"Open APP-1","href":"~/issues/APP-1"}},
 {"id":"m1","component":"Markdown","props":{"text":"The [benchmark chat](~/sessions/a2282000-0000-4000-8000-000000000001) and the [serde docs](https://docs.rs/serde)."}},
 {"id":"b1","component":"Button","props":{"label":"Open the benchmark","variant":"outline","href":"~/sessions/a2282000-0000-4000-8000-000000000001"}}
]},"data":null}}'::jsonb, conversation_id, 'be4bcc34-92de-4ea0-a87f-c4f1d160348c'::uuid, 'be4bcc34-92de-4ea0-a87f-c4f1d160348c'::uuid, now(), now()
from messages where root_id = 'be4bcc34-92de-4ea0-a87f-c4f1d160348c' limit 1;
```

Team ids differ per seed: look them up (`select id, slug from teams`); session ids 373e1d40-… and be4bcc34-… are pinned by the seed.
