CREATE TABLE "access_ends" (
	"user_id" text PRIMARY KEY NOT NULL,
	"ended_at" timestamp with time zone,
	"due_at" timestamp with time zone,
	"keep_sign_in_id" text
);
--> statement-breakpoint
ALTER TABLE "access_ends" ADD CONSTRAINT "access_ends_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "access_ends_due_at_idx" ON "access_ends" USING btree ("due_at") WHERE "access_ends"."due_at" IS NOT NULL;