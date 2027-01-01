ALTER TABLE "attachments" ADD COLUMN "replaced_by" uuid;--> statement-breakpoint
ALTER TABLE "attachments" ADD COLUMN "replaced_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "attachments" ADD COLUMN "removing_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "attachments" ADD CONSTRAINT "attachments_replaced_by_attachments_id_fk" FOREIGN KEY ("replaced_by") REFERENCES "public"."attachments"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_attachments_replaced" ON "attachments" USING btree ("replaced_by") WHERE replaced_by IS NOT NULL;--> statement-breakpoint
CREATE INDEX "idx_attachments_removing" ON "attachments" USING btree ("removing_at") WHERE removing_at IS NOT NULL;