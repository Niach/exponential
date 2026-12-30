ALTER TABLE "pull_requests" ADD COLUMN "merge_approved_head" varchar(64);--> statement-breakpoint
ALTER TABLE "pull_requests" ADD COLUMN "merge_approved_parent_head" varchar(64);