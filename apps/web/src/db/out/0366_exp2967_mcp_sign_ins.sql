CREATE TABLE "mcp_sign_ins" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"user_id" text NOT NULL,
	"client_id" text NOT NULL,
	"authorization_code_id" text NOT NULL,
	"all_teams" boolean DEFAULT false NOT NULL,
	"team_ids" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"board_ids" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"kind" varchar(16) DEFAULT 'builtin' NOT NULL,
	"all_apps" boolean DEFAULT false NOT NULL,
	"app_ids" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"access" varchar(8) DEFAULT 'full' NOT NULL,
	"last_used_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "mcp_sign_ins_authorization_code_id_unique" UNIQUE("authorization_code_id")
);
--> statement-breakpoint
ALTER TABLE "event_webhook_subscriptions" DROP CONSTRAINT "uniq_event_webhook_subscriptions_key";--> statement-breakpoint
ALTER TABLE "event_webhook_subscriptions" ADD COLUMN "sign_in_id" uuid;--> statement-breakpoint
ALTER TABLE "mcp_calls" ADD COLUMN "sign_in_id" uuid;--> statement-breakpoint
ALTER TABLE "mcp_sign_ins" ADD CONSTRAINT "mcp_sign_ins_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "public"."users"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "mcp_sign_ins" ADD CONSTRAINT "mcp_sign_ins_client_id_oauth2_clients_client_id_fk" FOREIGN KEY ("client_id") REFERENCES "public"."oauth2_clients"("client_id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "idx_mcp_sign_ins_user_client" ON "mcp_sign_ins" USING btree ("user_id","client_id");--> statement-breakpoint
ALTER TABLE "event_webhook_subscriptions" ADD CONSTRAINT "uniq_event_webhook_subscriptions_key" UNIQUE NULLS NOT DISTINCT("user_id","url","name","arguments_key","client_id","sign_in_id");--> statement-breakpoint
-- Each MCP sign-in has a row of its own from here on, bound to the
-- authorization code its tokens came from. An `mcp_grants` row moves to a
-- sign-in only when the data proves that the two belong together: the pair has
-- one row, never written a second time, and one token family (tokens carried
-- over from better-auth 1.6 name no code; they are that one family when
-- nothing else was ever consented to).
-- Every other token is deleted: that client answers 401 and asks its person to
-- sign in again. Nothing gets a limit its own consent did not choose.
-- `mcp_grants` stays as it is, for the previous release during the deploy.
UPDATE "oauth2_refresh_tokens" t SET "authorization_code_id" = 'imported-' || g."id"
FROM "mcp_grants" g
WHERE t."authorization_code_id" IS NULL AND t."user_id" = g."user_id" AND t."client_id" = g."client_id"
  AND g."created_at" = g."updated_at"
  AND NOT EXISTS (SELECT 1 FROM "mcp_grants" o WHERE o."user_id" = g."user_id" AND o."client_id" = g."client_id" AND o."id" <> g."id");--> statement-breakpoint
UPDATE "oauth2_access_tokens" t SET "authorization_code_id" = 'imported-' || g."id"
FROM "mcp_grants" g
WHERE t."authorization_code_id" IS NULL AND t."user_id" = g."user_id" AND t."client_id" = g."client_id"
  AND g."created_at" = g."updated_at"
  AND NOT EXISTS (SELECT 1 FROM "mcp_grants" o WHERE o."user_id" = g."user_id" AND o."client_id" = g."client_id" AND o."id" <> g."id");--> statement-breakpoint
WITH "tokens" AS (
  SELECT "authorization_code_id" AS "code", "user_id", "client_id", "resources", "created_at", "revoked" IS NULL AND "expires_at" > (now() AT TIME ZONE 'UTC') AS "live"
  FROM "oauth2_refresh_tokens"
  UNION ALL
  SELECT "authorization_code_id", "user_id", "client_id", "resources", "created_at", "revoked" IS NULL AND "expires_at" > (now() AT TIME ZONE 'UTC')
  FROM "oauth2_access_tokens"
), "pairs" AS (
  SELECT "user_id", "client_id", min("code") AS "code", bool_or("live") AS "live", max("created_at") AT TIME ZONE 'UTC' AS "last_token",
    bool_or(EXISTS (SELECT 1 FROM unnest("resources") r WHERE r LIKE '%/api/mcp/apps')) AS "for_apps",
    bool_or(EXISTS (SELECT 1 FROM unnest("resources") r WHERE r LIKE '%/api/mcp' OR r LIKE '%/api/mcp/plugin')) AS "for_builtin"
  FROM "tokens" GROUP BY "user_id", "client_id"
  HAVING count(DISTINCT "code") = 1 AND count(*) = count("code")
)
INSERT INTO "mcp_sign_ins" ("user_id", "client_id", "authorization_code_id", "all_teams", "team_ids", "board_ids", "kind", "all_apps", "app_ids", "access", "last_used_at", "created_at", "updated_at")
SELECT g."user_id", g."client_id", p."code", g."all_teams", g."team_ids", g."board_ids", g."kind", g."all_apps", g."app_ids", g."access", p."last_token", g."created_at", g."updated_at"
FROM "mcp_grants" g JOIN "pairs" p ON p."user_id" = g."user_id" AND p."client_id" = g."client_id"
WHERE p."live" AND g."created_at" = g."updated_at"
  AND NOT EXISTS (SELECT 1 FROM "mcp_grants" o WHERE o."user_id" = g."user_id" AND o."client_id" = g."client_id" AND o."id" <> g."id")
  AND NOT (g."kind" = 'builtin' AND p."for_apps" AND NOT p."for_builtin")
  AND NOT (g."kind" = 'apps' AND p."for_builtin" AND NOT p."for_apps");--> statement-breakpoint
-- What such a connection left running follows it: the pair never had another
-- one. Its calls so far stay as they are: `mcp_calls` is large, and nothing
-- looks for them; its newest token stands for its last use.
UPDATE "event_webhook_subscriptions" e SET "sign_in_id" = s."id"
FROM "mcp_sign_ins" s
WHERE e."user_id" = s."user_id" AND e."client_id" = s."client_id" AND s."kind" = 'builtin';--> statement-breakpoint
UPDATE "mcp_tasks" k SET "grant" = 'oauth:' || s."id", "principal" = 'user:' || s."user_id" || '|client:oauth:' || s."id"
FROM "mcp_sign_ins" s
WHERE k."user_id" = s."user_id" AND k."grant" = 'oauth:' || s."client_id" AND s."kind" = 'builtin';--> statement-breakpoint
DELETE FROM "oauth2_access_tokens" t WHERE NOT EXISTS (SELECT 1 FROM "mcp_sign_ins" s WHERE s."authorization_code_id" = t."authorization_code_id" AND s."user_id" = t."user_id");--> statement-breakpoint
DELETE FROM "oauth2_refresh_tokens" t WHERE NOT EXISTS (SELECT 1 FROM "mcp_sign_ins" s WHERE s."authorization_code_id" = t."authorization_code_id" AND s."user_id" = t."user_id");
