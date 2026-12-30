// Transactional email — the SINGLE sender for the whole app. Two transports:
//
//   1. Amazon SES (cloud): AWS_SES_REGION set → SESv2 SendEmail via the AWS
//      SDK. Credentials resolve through the standard AWS chain —
//      AWS_ACCESS_KEY_ID/AWS_SECRET_ACCESS_KEY env pair in practice.
//   2. SMTP (self-host): SMTP_HOST set → nodemailer (lazy-imported so the
//      module graph stays light when SMTP is unused).
//
// SES wins when both are configured. With neither, every send is a logged
// no-op so auth + notification flows degrade gracefully instead of throwing;
// `emailEnabled` (lib/email-enabled.ts — a SEPARATE module because it is
// client-reachable while this one must never be) lets the UI hide
// email-dependent affordances (forgot-password, the email-notification prefs
// panel) on such instances.
//
// SERVER-ONLY: this module statically imports the db for the send-time
// suppression check. Nothing client-reachable may import it — the Postgres
// driver in the browser bundle black-screens the app (v0.18.10 outage).

// Static named imports on purpose: a dynamic import() of this package makes
// rollup emit its full module namespace, whose frozen `$Command: Command`
// entry references a smithy binding treeshaking already dropped —
// ReferenceError at import, every SES send dead. Named imports never build
// that namespace. (nodemailer stays lazy; it doesn't have the problem.)
import {
  PutSuppressedDestinationCommand,
  SendEmailCommand,
  SESv2Client,
} from "@aws-sdk/client-sesv2"
import type { Transporter } from "nodemailer"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { emailBounces, emailDeliveries } from "@/db/schema"
import { suppressesEmail } from "@/lib/email-bounces"
import { unescapeReporterText } from "@/lib/reporter-text"

export type EmailProvider = `ses` | `smtp`

export type EmailSendResult = {
  // false when no transport is configured (the logged no-op) or when the
  // address is suppressed (see below).
  delivered: boolean
  provider: EmailProvider | null
  messageId: string | null
  // Echoed back so ledger writers can persist it without re-deriving the
  // wrapper-internal subject string.
  subject: string
  // true when the send was refused because the address has a hard bounce or
  // complaint on record — the application-side suppression layer on top of
  // the SES account-level suppression list. Covers both transports.
  suppressed?: boolean
}

// Ledger status for an email_deliveries row from a send result.
export function deliveryStatus(
  result: EmailSendResult
): `sent` | `suppressed` | `failed` {
  if (result.delivered) return `sent`
  return result.suppressed ? `suppressed` : `failed`
}

// Pure mapping from a send result to the email_deliveries columns it
// determines — split out of recordEmailDelivery so it is unit-testable.
export function deliveryRowFromResult(result: EmailSendResult): {
  status: `sent` | `suppressed` | `failed`
  provider: EmailProvider | null
  providerMessageId: string | null
  subject: string
  sentAt: Date | null
  error: string | null
} {
  return {
    status: deliveryStatus(result),
    provider: result.provider,
    providerMessageId: result.messageId,
    subject: result.subject,
    sentAt: result.delivered ? new Date() : null,
    error: result.delivered
      ? null
      : result.suppressed
        ? `recipient suppressed (bounce/complaint on record)`
        : `no email transport configured`,
  }
}

// Append an email_deliveries ledger row for a completed send. Used by the
// streams without their own inline ledger writes (auth mail, the contact
// form); the older streams keep their call-site inserts. Failures are
// swallowed on purpose — an audit-ledger insert must never break a password
// reset or a contact-form submission.
export async function recordEmailDelivery(args: {
  userId?: string | null
  toEmail: string
  issueId?: string | null
  kind: string
  result: EmailSendResult
}): Promise<void> {
  try {
    await db.insert(emailDeliveries).values({
      userId: args.userId ?? null,
      toEmail: args.toEmail,
      issueId: args.issueId ?? null,
      kind: args.kind,
      ...deliveryRowFromResult(args.result),
    })
  } catch (err) {
    console.error(`[email] failed to record ${args.kind} delivery:`, err)
  }
}

