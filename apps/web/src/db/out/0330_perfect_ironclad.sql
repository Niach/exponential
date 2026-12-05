ALTER TABLE "ci_jobs" ADD COLUMN "held_device_id" uuid;--> statement-breakpoint
ALTER TABLE "ci_jobs" ADD COLUMN "held_by" varchar(255);--> statement-breakpoint
ALTER TABLE "ci_jobs" ADD COLUMN "held_reason" varchar(16);--> statement-breakpoint
ALTER TABLE "ci_jobs" ADD CONSTRAINT "ci_jobs_held_device_id_devices_id_fk" FOREIGN KEY ("held_device_id") REFERENCES "public"."devices"("id") ON DELETE set null ON UPDATE no action;