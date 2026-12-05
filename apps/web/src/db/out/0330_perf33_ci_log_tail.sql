CREATE TABLE "ci_log_tail" (
	"log_key" text NOT NULL,
	"seq" integer NOT NULL,
	"job_id" uuid NOT NULL,
	"body" "bytea" NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "ci_log_tail_log_key_seq_pk" PRIMARY KEY("log_key","seq")
);
--> statement-breakpoint
ALTER TABLE "ci_log_tail" ADD CONSTRAINT "ci_log_tail_job_id_ci_jobs_id_fk" FOREIGN KEY ("job_id") REFERENCES "public"."ci_jobs"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_ci_log_tail_job" ON "ci_log_tail" USING btree ("job_id");--> statement-breakpoint
CREATE INDEX "idx_ci_log_tail_created" ON "ci_log_tail" USING btree ("created_at");