// Application-side suppression: an address with a recorded complaint or a
// Permanent (hard) bounce is never mailed again by ANY stream — the single
// enforcement point is sendEmail below. Soft (Transient) bounces don't
// suppress; the SES account-level list stays as the second, provider-side
// layer. A stamped suppressed_at also suppresses on its own (REV-43): once
// an address made it onto the SES account-level list, no later feedback
// event may un-suppress it here, whatever the classification columns say.
export async function isEmailSuppressed(email: string): Promise<boolean> {
  const [row] = await db
    .select({
      kind: emailBounces.kind,
      bounceType: emailBounces.bounceType,
      suppressedAt: emailBounces.suppressedAt,
    })
    .from(emailBounces)
    .where(eq(sql`lower(${emailBounces.email})`, email.trim().toLowerCase()))
    .limit(1)
  if (!row) return false
  return row.suppressedAt != null || suppressesEmail(row.kind, row.bounceType)
}

function fromAddress(): string {
  return process.env.EMAIL_FROM ?? `Exponential <noreply@exponential.at>`
}

// SESv2 client singleton (cloud path).
let sesClient: SESv2Client | null = null

function getSesClient() {
  if (sesClient) return sesClient
  sesClient = new SESv2Client({ region: process.env.AWS_SES_REGION })
  return sesClient
}

// Lazy nodemailer transporter singleton (SMTP self-host path). The runtime
// import stays dynamic so nodemailer is only loaded when SMTP is configured.
let smtpTransporter: Transporter | null = null

async function getSmtpTransporter() {
  if (smtpTransporter) return smtpTransporter
  const nodemailer = await import(`nodemailer`)
  const port = Number(process.env.SMTP_PORT ?? 587)
  smtpTransporter = nodemailer.createTransport({
    host: process.env.SMTP_HOST,
    port,
    // Implicit TLS for 465 unless overridden; STARTTLS otherwise.
    secure: process.env.SMTP_SECURE
      ? process.env.SMTP_SECURE === `true`
      : port === 465,
    auth: process.env.SMTP_USER
      ? {
          user: process.env.SMTP_USER,
          pass: process.env.SMTP_PASS,
        }
      : undefined,
    // nodemailer waits minutes for a server that never answers.
    connectionTimeout: 10_000,
    greetingTimeout: 10_000,
    socketTimeout: 30_000,
  })
  return smtpTransporter
}

// Add an address to the SES ACCOUNT-LEVEL suppression list — SES then drops
// sends to it before they ever reach the recipient's mail server, protecting
// sender reputation (EXP-227). Admin-console action; throws when SES isn't
// the configured transport.
export async function suppressSesDestination(
  email: string,
  reason: `BOUNCE` | `COMPLAINT`
): Promise<void> {
  if (!process.env.AWS_SES_REGION) {
    throw new Error(`SES is not configured (AWS_SES_REGION unset)`)
  }
  const client = getSesClient()
  await client.send(
    new PutSuppressedDestinationCommand({ EmailAddress: email, Reason: reason })
  )
}

