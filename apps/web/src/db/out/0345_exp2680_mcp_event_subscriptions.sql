CREATE TABLE "mcp_event_subscriptions" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"team_id" uuid NOT NULL,
	"server_id" uuid NOT NULL,
	"app_id" uuid,
	"user_id" text NOT NULL,
	"name" varchar(255) NOT NULL,
	"arguments" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"args_key" varchar(71) NOT NULL,
	"delivery" varchar(16) NOT NULL,
	"status" varchar(16) DEFAULT 'pending' NOT NULL,
	"error" text,
	"cursor" text,
	"upstream_id" varchar(255),
	"secret_ciphertext" text,
	"refresh_before" timestamp with time zone,
	"next_poll_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "mcp_event_subscriptions_identity" UNIQUE NULLS NOT DISTINCT("server_id","app_id","name","args_key")
);
--> statement-breakpoint
ALTER TABLE "mcp_event_subscriptions" ADD CONSTRAINT "mcp_event_subscriptions_team_id_teams_id_fk" FOREIGN KEY ("team_id") REFERENCES "public"."teams"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "mcp_event_subscriptions" ADD CONSTRAINT "mcp_event_subscriptions_server_id_mcp_servers_id_fk" FOREIGN KEY ("server_id") REFERENCES "public"."mcp_servers"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "mcp_event_subscriptions" ADD CONSTRAINT "mcp_event_subscriptions_app_id_apps_id_fk" FOREIGN KEY ("app_id") REFERENCES "public"."apps"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "mcp_event_subscriptions" ADD CONSTRAINT "mcp_event_subscriptions_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_mcp_event_subscriptions_team" ON "mcp_event_subscriptions" USING btree ("team_id");--> statement-breakpoint
CREATE INDEX "idx_mcp_event_subscriptions_poll" ON "mcp_event_subscriptions" USING btree ("next_poll_at") WHERE delivery = 'poll';