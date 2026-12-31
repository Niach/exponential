ALTER TABLE "cli_install_tokens" ADD COLUMN "signed_in_with" text;--> statement-breakpoint
ALTER TABLE "event_webhook_subscriptions" ADD COLUMN "signed_in_with" text;--> statement-breakpoint
ALTER TABLE "fcm_tokens" ADD COLUMN "sign_in_id" text;--> statement-breakpoint
ALTER TABLE "mcp_sign_ins" ADD COLUMN "signed_in_with" text;--> statement-breakpoint
ALTER TABLE "apikeys" ADD COLUMN "signed_in_with" text;--> statement-breakpoint
ALTER TABLE "auth_sessions" ADD COLUMN "signed_in_with" text;--> statement-breakpoint
ALTER TABLE "device_codes" ADD COLUMN "signed_in_with" text;