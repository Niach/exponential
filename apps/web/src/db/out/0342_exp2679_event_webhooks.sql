CREATE TABLE "event_webhook_deliveries" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"subscription_id" uuid NOT NULL,
	"webhook_id" varchar(64) NOT NULL,
	"kind" varchar(16) NOT NULL,
	"payload" jsonb NOT NULL,
	"tx_id" "xid8",
	"seq" bigint,
	"attempts" integer DEFAULT 0 NOT NULL,
	"next_attempt_at" timestamp with time zone DEFAULT now() NOT NULL,
	"first_attempt_at" timestamp with time zone,
	"status" varchar(16) DEFAULT 'pending' NOT NULL,
	"last_error" varchar(32),
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"delivered_at" timestamp with time zone
);
--> statement-breakpoint
CREATE TABLE "event_webhook_subscriptions" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"public_id" varchar(32) NOT NULL,
	"user_id" text NOT NULL,
	"client_id" text,
	"name" varchar(128) NOT NULL,
	"arguments" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"arguments_key" text NOT NULL,
	"url" text NOT NULL,
	"team_ids" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"secret_ciphertext" text NOT NULL,
	"previous_secret_ciphertext" text,
	"previous_secret_until" timestamp with time zone,
	"position_tx_id" "xid8" NOT NULL,
	"position_seq" bigint NOT NULL,
	"position_at" timestamp with time zone DEFAULT now() NOT NULL,
	"expires_at" timestamp with time zone,
	"active" boolean DEFAULT true NOT NULL,
	"verified_at" timestamp with time zone,
	"terminated_at" timestamp with time zone,
	"last_delivery_at" timestamp with time zone,
	"last_error" varchar(32),
	"failed_since" timestamp with time zone,
	"window_started_at" timestamp with time zone,
	"window_attempts" integer DEFAULT 0 NOT NULL,
	"window_failures" integer DEFAULT 0 NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "uniq_event_webhook_subscriptions_key" UNIQUE("user_id","url","name","arguments_key")
);
--> statement-breakpoint
ALTER TABLE "event_webhook_deliveries" ADD CONSTRAINT "event_webhook_deliveries_subscription_id_event_webhook_subscriptions_id_fk" FOREIGN KEY ("subscription_id") REFERENCES "public"."event_webhook_subscriptions"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "event_webhook_subscriptions" ADD CONSTRAINT "event_webhook_subscriptions_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_event_webhook_deliveries_webhook_id" ON "event_webhook_deliveries" USING btree ("webhook_id");--> statement-breakpoint
CREATE INDEX "idx_event_webhook_deliveries_due" ON "event_webhook_deliveries" USING btree ("next_attempt_at") WHERE status = 'pending';--> statement-breakpoint
CREATE INDEX "idx_event_webhook_deliveries_sub_pending" ON "event_webhook_deliveries" USING btree ("subscription_id","tx_id","seq") WHERE status = 'pending';--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_event_webhook_subscriptions_public_id" ON "event_webhook_subscriptions" USING btree ("public_id");--> statement-breakpoint
CREATE INDEX "idx_event_webhook_subscriptions_expires" ON "event_webhook_subscriptions" USING btree ("expires_at") WHERE expires_at IS NOT NULL;