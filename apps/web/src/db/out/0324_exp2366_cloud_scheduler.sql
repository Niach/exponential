ALTER TABLE "cloud_devices" ADD COLUMN "disk_key_ciphertext" text;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "meter_seconds" bigint DEFAULT 0 NOT NULL;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "meter_egress_bytes" bigint DEFAULT 0 NOT NULL;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "host_period_start" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "restore_pending" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "last_backup_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "cloud_devices" ADD COLUMN "backup_deferred" boolean DEFAULT false NOT NULL;