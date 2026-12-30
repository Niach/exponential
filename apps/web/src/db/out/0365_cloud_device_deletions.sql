CREATE TABLE "cloud_device_deletions" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"device_id" uuid NOT NULL,
	"host_id" uuid,
	"attempts" integer DEFAULT 0 NOT NULL,
	"retry_at" timestamp with time zone,
	"last_error" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
ALTER TABLE "cloud_device_deletions" ADD CONSTRAINT "cloud_device_deletions_host_id_cloud_hosts_id_fk" FOREIGN KEY ("host_id") REFERENCES "public"."cloud_hosts"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_device_deletions_host" ON "cloud_device_deletions" USING btree ("device_id","host_id");--> statement-breakpoint
CREATE UNIQUE INDEX "uniq_cloud_device_deletions_backups" ON "cloud_device_deletions" USING btree ("device_id") WHERE "cloud_device_deletions"."host_id" IS NULL;--> statement-breakpoint
CREATE INDEX "idx_cloud_device_deletions_host" ON "cloud_device_deletions" USING btree ("host_id");