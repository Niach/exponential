ALTER TABLE "messages" ADD COLUMN "forwarded_issue_ids" uuid[];--> statement-breakpoint
ALTER TABLE "messages" ADD COLUMN "forwarded_issue_count" integer;