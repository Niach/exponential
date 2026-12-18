ALTER TABLE "sessions" ADD COLUMN "started_by_session_id" uuid;--> statement-breakpoint
ALTER TABLE "sessions" ADD COLUMN "start_digest" varchar(64);--> statement-breakpoint
ALTER TABLE "sessions" ADD CONSTRAINT "sessions_started_by_session_id_sessions_id_fk" FOREIGN KEY ("started_by_session_id") REFERENCES "public"."sessions"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_sessions_started_by_session" ON "sessions" USING btree ("started_by_session_id","created_at") WHERE started_by_session_id IS NOT NULL;