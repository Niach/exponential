CREATE TABLE "cloud_host_commands" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"host_id" uuid NOT NULL,
	"device_id" uuid NOT NULL,
	"type" varchar(16) NOT NULL,
	"meta" jsonb,
	"stale" boolean DEFAULT false NOT NULL,
	"claimed_by" text,
	"claimed_at" timestamp with time zone,
	"handled_at" timestamp with time zone,
	"ok" boolean,
	"error" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "retry_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "restore_failures" integer DEFAULT 0 NOT NULL;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "busy_sent" boolean;--> statement-breakpoint
ALTER TABLE "cloud_hosts" ADD COLUMN "connected_to" text;--> statement-breakpoint
ALTER TABLE "cloud_host_commands" ADD CONSTRAINT "cloud_host_commands_host_id_cloud_hosts_id_fk" FOREIGN KEY ("host_id") REFERENCES "public"."cloud_hosts"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_cloud_host_commands_open" ON "cloud_host_commands" USING btree ("host_id","created_at") WHERE "cloud_host_commands"."handled_at" IS NULL;--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_host_commands_device" ON "cloud_host_commands" USING btree ("device_id") WHERE "cloud_host_commands"."handled_at" IS NULL AND NOT "cloud_host_commands"."stale" AND "cloud_host_commands"."type" NOT IN ('backup', 'sessionBusy');--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_host_commands_backup" ON "cloud_host_commands" USING btree ("device_id") WHERE "cloud_host_commands"."handled_at" IS NULL AND "cloud_host_commands"."type" = 'backup';--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_host_commands_busy" ON "cloud_host_commands" USING btree ("device_id") WHERE "cloud_host_commands"."handled_at" IS NULL AND "cloud_host_commands"."type" = 'sessionBusy';--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_host_commands_stale" ON "cloud_host_commands" USING btree ("host_id","device_id") WHERE "cloud_host_commands"."handled_at" IS NULL AND "cloud_host_commands"."stale";--> statement-breakpoint
CREATE INDEX "idx_cloud_host_commands_handled" ON "cloud_host_commands" USING btree ("handled_at");