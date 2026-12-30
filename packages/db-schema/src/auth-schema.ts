import { sql } from "drizzle-orm"
import {
  type AnyPgColumn,
  pgTable,
  text,
  timestamp,
  boolean,
  integer,
  index,
  jsonb,
  uniqueIndex,
  uuid,
} from "drizzle-orm/pg-core"

export const users = pgTable(
  `users`,
  {
    id: text(`id`).primaryKey(),
    name: text(`name`).notNull(),
    email: text(`email`).notNull().unique(),
    emailVerified: boolean(`email_verified`)
      .$defaultFn(() => false)
      .notNull(),
    image: text(`image`),
    isAdmin: boolean(`is_admin`)
      .$defaultFn(() => false)
      .notNull(),
    creemCustomerId: text(`creem_customer_id`),
    hadTrial: boolean(`had_trial`).notNull().default(false),
    onboardingCompletedAt: timestamp(`onboarding_completed_at`, {
      withTimezone: true,
    }),
    // One-shot dismissal of the "Get the desktop app" card on the web Agents
    // view. SERVER-ONLY (users shape allowlist pins 6 columns; this never syncs).
    desktopAppCardDismissedAt: timestamp(`desktop_app_card_dismissed_at`, {
      withTimezone: true,
    }),
    // Signup attribution (EXP-362) — SERVER-ONLY like the dismissal stamps;
    // never syncs. Stamped once, right after account creation: the ref/utm/
    // referrer values ride URLs (cookieless — see conversion_events), and the
    // anonymous id is the daily hash computed from the signup request, linking
    // the account to its same-day `landing` event.
    signupRef: text(`signup_ref`),
    signupUtmSource: text(`signup_utm_source`),
    signupUtmMedium: text(`signup_utm_medium`),
    signupUtmCampaign: text(`signup_utm_campaign`),
    signupReferrer: text(`signup_referrer`),
    signupLandingPath: text(`signup_landing_path`),
    // Creem's signed affiliate click token (EXP-384) — rides the same URL
    // pipeline as ref/utm and is re-appended to the hosted checkout URL so
    // the affiliate commission survives Creem's own redirect-set cookie being
    // purged between signup and checkout. Opaque, SERVER-ONLY like the rest.
    signupCreemRef: text(`signup_creem_ref`),
    signupAnonymousId: text(`signup_anonymous_id`),
    // IANA timezone name (e.g. `Europe/Berlin`) — the clock the daily digest's
    // send hour is interpreted in. Claimed once from the client at first
    // authenticated load; NULL means "never captured" and resolves to UTC.
    // SERVER-ONLY like the stamps above (the users shape allowlist pins 6
    // columns; this never syncs).
    timezone: text(`timezone`),
    // EXP-630 placeholder members: a row created by an email invite (or the
    // Linear import's member mapping) BEFORE the person has signed up, so
    // issues, comments and events can be attributed to them at once. Set
    // while the row has no credentials of its own; cleared the moment it is
    // claimed — a session for it (OAuth link, sign-in code, password reset),
    // or the invite's accept merging it into the accepting account. Unclaimed
    // placeholders receive no notification email. SERVER-ONLY (the users
    // shape allowlist pins 6 columns); clients learn "invited, not joined"
    // from the pending invite's synced `placeholder_user_id`.
    placeholderAt: timestamp(`placeholder_at`, { withTimezone: true }),
    // EXP-1126: stamped the moment the primary email is CHANGED (Better Auth
    // `user.update.before`, the OTP change-email flow). INITIAL_ADMIN_EMAILS
    // matches on email, so promotion (boot pass + verification hook) skips
    // stamped rows: a change may never grant admin; the flag is only ever
    // added for the address an account registered with. SERVER-ONLY (the
    // users shape allowlist pins 6 columns).
    emailChangedAt: timestamp(`email_changed_at`, { withTimezone: true }),
    // Trigger-maintained membership mirror (REV-37, sync_user_team_ids in the
    // custom trigger file): the user's team ids, sorted for determinism. It
    // exists so the users shape's where clause can be
    // `id = me OR team_ids && {my teams}` — bounded by the CALLER's team
    // count — instead of enumerating every readable co-member id, whose URL
    // grew with instance size until Electric's request-line limit 414'd the
    // shape. FILTER-ONLY: excluded from the shape's columns allowlist
    // (device_worktrees mirror precedent); never write it from the app.
    // users.updated_at is app-stamped (no update_updated_at trigger on
    // users), so mirror writes never restamp it.
    teamIds: uuid(`team_ids`).array().notNull().default(sql`'{}'::uuid[]`),
    createdAt: timestamp(`created_at`)
      .$defaultFn(() => /* @__PURE__ */ new Date())
      .notNull(),
    updatedAt: timestamp(`updated_at`)
      .$defaultFn(() => /* @__PURE__ */ new Date())
      .notNull(),
  },
  (table) => [
    index(`idx_users_signup_anonymous_id`).on(table.signupAnonymousId),
  ]
)

