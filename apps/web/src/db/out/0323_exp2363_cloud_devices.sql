CREATE TABLE "cloud_device_events" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"cloud_device_id" uuid NOT NULL,
	"kind" varchar(16) NOT NULL,
	"name" varchar(32) NOT NULL,
	"from_state" varchar(16),
	"to_state" varchar(16),
	"actor_user_id" text,
	"detail" jsonb,
	"handled_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "cloud_devices" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"user_id" text NOT NULL,
	"device_row_id" uuid,
	"shared_team_ids" uuid[] DEFAULT '{}'::uuid[] NOT NULL,
	"tier" varchar(8) NOT NULL,
	"state" varchar(16) DEFAULT 'creating' NOT NULL,
	"queued" boolean DEFAULT false NOT NULL,
	"step" varchar(16),
	"image_version" varchar(64),
	"period_start" timestamp with time zone DEFAULT now() NOT NULL,
	"active_seconds" integer DEFAULT 0 NOT NULL,
	"egress_bytes" bigint DEFAULT 0 NOT NULL,
	"disk_bytes" bigint DEFAULT 0 NOT NULL,
	"last_active_at" timestamp with time zone,
	"deleted_at" timestamp with time zone,
	"host_id" uuid,
	"vm_state" varchar(16),
	"auth_session_id" text,
	"flags" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "cloud_entitlements" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"user_id" text NOT NULL,
	"tier" varchar(8) NOT NULL,
	"source" varchar(16) NOT NULL,
	"starts_at" timestamp with time zone DEFAULT now() NOT NULL,
	"ends_at" timestamp with time zone,
	"revoked_at" timestamp with time zone,
	"granted_by" text,
	"note" text,
	"creem_subscription_id" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "cloud_hosts" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" varchar(64) NOT NULL,
	"public_key" varchar(64) NOT NULL,
	"status" varchar(16) DEFAULT 'active' NOT NULL,
	"capacity" jsonb,
	"max_vms" integer DEFAULT 150 NOT NULL,
	"version" varchar(32),
	"last_seen_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "cloud_hosts_name_unique" UNIQUE("name")
);
--> statement-breakpoint
CREATE TABLE "cloud_images" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"version" varchar(64) NOT NULL,
	"kernel_sha256" varchar(64) NOT NULL,
	"rootfs_sha256" varchar(64) NOT NULL,
	"is_default" boolean DEFAULT false NOT NULL,
	"retired_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "cloud_images_version_unique" UNIQUE("version")
);
--> statement-breakpoint
ALTER TABLE "cli_install_tokens" ADD COLUMN "cloud_device_id" uuid;--> statement-breakpoint
ALTER TABLE "cloud_device_events" ADD CONSTRAINT "cloud_device_events_cloud_device_id_cloud_devices_id_fk" FOREIGN KEY ("cloud_device_id") REFERENCES "public"."cloud_devices"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_device_events" ADD CONSTRAINT "cloud_device_events_actor_user_id_users_id_fk" FOREIGN KEY ("actor_user_id") REFERENCES "public"."users"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD CONSTRAINT "cloud_devices_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD CONSTRAINT "cloud_devices_device_row_id_devices_id_fk" FOREIGN KEY ("device_row_id") REFERENCES "public"."devices"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD CONSTRAINT "cloud_devices_host_id_cloud_hosts_id_fk" FOREIGN KEY ("host_id") REFERENCES "public"."cloud_hosts"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_entitlements" ADD CONSTRAINT "cloud_entitlements_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_entitlements" ADD CONSTRAINT "cloud_entitlements_granted_by_users_id_fk" FOREIGN KEY ("granted_by") REFERENCES "public"."users"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_entitlements" ADD CONSTRAINT "cloud_entitlements_creem_subscription_id_creem_subscriptions_id_fk" FOREIGN KEY ("creem_subscription_id") REFERENCES "public"."creem_subscriptions"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_cloud_device_events_device" ON "cloud_device_events" USING btree ("cloud_device_id","created_at");--> statement-breakpoint
CREATE INDEX "idx_cloud_device_events_pending" ON "cloud_device_events" USING btree ("created_at") WHERE "cloud_device_events"."kind" = 'action' AND "cloud_device_events"."handled_at" IS NULL;--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_devices_live_user" ON "cloud_devices" USING btree ("user_id") WHERE "cloud_devices"."state" <> 'deleted';--> statement-breakpoint
CREATE INDEX "idx_cloud_devices_device_row" ON "cloud_devices" USING btree ("device_row_id");--> statement-breakpoint
CREATE INDEX "idx_cloud_devices_host" ON "cloud_devices" USING btree ("host_id");--> statement-breakpoint
CREATE INDEX "idx_cloud_devices_shared_teams" ON "cloud_devices" USING gin ("shared_team_ids");--> statement-breakpoint
CREATE INDEX "idx_cloud_entitlements_user" ON "cloud_entitlements" USING btree ("user_id");--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_images_default" ON "cloud_images" USING btree ("is_default") WHERE "cloud_images"."is_default";--> statement-breakpoint
ALTER TABLE "cli_install_tokens" ADD CONSTRAINT "cli_install_tokens_cloud_device_id_cloud_devices_id_fk" FOREIGN KEY ("cloud_device_id") REFERENCES "public"."cloud_devices"("id") ON DELETE cascade ON UPDATE no action;