CREATE TABLE "ci_flakes" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"team_id" uuid NOT NULL,
	"repository_id" uuid NOT NULL,
	"name" varchar(255) NOT NULL,
	"flakes" integer DEFAULT 1 NOT NULL,
	"first_seen_at" timestamp with time zone DEFAULT now() NOT NULL,
	"last_seen_at" timestamp with time zone DEFAULT now() NOT NULL,
	"last_merge_train_id" uuid,
	"last_sha" varchar(64),
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "uniq_ci_flakes_name" UNIQUE("repository_id","name")
);
--> statement-breakpoint
ALTER TABLE "merge_trains" ADD COLUMN "retried_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "merge_trains" ADD COLUMN "retry_failing" jsonb;--> statement-breakpoint
ALTER TABLE "ci_flakes" ADD CONSTRAINT "ci_flakes_team_id_teams_id_fk" FOREIGN KEY ("team_id") REFERENCES "public"."teams"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ci_flakes" ADD CONSTRAINT "ci_flakes_repository_id_repositories_id_fk" FOREIGN KEY ("repository_id") REFERENCES "public"."repositories"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ci_flakes" ADD CONSTRAINT "ci_flakes_last_merge_train_id_merge_trains_id_fk" FOREIGN KEY ("last_merge_train_id") REFERENCES "public"."merge_trains"("id") ON DELETE set null ON UPDATE no action;