// EXP-1291: renamed from `sessions` (the product session tree took the name).
// Better Auth still resolves it as its `sessions` model (lib/auth/index.ts
// maps the key).
export const authSessions = pgTable(`auth_sessions`, {
  id: text(`id`).primaryKey(),
  expiresAt: timestamp(`expires_at`).notNull(),
  token: text(`token`).notNull().unique(),
  createdAt: timestamp(`created_at`).notNull(),
  updatedAt: timestamp(`updated_at`).notNull(),
  ipAddress: text(`ip_address`),
  userAgent: text(`user_agent`),
  userId: text(`user_id`)
    .notNull()
    .references(() => users.id, { onDelete: `cascade` }),
  // The passkey or linked login it was made with (lib/auth/signed-in-with.ts).
  signedInWith: text(`signed_in_with`),
})

export const accounts = pgTable(`accounts`, {
  id: text(`id`).primaryKey(),
  accountId: text(`account_id`).notNull(),
  providerId: text(`provider_id`).notNull(),
  userId: text(`user_id`)
    .notNull()
    .references(() => users.id, { onDelete: `cascade` }),
  accessToken: text(`access_token`),
  refreshToken: text(`refresh_token`),
  idToken: text(`id_token`),
  accessTokenExpiresAt: timestamp(`access_token_expires_at`),
  refreshTokenExpiresAt: timestamp(`refresh_token_expires_at`),
  scope: text(`scope`),
  password: text(`password`),
  createdAt: timestamp(`created_at`).notNull(),
  updatedAt: timestamp(`updated_at`).notNull(),
})

export const verifications = pgTable(`verifications`, {
  id: text(`id`).primaryKey(),
  identifier: text(`identifier`).notNull(),
  value: text(`value`).notNull(),
  expiresAt: timestamp(`expires_at`).notNull(),
  createdAt: timestamp(`created_at`).$defaultFn(
    () => /* @__PURE__ */ new Date()
  ),
  updatedAt: timestamp(`updated_at`).$defaultFn(
    () => /* @__PURE__ */ new Date()
  ),
})

// LEGACY tables of the better-auth 1.6 `mcp` plugin (plaintext tokens).
// better-auth 1.7 replaced that plugin with `@better-auth/mcp` on
// `@better-auth/oauth-provider` (the `oauth2_*` tables below); these stay,
// untouched and unread by Better Auth (their exports no longer match a model
// name), so a rollback to a 1.6 image finds its rows, and the boot-time
// import (apps/web/src/lib/auth/legacy-mcp-oauth.ts) copies what a 1.6
// container minted into the new tables. Drop them once no rollback target
// predates 1.7.

export const legacyOauthApplications = pgTable(`oauth_applications`, {
  id: text(`id`).primaryKey(),
  name: text(`name`).notNull(),
  icon: text(`icon`),
  metadata: text(`metadata`),
  clientId: text(`client_id`).notNull().unique(),
  clientSecret: text(`client_secret`),
  redirectUrls: text(`redirect_urls`).notNull(),
  type: text(`type`).notNull(),
  disabled: boolean(`disabled`)
    .$defaultFn(() => false)
    .notNull(),
  userId: text(`user_id`).references(() => users.id, { onDelete: `cascade` }),
  createdAt: timestamp(`created_at`).notNull(),
  updatedAt: timestamp(`updated_at`).notNull(),
})

