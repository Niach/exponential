-- migration-safety: allow bigserial and xid8 DEFAULT pg_current_xact_id() carry their own defaults, so the release still serving inserts rows unchanged
ALTER TABLE "events" ADD COLUMN "seq" bigserial NOT NULL;--> statement-breakpoint
ALTER TABLE "events" ADD COLUMN "tx_id" "xid8" DEFAULT pg_current_xact_id() NOT NULL;--> statement-breakpoint
ALTER TABLE "events" ADD COLUMN "subject" varchar(512);--> statement-breakpoint
ALTER TABLE "events" ADD COLUMN "board_id" uuid;--> statement-breakpoint
ALTER TABLE "events" ADD COLUMN "origin" varchar(160);--> statement-breakpoint
ALTER TABLE "events" ADD COLUMN "idempotency_key" varchar(255);--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_events_seq" ON "events" USING btree ("seq");--> statement-breakpoint
CREATE INDEX "idx_events_team_tx_seq" ON "events" USING btree ("team_id","tx_id","seq");--> statement-breakpoint
CREATE INDEX "idx_events_tx_seq" ON "events" USING btree ("tx_id","seq");--> statement-breakpoint
CREATE INDEX "idx_events_board_tx_seq" ON "events" USING btree ("board_id","tx_id","seq") WHERE board_id IS NOT NULL;--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_events_idempotency" ON "events" USING btree ("team_id","idempotency_key") WHERE idempotency_key IS NOT NULL;