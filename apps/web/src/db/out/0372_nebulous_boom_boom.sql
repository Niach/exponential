CREATE TABLE "cloud_retired_disk_keys" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"device_id" uuid NOT NULL,
	"host_id" uuid,
	"ciphertext" text NOT NULL,
	"settled_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT clock_timestamp() NOT NULL
);
--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "first_use_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "backup_retry_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "cloud_retired_disk_keys" ADD CONSTRAINT "cloud_retired_disk_keys_device_id_cloud_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."cloud_devices"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "cloud_retired_disk_keys" ADD CONSTRAINT "cloud_retired_disk_keys_host_id_cloud_hosts_id_fk" FOREIGN KEY ("host_id") REFERENCES "public"."cloud_hosts"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_cloud_retired_disk_keys_device" ON "cloud_retired_disk_keys" USING btree ("device_id");