export const legacyOauthAccessTokens = pgTable(`oauth_access_tokens`, {
  id: text(`id`).primaryKey(),
  accessToken: text(`access_token`).notNull().unique(),
  refreshToken: text(`refresh_token`).notNull().unique(),
  accessTokenExpiresAt: timestamp(`access_token_expires_at`).notNull(),
  refreshTokenExpiresAt: timestamp(`refresh_token_expires_at`).notNull(),
  clientId: text(`client_id`)
    .notNull()
    .references(() => legacyOauthApplications.clientId, { onDelete: `cascade` }),
  userId: text(`user_id`).references(() => users.id, { onDelete: `cascade` }),
  scopes: text(`scopes`).notNull(),
  createdAt: timestamp(`created_at`).notNull(),
  updatedAt: timestamp(`updated_at`).notNull(),
})

export const legacyOauthConsents = pgTable(`oauth_consents`, {
  id: text(`id`).primaryKey(),
  clientId: text(`client_id`)
    .notNull()
    .references(() => legacyOauthApplications.clientId, { onDelete: `cascade` }),
  userId: text(`user_id`)
    .notNull()
    .references(() => users.id, { onDelete: `cascade` }),
  scopes: text(`scopes`).notNull(),
  consentGiven: boolean(`consent_given`).notNull(),
  createdAt: timestamp(`created_at`).notNull(),
  updatedAt: timestamp(`updated_at`).notNull(),
})


// Tables of `@better-auth/oauth-provider` (via `@better-auth/mcp`, better-auth
// 1.7): the MCP OAuth authorization server. With `usePlural: true` Better Auth
// looks up `oauthClients`, `oauthResources`, `oauthClientResources`,
// `oauthRefreshTokens`, `oauthAccessTokens`, `oauthConsents` and
// `oauthClientAssertions`; the physical names carry `oauth2_` so they never
// collide with the legacy 1.6 tables above. Field list = the plugin schema.
// Tokens are stored hashed (SHA-256, base64url), never in plaintext.

export const oauthClients = pgTable(
  `oauth2_clients`,
  {
    id: text(`id`).primaryKey(),
    clientId: text(`client_id`).notNull().unique(),
    clientSecret: text(`client_secret`),
    clientDiscoveryId: text(`client_discovery_id`),
    disabled: boolean(`disabled`).default(false),
    skipConsent: boolean(`skip_consent`),
    enableEndSession: boolean(`enable_end_session`),
    subjectType: text(`subject_type`),
    scopes: text(`scopes`).array(),
    clientCredentialsScopes: text(`client_credentials_scopes`).array(),
    userId: text(`user_id`).references(() => users.id, { onDelete: `cascade` }),
    createdAt: timestamp(`created_at`),
    updatedAt: timestamp(`updated_at`),
    name: text(`name`),
    uri: text(`uri`),
    icon: text(`icon`),
    contacts: text(`contacts`).array(),
    tos: text(`tos`),
    policy: text(`policy`),
    softwareId: text(`software_id`),
    softwareVersion: text(`software_version`),
    softwareStatement: text(`software_statement`),
    redirectUris: text(`redirect_uris`).array().notNull(),
    postLogoutRedirectUris: text(`post_logout_redirect_uris`).array(),
    backchannelLogoutUri: text(`backchannel_logout_uri`),
    backchannelLogoutSessionRequired: boolean(`backchannel_logout_session_required`),
    tokenEndpointAuthMethod: text(`token_endpoint_auth_method`),
    applicationType: text(`application_type`),
    jwks: text(`jwks`),
    jwksUri: text(`jwks_uri`),
    grantTypes: text(`grant_types`).array(),
    responseTypes: text(`response_types`).array(),
    requirePKCE: boolean(`require_pkce`),
    dpopBoundAccessTokens: boolean(`dpop_bound_access_tokens`).default(false),
    referenceId: text(`reference_id`),
    metadata: jsonb(`metadata`),
  },
  (table) => [index(`oauth2_clients_user_id_idx`).on(table.userId)]
)

