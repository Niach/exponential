CREATE TABLE "app_event_cursors" (
	"app_id" uuid PRIMARY KEY NOT NULL,
	"tx_id" "xid8" DEFAULT '0'::xid8 NOT NULL,
	"seq" bigint DEFAULT 0 NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "app_event_runs" (
	"app_id" uuid NOT NULL,
	"seq" bigint NOT NULL,
	"handler" varchar(64) NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "app_event_runs_app_id_seq_handler_pk" PRIMARY KEY("app_id","seq","handler")
);
--> statement-breakpoint
ALTER TABLE "app_event_cursors" ADD CONSTRAINT "app_event_cursors_app_id_apps_id_fk" FOREIGN KEY ("app_id") REFERENCES "public"."apps"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "app_event_runs" ADD CONSTRAINT "app_event_runs_app_id_apps_id_fk" FOREIGN KEY ("app_id") REFERENCES "public"."apps"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_app_event_runs_created" ON "app_event_runs" USING btree ("created_at");