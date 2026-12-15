ALTER TABLE "boards" ADD COLUMN "previous_slugs" text[] DEFAULT '{}'::text[] NOT NULL;--> statement-breakpoint
ALTER TABLE "boards" ADD COLUMN "previous_prefixes" text[] DEFAULT '{}'::text[] NOT NULL;