export const oauthResources = pgTable(`oauth2_resources`, {
  id: text(`id`).primaryKey(),
  identifier: text(`identifier`).notNull().unique(),
  name: text(`name`).notNull(),
  accessTokenTtl: integer(`access_token_ttl`),
  refreshTokenTtl: integer(`refresh_token_ttl`),
  signingAlgorithm: text(`signing_algorithm`),
  signingKeyId: text(`signing_key_id`),
  allowedScopes: text(`allowed_scopes`).array(),
  customClaims: jsonb(`custom_claims`),
  dpopBoundAccessTokensRequired: boolean(`dpop_bound_access_tokens_required`).default(false),
  disabled: boolean(`disabled`).default(false),
  createdAt: timestamp(`created_at`),
  updatedAt: timestamp(`updated_at`),
  policyVersion: integer(`policy_version`).default(1),
  metadata: jsonb(`metadata`),
})

export const oauthClientResources = pgTable(
  `oauth2_client_resources`,
  {
    id: text(`id`).primaryKey(),
    clientId: text(`client_id`)
      .notNull()
      .references(() => oauthClients.clientId, { onDelete: `cascade` }),
    resourceId: text(`resource_id`)
      .notNull()
      .references(() => oauthResources.identifier, { onDelete: `cascade` }),
    metadata: jsonb(`metadata`),
    createdAt: timestamp(`created_at`),
  },
  (table) => [
    uniqueIndex(`oauth2_client_resources_client_resource_uidx`).on(table.clientId, table.resourceId),
    index(`oauth2_client_resources_resource_id_idx`).on(table.resourceId),
  ]
)

export const oauthRefreshTokens = pgTable(
  `oauth2_refresh_tokens`,
  {
    id: text(`id`).primaryKey(),
    token: text(`token`).notNull().unique(),
    clientId: text(`client_id`)
      .notNull()
      .references(() => oauthClients.clientId, { onDelete: `cascade` }),
    sessionId: text(`session_id`).references(() => authSessions.id, { onDelete: `set null` }),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    referenceId: text(`reference_id`),
    authorizationCodeId: text(`authorization_code_id`),
    resources: text(`resources`).array(),
    requestedUserInfoClaims: text(`requested_user_info_claims`).array(),
    expiresAt: timestamp(`expires_at`).notNull(),
    createdAt: timestamp(`created_at`).notNull(),
    revoked: timestamp(`revoked`),
    rotatedAt: timestamp(`rotated_at`),
    rotationReplayResponse: text(`rotation_replay_response`),
    rotationReplayExpiresAt: timestamp(`rotation_replay_expires_at`),
    authTime: timestamp(`auth_time`),
    confirmation: jsonb(`confirmation`),
    scopes: text(`scopes`).array().notNull(),
  },
  (table) => [
    index(`oauth2_refresh_tokens_client_id_idx`).on(table.clientId),
    index(`oauth2_refresh_tokens_session_id_idx`).on(table.sessionId),
    index(`oauth2_refresh_tokens_user_id_idx`).on(table.userId),
    index(`oauth2_refresh_tokens_authorization_code_id_idx`).on(table.authorizationCodeId),
  ]
)

