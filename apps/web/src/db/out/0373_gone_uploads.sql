CREATE TABLE "gone_uploads" (
	"attachment_id" uuid PRIMARY KEY NOT NULL,
	"uploader_id" text NOT NULL,
	"gone_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
ALTER TABLE "gone_uploads" ADD CONSTRAINT "gone_uploads_uploader_id_users_id_fk" FOREIGN KEY ("uploader_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_gone_uploads_uploader" ON "gone_uploads" USING btree ("uploader_id");--> statement-breakpoint
CREATE INDEX "idx_gone_uploads_gone_at" ON "gone_uploads" USING btree ("gone_at");