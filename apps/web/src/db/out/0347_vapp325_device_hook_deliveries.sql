CREATE TABLE "device_hook_deliveries" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"device_id" uuid NOT NULL,
	"token_digest" varchar(64) NOT NULL,
	"bytes" integer NOT NULL,
	"status" integer,
	"code" varchar(64),
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
ALTER TABLE "device_hook_deliveries" ADD CONSTRAINT "device_hook_deliveries_device_id_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."devices"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_device_hook_deliveries_key" ON "device_hook_deliveries" USING btree ("device_id","token_digest","created_at");--> statement-breakpoint
CREATE INDEX "idx_device_hook_deliveries_created" ON "device_hook_deliveries" USING btree ("created_at");