export const oauthAccessTokens = pgTable(
  `oauth2_access_tokens`,
  {
    id: text(`id`).primaryKey(),
    token: text(`token`).notNull().unique(),
    clientId: text(`client_id`)
      .notNull()
      .references(() => oauthClients.clientId, { onDelete: `cascade` }),
    sessionId: text(`session_id`).references(() => authSessions.id, { onDelete: `set null` }),
    userId: text(`user_id`).references(() => users.id, { onDelete: `cascade` }),
    referenceId: text(`reference_id`),
    authorizationCodeId: text(`authorization_code_id`),
    resources: text(`resources`).array(),
    requestedUserInfoClaims: text(`requested_user_info_claims`).array(),
    refreshId: text(`refresh_id`).references(() => oauthRefreshTokens.id, { onDelete: `cascade` }),
    expiresAt: timestamp(`expires_at`).notNull(),
    createdAt: timestamp(`created_at`).notNull(),
    revoked: timestamp(`revoked`),
    confirmation: jsonb(`confirmation`),
    scopes: text(`scopes`).array().notNull(),
  },
  (table) => [
    index(`oauth2_access_tokens_client_id_idx`).on(table.clientId),
    index(`oauth2_access_tokens_session_id_idx`).on(table.sessionId),
    index(`oauth2_access_tokens_user_id_idx`).on(table.userId),
    index(`oauth2_access_tokens_authorization_code_id_idx`).on(table.authorizationCodeId),
    index(`oauth2_access_tokens_refresh_id_idx`).on(table.refreshId),
  ]
)

export const oauthConsents = pgTable(
  `oauth2_consents`,
  {
    id: text(`id`).primaryKey(),
    clientId: text(`client_id`)
      .notNull()
      .references(() => oauthClients.clientId, { onDelete: `cascade` }),
    userId: text(`user_id`).references(() => users.id, { onDelete: `cascade` }),
    referenceId: text(`reference_id`),
    resources: text(`resources`).array(),
    requestedUserInfoClaims: text(`requested_user_info_claims`).array(),
    scopes: text(`scopes`).array().notNull(),
    createdAt: timestamp(`created_at`).notNull(),
    updatedAt: timestamp(`updated_at`).notNull(),
  },
  (table) => [
    index(`oauth2_consents_client_id_idx`).on(table.clientId),
    index(`oauth2_consents_user_id_idx`).on(table.userId),
  ]
)

// Single-use client-assertion ids (`jti`): the id IS the replay key.
export const oauthClientAssertions = pgTable(`oauth2_client_assertions`, {
  id: text(`id`).primaryKey(),
  expiresAt: timestamp(`expires_at`).notNull(),
})

// NOTE: `creem_subscriptions` lives in `schema.ts` (not here) so its
// `team_id` FK can reference `teams` without auth-schema.ts taking a
// static import on schema.ts — that edge would form an eval-time circular
// import (schema.ts re-exports auth-schema.ts) and crash `createSelectSchema`.
// The Better Auth adapter still receives it via the `@/db/auth-schema`
// re-export in the web app.

// Table for the better-auth `deviceAuthorization` plugin (EXP-403 CLI
// login, RFC 8628). With `usePlural: true` on the drizzle adapter, Better
// Auth looks up schema export `deviceCodes` for the `deviceCode` model.
// Field list mirrors the plugin schema exactly (no timestamps there);
// `pollingInterval` is stored in milliseconds. Rows are short-lived — the
// plugin deletes them on token issue / deny / expiry-poll.
export const deviceCodes = pgTable(
  `device_codes`,
  {
    id: text(`id`).primaryKey(),
    deviceCode: text(`device_code`).notNull(),
    userCode: text(`user_code`).notNull(),
    // Claimed by the verifying session's user; null until claimed. Cascade
    // like every other user-linked auth table (REV2-16).
    userId: text(`user_id`).references(() => users.id, {
      onDelete: `cascade`,
    }),
    expiresAt: timestamp(`expires_at`).notNull(),
    status: text(`status`).notNull(),
    lastPolledAt: timestamp(`last_polled_at`),
    pollingInterval: integer(`polling_interval`),
    clientId: text(`client_id`),
    scope: text(`scope`),
    // The approving sign-in's (lib/auth/signed-in-with.ts).
    signedInWith: text(`signed_in_with`),
  },
  (table) => [
    index(`device_codes_device_code_idx`).on(table.deviceCode),
    index(`device_codes_user_code_idx`).on(table.userCode),
    index(`device_codes_user_id_idx`).on(table.userId),
  ]
)

