ALTER TABLE "notifications" ADD COLUMN "app_actions" jsonb;--> statement-breakpoint
ALTER TABLE "notifications" ADD COLUMN "app_acted_at" timestamp with time zone;