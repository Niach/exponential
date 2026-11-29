CREATE TABLE "repo_blames" (
	"repository_id" uuid NOT NULL,
	"blob_sha" varchar(64) NOT NULL,
	"commit_sha" varchar(64) NOT NULL,
	"path" text NOT NULL,
	"ranges" jsonb NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "repo_blames_repository_id_blob_sha_commit_sha_path_pk" PRIMARY KEY("repository_id","blob_sha","commit_sha","path")
);
--> statement-breakpoint
CREATE TABLE "repo_commits" (
	"repository_id" uuid NOT NULL,
	"sha" varchar(64) NOT NULL,
	"parents" text[] NOT NULL,
	"tree" varchar(64) NOT NULL,
	"author_name" text NOT NULL,
	"author_email" text NOT NULL,
	"authored_at" timestamp with time zone NOT NULL,
	"committed_at" timestamp with time zone NOT NULL,
	"message" text NOT NULL,
	"paths" text[] NOT NULL,
	"paths_truncated" boolean DEFAULT false NOT NULL,
	CONSTRAINT "repo_commits_repository_id_sha_pk" PRIMARY KEY("repository_id","sha")
);
--> statement-breakpoint
CREATE TABLE "repo_pack_indexes" (
	"pack_id" uuid PRIMARY KEY NOT NULL,
	"repository_id" uuid NOT NULL,
	"objects" integer NOT NULL,
	"data" "bytea" NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
ALTER TABLE "repo_blames" ADD CONSTRAINT "repo_blames_repository_id_repositories_id_fk" FOREIGN KEY ("repository_id") REFERENCES "public"."repositories"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "repo_commits" ADD CONSTRAINT "repo_commits_repository_id_repositories_id_fk" FOREIGN KEY ("repository_id") REFERENCES "public"."repositories"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "repo_pack_indexes" ADD CONSTRAINT "repo_pack_indexes_pack_id_repo_packs_id_fk" FOREIGN KEY ("pack_id") REFERENCES "public"."repo_packs"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "repo_pack_indexes" ADD CONSTRAINT "repo_pack_indexes_repository_id_repositories_id_fk" FOREIGN KEY ("repository_id") REFERENCES "public"."repositories"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_repo_commits_time" ON "repo_commits" USING btree ("repository_id","committed_at");