// Table for the better-auth `@better-auth/api-key` plugin. With
// `usePlural: true` on the drizzle adapter, Better Auth looks up
// schema export `apikeys` for the `apikey` model.
export const apikeys = pgTable(
  `apikeys`,
  {
    id: text(`id`).primaryKey(),
    configId: text(`config_id`).notNull(),
    name: text(`name`),
    start: text(`start`),
    // The owning user's id. Better Auth's api-key plugin calls this
    // `reference_id` (not `user_id`), but it must cascade like every other
    // user-linked auth table — account deletion relies on it (REV2-16).
    referenceId: text(`reference_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    prefix: text(`prefix`),
    key: text(`key`).notNull(),
    refillInterval: integer(`refill_interval`),
    refillAmount: integer(`refill_amount`),
    lastRefillAt: timestamp(`last_refill_at`),
    enabled: boolean(`enabled`)
      .$defaultFn(() => true)
      .notNull(),
    rateLimitEnabled: boolean(`rate_limit_enabled`)
      .$defaultFn(() => true)
      .notNull(),
    rateLimitTimeWindow: integer(`rate_limit_time_window`),
    rateLimitMax: integer(`rate_limit_max`),
    requestCount: integer(`request_count`)
      .$defaultFn(() => 0)
      .notNull(),
    remaining: integer(`remaining`),
    lastRequest: timestamp(`last_request`),
    expiresAt: timestamp(`expires_at`),
    createdAt: timestamp(`created_at`).notNull(),
    updatedAt: timestamp(`updated_at`).notNull(),
    permissions: text(`permissions`),
    metadata: text(`metadata`),
    // The key that minted this one, which takes it along when deleted.
    mintedByKeyId: text(`minted_by_key_id`).references((): AnyPgColumn => apikeys.id, { onDelete: `cascade` }),
    // #EXP-2934: the sign-in (`auth_sessions.id`, or the API key a computer
    // is signed in with) whose computer made this key: Remove revokes it
    // with that sign-in (lib/auth/device-sign-ins.ts). No FK: a sign-in
    // that expires leaves its keys.
    mintedBySignInId: text(`minted_by_sign_in_id`),
    // That sign-in's (lib/auth/signed-in-with.ts).
    signedInWith: text(`signed_in_with`),
  },
  (table) => [
    index(`apikeys_config_id_idx`).on(table.configId),
    index(`apikeys_minted_by_key_id_idx`).on(table.mintedByKeyId),
    index(`apikeys_minted_by_sign_in_id_idx`).on(table.mintedBySignInId),
    index(`apikeys_reference_id_idx`).on(table.referenceId),
    index(`apikeys_key_idx`).on(table.key),
  ]
)

// Table for the `@better-auth/passkey` plugin (EXP-857 passkey login). With
// `usePlural: true` on the drizzle adapter, Better Auth looks up schema export
// `passkeys` for the `passkey` model; the property keys MUST match the plugin's
// field names (`credentialID`, not `credentialId`) because the adapter resolves
// columns by key. One row per registered WebAuthn credential; `counter` is the
// signature counter the verifier bumps on every login (clone detection),
// `backedUp`/`deviceType` come from the authenticator flags, `transports` is a
// comma-joined list the client echoes back as allowCredentials hints. Cascades
// like every other user-linked auth table (REV2-16). SERVER-ONLY, never synced.
export const passkeys = pgTable(
  `passkeys`,
  {
    id: text(`id`).primaryKey(),
    name: text(`name`),
    publicKey: text(`public_key`).notNull(),
    userId: text(`user_id`)
      .notNull()
      .references(() => users.id, { onDelete: `cascade` }),
    credentialID: text(`credential_id`).notNull(),
    counter: integer(`counter`).notNull(),
    deviceType: text(`device_type`).notNull(),
    backedUp: boolean(`backed_up`).notNull(),
    transports: text(`transports`),
    createdAt: timestamp(`created_at`).$defaultFn(
      () => /* @__PURE__ */ new Date()
    ),
    aaguid: text(`aaguid`),
  },
  (table) => [
    index(`passkeys_user_id_idx`).on(table.userId),
    index(`passkeys_credential_id_idx`).on(table.credentialID),
  ]
)