export async function sendEmail(args: {
  to: string
  subject: string
  html: string
  text: string
  // SES rejects Reply-To (and other envelope fields) as a custom Simple
  // header — reply-to must go through this dedicated field, never `headers`.
  replyTo?: string
  headers?: Record<string, string>
}): Promise<EmailSendResult> {
  if (await isEmailSuppressed(args.to)) {
    // Deliberately quiet about the address itself — no PII in server logs.
    process.stderr.write(
      `[email] suppressed recipient — dropping "${args.subject}"\n`
    )
    return {
      delivered: false,
      provider: null,
      messageId: null,
      subject: args.subject,
      suppressed: true,
    }
  }

  // A monitored default reply address (EMAIL_REPLY_TO) so mail from a
  // noreply@ sender still offers a human path back — explicit per-send
  // replyTo wins.
  const replyTo = args.replyTo ?? process.env.EMAIL_REPLY_TO ?? undefined

  if (process.env.AWS_SES_REGION) {
    const client = getSesClient()
    const out = await client.send(
      new SendEmailCommand({
        FromEmailAddress: fromAddress(),
        Destination: { ToAddresses: [args.to] },
        ReplyToAddresses: replyTo ? [replyTo] : undefined,
        Content: {
          Simple: {
            Subject: { Data: args.subject, Charset: `UTF-8` },
            Body: {
              Html: { Data: args.html, Charset: `UTF-8` },
              Text: { Data: args.text, Charset: `UTF-8` },
            },
            Headers: args.headers
              ? Object.entries(args.headers).map(([Name, Value]) => ({
                  Name,
                  Value,
                }))
              : undefined,
          },
        },
      })
    )
    return {
      delivered: true,
      provider: `ses`,
      messageId: out.MessageId ?? null,
      subject: args.subject,
    }
  }

  if (process.env.SMTP_HOST) {
    const transporter = await getSmtpTransporter()
    const info = await transporter.sendMail({
      from: fromAddress(),
      to: args.to,
      subject: args.subject,
      html: args.html,
      text: args.text,
      replyTo,
      headers: args.headers,
    })
    return {
      delivered: true,
      provider: `smtp`,
      messageId: (info as { messageId?: string }).messageId ?? null,
      subject: args.subject,
    }
  }

  process.stderr.write(
    `[email] no transport configured (AWS_SES_REGION / SMTP_HOST unset) — dropping "${args.subject}" to ${args.to}\n`
  )
  return { delivered: false, provider: null, messageId: null, subject: args.subject }
}

