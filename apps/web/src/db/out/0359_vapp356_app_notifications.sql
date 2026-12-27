ALTER TABLE "notifications" ADD COLUMN "app_id" uuid;--> statement-breakpoint
ALTER TABLE "notifications" ADD COLUMN "app_screen" text;--> statement-breakpoint
ALTER TABLE "notifications" ADD COLUMN "app_params" jsonb;--> statement-breakpoint
ALTER TABLE "notifications" ADD CONSTRAINT "notifications_app_id_apps_id_fk" FOREIGN KEY ("app_id") REFERENCES "public"."apps"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_notifications_app" ON "notifications" USING btree ("app_id","created_at");