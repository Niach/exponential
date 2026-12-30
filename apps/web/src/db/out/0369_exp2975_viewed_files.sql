CREATE TABLE "pull_request_viewed_files" (
	"user_id" text NOT NULL,
	"pull_request_id" uuid NOT NULL,
	"file_key" varchar(64) NOT NULL,
	"viewed_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pull_request_viewed_files_user_id_pull_request_id_file_key_pk" PRIMARY KEY("user_id","pull_request_id","file_key")
);
--> statement-breakpoint
ALTER TABLE "pull_request_viewed_files" ADD CONSTRAINT "pull_request_viewed_files_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pull_request_viewed_files" ADD CONSTRAINT "pull_request_viewed_files_pull_request_id_pull_requests_id_fk" FOREIGN KEY ("pull_request_id") REFERENCES "public"."pull_requests"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_pull_request_viewed_files_pr" ON "pull_request_viewed_files" USING btree ("pull_request_id");