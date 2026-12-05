DROP TABLE "conversation_members";--> statement-breakpoint
ALTER TABLE "email_deliveries" DROP CONSTRAINT "uniq_email_delivery_notification";--> statement-breakpoint
ALTER TABLE "email_deliveries" DROP CONSTRAINT "email_deliveries_notification_id_notifications_id_fk";
--> statement-breakpoint
DROP INDEX "idx_sessions_wake_on";--> statement-breakpoint
ALTER TABLE "email_deliveries" DROP COLUMN "notification_id";--> statement-breakpoint
ALTER TABLE "sessions" DROP COLUMN "wake_on";