ALTER TABLE "devices" ADD COLUMN "sandbox" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "devices" ADD COLUMN "sandbox_decided_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "devices" ADD COLUMN "sandbox_hosts" text[] DEFAULT '{}'::text[] NOT NULL;--> statement-breakpoint
ALTER TABLE "sessions" ADD COLUMN "sandboxed" boolean DEFAULT false NOT NULL;--> statement-breakpoint
-- #EXP-2231 (device-sandbox.json ROLLOUT): every device shared today runs
-- teammates' sessions in the sandbox, and its owner hears so once.
INSERT INTO "notifications" ("user_id", "device_id", "type", "title", "body")
SELECT "user_id", "id", 'agent_message', 'Sandbox turned on for ' || "label", 'Teammates'' sessions on this machine now run in the sandbox.'
FROM "devices" WHERE cardinality("shared_team_ids") > 0 AND "space_host_id" IS NULL;--> statement-breakpoint
UPDATE "devices" SET "sandbox" = true, "sandbox_decided_at" = now() WHERE cardinality("shared_team_ids") > 0 AND "space_host_id" IS NULL;