// Headings/bodies interpolate user content (issue titles, comment previews) —
// escape them so a title like `<img onerror=…>` can't inject markup into the
// rendered email.
function escapeHtml(value: string): string {
  return value
    .replace(/&/g, `&amp;`)
    .replace(/</g, `&lt;`)
    .replace(/>/g, `&gt;`)
    .replace(/"/g, `&quot;`)
    .replace(/'/g, `&#39;`)
}

// Minimal dark-friendly template shared by the auth + notification emails: a
// heading, one line of context, a single action button (plus the raw link for
// clients that strip styles), and an optional unsubscribe footer.
function actionEmailHtml(args: {
  heading: string
  body: string
  /** Listed under the body, one row each, then a closing line. */
  list?: { items: string[]; after: string }
  /** A line below the button. */
  note?: string
  actionLabel: string
  actionUrl: string
  unsubscribeUrl?: string
}): string {
  const paragraph = (text: string) => `
      <p style="margin:0 0 24px;font-size:14px;line-height:1.6;color:#3f3f46;">${escapeHtml(text)}</p>`
  const list = args.list
    ? `
      <ul style="margin:0 0 24px;padding-left:20px;font-size:14px;line-height:1.6;color:#18181b;">${args.list.items.map((item) => `<li>${escapeHtml(item)}</li>`).join(``)}</ul>${paragraph(args.list.after)}`
    : ``
  const note = args.note ? `
      <p style="margin:24px 0 0;font-size:14px;line-height:1.6;color:#3f3f46;">${escapeHtml(args.note)}</p>` : ``
  const unsubscribeFooter = args.unsubscribeUrl
    ? `
      <p style="margin:16px 0 0;font-size:12px;line-height:1.6;color:#a1a1aa;">
        You receive these emails because notifications are enabled for your account.
        <a href="${args.unsubscribeUrl}" style="color:#71717a;">Unsubscribe from email notifications</a>
      </p>`
    : ``
  return `<!doctype html>
<html>
  <body style="margin:0;padding:32px 16px;background:#fafafa;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;color:#18181b;">
    <div style="max-width:480px;margin:0 auto;background:#ffffff;border:1px solid #e4e4e7;border-radius:12px;padding:32px;">
      <h1 style="margin:0 0 12px;font-size:18px;">${escapeHtml(args.heading)}</h1>
      <p style="margin:0 0 24px;font-size:14px;line-height:1.6;color:#3f3f46;">${escapeHtml(args.body)}</p>${list}
      <a href="${args.actionUrl}"
         style="display:inline-block;background:#18181b;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:10px 20px;border-radius:8px;">
        ${args.actionLabel}
      </a>${note}
      <p style="margin:24px 0 0;font-size:12px;line-height:1.6;color:#a1a1aa;">
        If the button doesn't work, copy this link into your browser:<br/>
        <a href="${args.actionUrl}" style="color:#71717a;word-break:break-all;">${args.actionUrl}</a>
      </p>${unsubscribeFooter}
    </div>
  </body>
</html>`
}

// EXP-857 passwordless login: the 6-digit one-time code the email-otp plugin
// minted. No link on purpose (the code is typed where the login started, on
// any client), and the code is a short-lived credential — never log it.
function codeEmailHtml(args: { heading: string; body: string; code: string }): string {
  return `<!doctype html>
<html>
  <body style="margin:0;padding:32px 16px;background:#fafafa;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;color:#18181b;">
    <div style="max-width:480px;margin:0 auto;background:#ffffff;border:1px solid #e4e4e7;border-radius:12px;padding:32px;">
      <h1 style="margin:0 0 12px;font-size:18px;">${escapeHtml(args.heading)}</h1>
      <p style="margin:0 0 24px;font-size:14px;line-height:1.6;color:#3f3f46;">${escapeHtml(args.body)}</p>
      <p style="margin:0 0 24px;font-size:32px;font-weight:700;letter-spacing:0.3em;font-variant-numeric:tabular-nums;">${escapeHtml(args.code)}</p>
      <p style="margin:0;font-size:12px;line-height:1.6;color:#a1a1aa;">
        If you didn't request this code, you can ignore this email. Nobody can sign in without it.
      </p>
    </div>
  </body>
</html>`
}

export async function sendSignInCodeEmail(args: {
  to: string
  code: string
}): Promise<EmailSendResult> {
  const result = await sendEmail({
    to: args.to,
    subject: `${args.code} is your Exponential code`,
    html: codeEmailHtml({
      heading: `Your Exponential code`,
      body: `Enter this code to continue. It expires in 10 minutes and works once.`,
      code: args.code,
    }),
    text: `Your Exponential code is ${args.code}\n\nEnter it to continue. It expires in 10 minutes and works once. If you didn't request it, ignore this email.`,
  })
  // What the delivery log keeps.
  return { ...result, subject: `Your Exponential code` }
}

// EXP-1126: the code that confirms a NEW primary email (Better Auth's
// emailOTP `change-email` type). Mailed to the address being adopted, never
// the current one — proving the new mailbox is the whole point.
export async function sendEmailChangeCodeEmail(args: {
  to: string
  code: string
}): Promise<EmailSendResult> {
  const result = await sendEmail({
    to: args.to,
    subject: `${args.code} confirms your new Exponential email`,
    html: codeEmailHtml({
      heading: `Confirm your new email`,
      body: `Enter this code in Exponential to make this address your sign-in email. It expires in 10 minutes and works once. If you didn't ask for this, ignore this email.`,
      code: args.code,
    }),
    text: `Your Exponential code is ${args.code}\n\nEnter it to make this address your sign-in email. It expires in 10 minutes and works once. If you didn't ask for this, ignore this email.`,
  })
  // What the delivery log keeps.
  return { ...result, subject: `Confirm your new Exponential email` }
}

// The notice the OLD primary address gets once the change above went through
// (the code alone only ever reaches the new mailbox, so without this the
// person whose account was re-homed would never hear of it). Plain, no link:
// a leaked session cannot turn it into a phishing hook.
/** Who helps with an account here: the address replies go to, on the cloud
 *  ours, elsewhere whoever runs the server. */
function whomToContact(): string {
  const address = process.env.EMAIL_REPLY_TO || ((process.env.CLOUD_INSTANCE ?? ``).toLowerCase() === `true` ? `support@exponential.at` : ``)
  return address ? `contact ${address}` : `contact the person who runs your server`
}

export async function sendEmailChangedNoticeEmail(args: {
  to: string
  newEmail: string
}): Promise<EmailSendResult> {
  const lines = [
    `You now sign in to Exponential with ${args.newEmail}. All other devices were signed out.`,
    `If this wasn't you, ${whomToContact()}.`,
  ]
  return await sendEmail({
    to: args.to,
    subject: `Your sign-in email changed`,
    html: `<!DOCTYPE html>
<html>
  <body style="margin:0;padding:0;background:#09090b;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;color:#fafafa;">
    <div style="max-width:480px;margin:0 auto;padding:40px 24px;">
      <h1 style="margin:0 0 16px;font-size:20px;font-weight:600;">Your sign-in email changed</h1>
      ${lines.map((line) => `<p style="margin:0 0 12px;font-size:14px;line-height:1.6;color:#a1a1aa;">${escapeHtml(line)}</p>`).join(``)}
    </div>
  </body>
</html>`,
    text: lines.join(`\n\n`),
  })
}

export async function sendPasswordResetEmail(args: {
  to: string
  url: string
}): Promise<EmailSendResult> {
  return await sendEmail({
    to: args.to,
    subject: `Reset your Exponential password`,
    html: actionEmailHtml({
      heading: `Reset your password`,
      body: `Someone requested a password reset for this email address. If that was you, set a new password below. The link expires in one hour. If not, you can safely ignore this email.`,
      actionLabel: `Set a new password`,
      actionUrl: args.url,
    }),
    text: `Reset your Exponential password: ${args.url}\n\nIf you didn't request this, ignore this email.`,
  })
}

/** After a password reset, to an account that passkeys or linked logins can
 *  still sign in to. */
export async function sendPasswordChangedEmail(args: { to: string; ways: string[]; url: string }): Promise<EmailSendResult> {
  const signedOut = `All devices, API keys and connected apps were signed out. These can still sign in to your account:`
  const remove = `Remove any you don't recognise. That also signs out everything that was signed in with it.`
  const note = `If you didn't reset your password, someone else may have access to your mailbox. Secure your email account first.`
  return await sendEmail({
    to: args.to,
    subject: `Your Exponential password was changed`,
    html: actionEmailHtml({
      heading: `Your password was changed`,
      body: signedOut,
      list: { items: args.ways, after: remove },
      actionLabel: `Review sign-in methods`,
      actionUrl: args.url,
      note,
    }),
    text: `Your password was changed\n\n${signedOut}\n\n${args.ways.map((way) => `- ${way}`).join(`\n`)}\n\n${remove}\n\nReview sign-in methods: ${args.url}\n\n${note}`,
  })
}

// Team invite (EXP-188 invite-by-email): an owner entered the recipient's
// address, so the server delivers the join link directly. The URL embeds the
// single-use bearer token — never log it. The caller builds the URL
// (appBaseUrl() + /invite/{token}); team/inviter names are user content
// and are escaped by the template.
export async function sendTeamInviteEmail(args: {
  to: string
  teamName: string
  inviterName: string
  inviteUrl: string
}): Promise<EmailSendResult> {
  return await sendEmail({
    to: args.to,
    subject: `${args.inviterName} invited you to ${args.teamName} on Exponential`,
    html: actionEmailHtml({
      heading: `Join ${args.teamName}`,
      body: `${args.inviterName} invited you to the ${args.teamName} team on Exponential. Accept below. The link expires in 7 days and can be used once.`,
      actionLabel: `Accept invite`,
      actionUrl: args.inviteUrl,
    }),
    text: `${args.inviterName} invited you to ${args.teamName} on Exponential.\n\nAccept the invite: ${args.inviteUrl}\n\nThe link expires in 7 days and can be used once.`,
  })
}

export async function sendVerificationEmail(args: {
  to: string
  url: string
}): Promise<EmailSendResult> {
  return await sendEmail({
    to: args.to,
    subject: `Verify your email for Exponential`,
    html: actionEmailHtml({
      heading: `Verify your email`,
      body: `Confirm this email address to finish setting up your Exponential account. If you didn't create an account, ignore this email.`,
      actionLabel: `Verify email`,
      actionUrl: args.url,
    }),
    text: `Verify your email for Exponential: ${args.url}\n\nIf you didn't create an account, ignore this email.`,
  })
}

// One bundled item of the push-first digest email. `url` deep-links to the
// item's issue (null for notifications without one).
export interface DigestEmailItem {
  title: string
  body: string | null
  url: string | null
}

// The email leg of the push-first notification pipeline (item q): push fires
// immediately on create; anything still unread ~1h later lands here — ONE
// email per user bundling every pending notification, with per-item deep
// links and a one-click unsubscribe (RFC 8058 headers).
export async function sendNotificationDigestEmail(args: {
  to: string
  items: DigestEmailItem[]
  appUrl: string
  unsubscribeUrl: string
}): Promise<EmailSendResult> {
  const count = args.items.length
  const subject =
    count === 1
      ? `1 unread notification in Exponential`
      : `${count} unread notifications in Exponential`

  const itemsHtml = args.items
    .map((item) => {
      const title = escapeHtml(item.title)
      const titleHtml = item.url
        ? `<a href="${item.url}" style="color:#18181b;font-weight:600;text-decoration:none;">${title}</a>`
        : `<span style="font-weight:600;">${title}</span>`
      const bodyHtml = item.body
        ? `<div style="margin-top:2px;font-size:13px;line-height:1.5;color:#71717a;">${escapeHtml(item.body)}</div>`
        : ``
      return `<div style="padding:12px 0;border-bottom:1px solid #f4f4f5;font-size:14px;line-height:1.5;">${titleHtml}${bodyHtml}</div>`
    })
    .join(``)

  const html = `<!doctype html>
<html>
  <body style="margin:0;padding:32px 16px;background:#fafafa;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;color:#18181b;">
    <div style="max-width:480px;margin:0 auto;background:#ffffff;border:1px solid #e4e4e7;border-radius:12px;padding:32px;">
      <h1 style="margin:0 0 4px;font-size:18px;">${escapeHtml(subject)}</h1>
      <p style="margin:0 0 8px;font-size:13px;line-height:1.6;color:#71717a;">A catch-up on what you haven't seen yet.</p>
      ${itemsHtml}
      <a href="${args.appUrl}"
         style="display:inline-block;margin-top:20px;background:#18181b;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:10px 20px;border-radius:8px;">
        Open Exponential
      </a>
      <p style="margin:16px 0 0;font-size:12px;line-height:1.6;color:#a1a1aa;">
        You receive these emails because notifications are enabled for your account.
        <a href="${args.unsubscribeUrl}" style="color:#71717a;">Unsubscribe from email notifications</a>
      </p>
    </div>
  </body>
</html>`

  const textItems = args.items
    .map((item) => `- ${item.title}${item.url ? ` (${item.url})` : ``}`)
    .join(`\n`)

  return await sendEmail({
    to: args.to,
    subject,
    html,
    text: `${subject}\n\n${textItems}\n\nOpen Exponential: ${args.appUrl}\n\nUnsubscribe from email notifications: ${args.unsubscribeUrl}`,
    headers: {
      "List-Unsubscribe": `<${args.unsubscribeUrl}>`,
      "List-Unsubscribe-Post": `List-Unsubscribe=One-Click`,
    },
  })
}

// SLOP-4: a member answered the reporter of a widget-filed issue (a comment
// with audience `reporter`). Carries the reply text + the magic conversation
// link — the reporter reads and answers in the browser (no inbound email
// parsing). The URL embeds the raw token, so it must never be logged or
// persisted; reply text is escaped (it interpolates into HTML) and rendered
// with preserved line breaks.
export async function sendReporterReplyEmail(args: {
  to: string
  teamName: string
  replyText: string
  conversationUrl: string
}): Promise<EmailSendResult> {
  const subject = `${args.teamName} replied to your report`
  const replyHtml = escapeHtml(args.replyText).replace(/\n/g, `<br/>`)
  return await sendEmail({
    to: args.to,
    subject,
    html: `<!doctype html>
<html>
  <body style="margin:0;padding:32px 16px;background:#fafafa;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;color:#18181b;">
    <div style="max-width:480px;margin:0 auto;background:#ffffff;border:1px solid #e4e4e7;border-radius:12px;padding:32px;">
      <h1 style="margin:0 0 12px;font-size:18px;">${escapeHtml(subject)}</h1>
      <div style="margin:0 0 24px;padding:16px;background:#fafafa;border:1px solid #e4e4e7;border-radius:8px;font-size:14px;line-height:1.6;color:#3f3f46;">${replyHtml}</div>
      <a href="${args.conversationUrl}"
         style="display:inline-block;background:#18181b;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:10px 20px;border-radius:8px;">
        View conversation
      </a>
      <p style="margin:24px 0 0;font-size:12px;line-height:1.6;color:#a1a1aa;">
        Reply from the conversation page. This link is personal to you, so don't share it.
      </p>
    </div>
  </body>
</html>`,
    text: `${subject}\n\n${args.replyText}\n\nView and reply: ${args.conversationUrl}\n\nThis link is personal to you, so don't share it.`,
  })
}

// SLOP-4: the reporter's confirmation for a widget report filed with an
// email — the FIRST carrier of the magic conversation link, the same stable
// link every later reply email repeats.
export async function sendReporterConfirmationEmail(args: {
  to: string
  teamName: string
  issueTitle: string
  conversationUrl: string
}): Promise<EmailSendResult> {
  const subject = `${args.teamName}: we got your report`
  // The title is the escaped GFM the issue stores; mail wants the plain words.
  const intro = `Thanks for your report "${unescapeReporterText(args.issueTitle)}". We'll get back to you as soon as we can. Follow the conversation and reply from the link below.`
  return await sendEmail({
    to: args.to,
    subject,
    html: `<!doctype html>
<html>
  <body style="margin:0;padding:32px 16px;background:#fafafa;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;color:#18181b;">
    <div style="max-width:480px;margin:0 auto;background:#ffffff;border:1px solid #e4e4e7;border-radius:12px;padding:32px;">
      <h1 style="margin:0 0 12px;font-size:18px;">${escapeHtml(subject)}</h1>
      <p style="margin:0 0 24px;font-size:14px;line-height:1.6;color:#3f3f46;">${escapeHtml(intro)}</p>
      <a href="${args.conversationUrl}"
         style="display:inline-block;background:#18181b;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600;padding:10px 20px;border-radius:8px;">
        Open the conversation
      </a>
      <p style="margin:24px 0 0;font-size:12px;line-height:1.6;color:#a1a1aa;">
        This link is personal to you, so don't share it.
      </p>
    </div>
  </body>
</html>`,
    text: `${subject}\n\n${intro}\n\nOpen the conversation: ${args.conversationUrl}\n\nThis link is personal to you, so don't share it.`,
  })
}

// Resolution notice for an external widget reporter. CLEAN
// reporter-facing copy only — no assignee names, no page/UA metadata, none of
// the internal buildWidgetDescription block, no team context, no links
// into the app (reporters have no account).
export async function sendReporterResolutionEmail(args: {
  to: string
  issueTitle: string
}): Promise<EmailSendResult> {
  const heading = `Your report has been resolved`
  // The title (reporter-written, stored as escaped GFM) stays in the body
  // only: a fixed subject keeps the most visible line out of their hands.
  const body = `Your report "${unescapeReporterText(args.issueTitle)}" has been resolved. Thanks for the feedback!`
  return await sendEmail({
    to: args.to,
    subject: heading,
    html: `<!doctype html>
<html>
  <body style="margin:0;padding:32px 16px;background:#fafafa;font-family:-apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif;color:#18181b;">
    <div style="max-width:480px;margin:0 auto;background:#ffffff;border:1px solid #e4e4e7;border-radius:12px;padding:32px;">
      <h1 style="margin:0 0 12px;font-size:18px;">${escapeHtml(heading)}</h1>
      <p style="margin:0;font-size:14px;line-height:1.6;color:#3f3f46;">${escapeHtml(body)}</p>
    </div>
  </body>
</html>`,
    text: body,
  })
}
