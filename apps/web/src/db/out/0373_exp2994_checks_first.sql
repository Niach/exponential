ALTER TABLE "pull_requests" ADD COLUMN "checks_first_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "pull_requests" ADD COLUMN "checks_first_by" text;--> statement-breakpoint
ALTER TABLE "pull_requests" ADD CONSTRAINT "pull_requests_checks_first_by_users_id_fk" FOREIGN KEY ("checks_first_by") REFERENCES "public"."users"("id") ON DELETE set null ON UPDATE no action;