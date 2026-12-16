ALTER TABLE "devices" ADD COLUMN "computer_use_grandfathered" boolean DEFAULT false NOT NULL;--> statement-breakpoint
-- #EXP-2805 (c): a device whose Computer use switch is on now keeps it on
-- when its build starts holding the switch (an upgrade is not an off).
UPDATE "devices" SET "computer_use_grandfathered" = true WHERE ("launch_defaults"->>'computerUse') = 'true';
