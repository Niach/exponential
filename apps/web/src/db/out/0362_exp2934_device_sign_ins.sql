CREATE TABLE "device_sign_ins" (
	"user_id" text NOT NULL,
	"device_id" varchar(128) NOT NULL,
	"sign_in_id" text NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "device_sign_ins_user_id_device_id_sign_in_id_pk" PRIMARY KEY("user_id","device_id","sign_in_id")
);
--> statement-breakpoint
ALTER TABLE "device_removals" ADD COLUMN "sign_in_required" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "device_removals" ADD COLUMN "last_seen_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "installs" ADD COLUMN "sign_in_id" text;--> statement-breakpoint
ALTER TABLE "apikeys" ADD COLUMN "minted_by_sign_in_id" text;--> statement-breakpoint
ALTER TABLE "device_sign_ins" ADD CONSTRAINT "device_sign_ins_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_installs_sign_in" ON "installs" USING btree ("sign_in_id");--> statement-breakpoint
CREATE INDEX "apikeys_minted_by_sign_in_id_idx" ON "apikeys" USING btree ("minted_by_sign_in_id");