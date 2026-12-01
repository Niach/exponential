ALTER TABLE "notifications" ADD COLUMN "message_id" uuid;--> statement-breakpoint
CREATE INDEX "idx_notifications_message" ON "notifications" USING btree ("message_id") WHERE message_id IS NOT NULL;