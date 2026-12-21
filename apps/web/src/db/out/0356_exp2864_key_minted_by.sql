ALTER TABLE "apikeys" ADD COLUMN "minted_by_key_id" text;--> statement-breakpoint
ALTER TABLE "apikeys" ADD CONSTRAINT "apikeys_minted_by_key_id_apikeys_id_fk" FOREIGN KEY ("minted_by_key_id") REFERENCES "public"."apikeys"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "apikeys_minted_by_key_id_idx" ON "apikeys" USING btree ("minted_by_key_id");