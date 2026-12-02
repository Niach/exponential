ALTER TABLE "app_versions" ADD COLUMN "format" smallint DEFAULT 6 NOT NULL;--> statement-breakpoint
ALTER TABLE "app_versions" ADD COLUMN "package_hash" varchar(71);--> statement-breakpoint
ALTER TABLE "app_versions" ADD COLUMN "package6" jsonb;--> statement-breakpoint
ALTER TABLE "app_versions" ADD COLUMN "superseded_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "apps" ADD COLUMN "express" jsonb;--> statement-breakpoint
ALTER TABLE "apps" ADD COLUMN "express_draft" jsonb;--> statement-breakpoint
ALTER TABLE "apps" ADD COLUMN "express_hash" varchar(71);--> statement-breakpoint
CREATE INDEX "idx_app_versions_app_hash" ON "app_versions" USING btree ("app_id","package_hash") WHERE package_hash IS NOT NULL;