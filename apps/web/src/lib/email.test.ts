// Transport-level tests for the single email sender. The transports are
// mocked (the SESv2 SDK module for Amazon SES); the graceful no-op contract is
// exercised with no transport configured — nothing here needs a network or an
// SMTP server.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

const { sesSendMock, suppressionRows } = vi.hoisted(() => ({
  sesSendMock: vi.fn(),
  // Rows the mocked email_bounces lookup serves — empty = not suppressed.
  suppressionRows: [] as Array<{
    kind: string
    bounceType: string | null
    suppressedAt?: Date | null
  }>,
}))

// sendEmail's send-time suppression check reads email_bounces through the
// shared db — serve it from the in-memory row list, no Postgres.
vi.mock(`@/db/connection`, () => {
  function chain(): Promise<unknown[]> & Record<string, () => unknown> {
    const p = Promise.resolve([...suppressionRows]) as Promise<unknown[]> &
      Record<string, () => unknown>
    for (const m of [`from`, `where`, `limit`]) {
      p[m] = () => p
    }
    return p
  }
  return { db: { select: () => chain() } }
})

vi.mock(`@aws-sdk/client-sesv2`, () => {
  class SESv2Client {
    send = sesSendMock
  }
  class SendEmailCommand {
    input: unknown
    constructor(input: unknown) {
      this.input = input
    }
  }
  class PutSuppressedDestinationCommand {
    input: unknown
    constructor(input: unknown) {
      this.input = input
    }
  }
  return { SESv2Client, SendEmailCommand, PutSuppressedDestinationCommand }
})

// The mocked SendEmailCommand's captured input.
type SesInput = {
  FromEmailAddress: string
  Destination: { ToAddresses: string[] }
  ReplyToAddresses?: string[]
  Content: {
    Simple: {
      Subject: { Data: string }
      Body: { Html: { Data: string }; Text: { Data: string } }
      Headers?: Array<{ Name: string; Value: string }>
    }
  }
}

function sesCallInput(call = 0): SesInput {
  const command = sesSendMock.mock.calls[call]?.[0] as { input: SesInput }
  return command.input
}

async function importEmail(env: Record<string, string>) {
  vi.resetModules()
  vi.stubEnv(`AWS_SES_REGION`, ``)
  vi.stubEnv(`SMTP_HOST`, ``)
  for (const [key, value] of Object.entries(env)) {
    vi.stubEnv(key, value)
  }
  return await import(`@/lib/email`)
}

// emailEnabled lives in its own client-safe module (lib/email-enabled.ts) —
// lib/email.ts is server-only (static db import for suppression).
async function importEmailEnabled(env: Record<string, string>) {
  vi.resetModules()
  vi.stubEnv(`AWS_SES_REGION`, ``)
  vi.stubEnv(`SMTP_HOST`, ``)
  for (const [key, value] of Object.entries(env)) {
    vi.stubEnv(key, value)
  }
  return await import(`@/lib/email-enabled`)
}

beforeEach(() => {
  sesSendMock.mockReset()
  sesSendMock.mockResolvedValue({ MessageId: `msg_1` })
  suppressionRows.length = 0
})

afterEach(() => {
  vi.unstubAllEnvs()
})

describe(`emailEnabled`, () => {
  it(`is false with neither AWS_SES_REGION nor SMTP_HOST`, async () => {
    const email = await importEmailEnabled({})
    expect(email.emailEnabled).toBe(false)
  })

  it(`is true with AWS_SES_REGION`, async () => {
    const email = await importEmailEnabled({ AWS_SES_REGION: `eu-central-1` })
    expect(email.emailEnabled).toBe(true)
  })

  it(`is true with SMTP_HOST (self-host)`, async () => {
    const email = await importEmailEnabled({ SMTP_HOST: `mail.example.com` })
    expect(email.emailEnabled).toBe(true)
  })
})

describe(`sendEmail with no transport`, () => {
  it(`is a logged no-op that never throws`, async () => {
    const email = await importEmail({})
    const stderrSpy = vi
      .spyOn(process.stderr, `write`)
      .mockImplementation(() => true)

    const result = await email.sendEmail({
      to: `user@example.com`,
      subject: `Hello`,
      html: `<p>hi</p>`,
      text: `hi`,
    })

    expect(result).toEqual({
      delivered: false,
      provider: null,
      messageId: null,
      subject: `Hello`,
    })
    expect(stderrSpy).toHaveBeenCalled()
    expect(sesSendMock).not.toHaveBeenCalled()
    stderrSpy.mockRestore()
  })

  it(`digest + reporter emails degrade the same way (self-host §6.6)`, async () => {
    const email = await importEmail({})
    const stderrSpy = vi
      .spyOn(process.stderr, `write`)
      .mockImplementation(() => true)

    await expect(
      email.sendNotificationDigestEmail({
        to: `user@example.com`,
        items: [{ title: `t`, body: `b`, url: null }],
        appUrl: `https://app.example.com`,
        unsubscribeUrl: `https://app.example.com/api/email/unsubscribe?token=t`,
      })
    ).resolves.toMatchObject({ delivered: false })

    await expect(
      email.sendReporterResolutionEmail({
        to: `reporter@example.com`,
        issueTitle: `Broken button`,
      })
    ).resolves.toMatchObject({ delivered: false })

    stderrSpy.mockRestore()
  })
})

describe(`sendEmail over the SES transport (mocked)`, () => {
  it(`maps replyTo to top-level ReplyToAddresses, never a custom header (SES rejects Reply-To there)`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })

    await email.sendEmail({
      to: `dennis@example.com`,
      subject: `Contact form`,
      html: `<p>hi</p>`,
      text: `hi`,
      replyTo: `visitor@example.com`,
    })

    const input = sesCallInput()
    expect(input.ReplyToAddresses).toEqual([`visitor@example.com`])
    expect(input.Content.Simple.Headers ?? []).not.toContainEqual(
      expect.objectContaining({ Name: `Reply-To` })
    )
  })

  it(`falls back to the monitored EMAIL_REPLY_TO default when no per-send replyTo`, async () => {
    const email = await importEmail({
      AWS_SES_REGION: `eu-central-1`,
      EMAIL_REPLY_TO: `support@example.com`,
    })

    await email.sendEmail({
      to: `user@example.com`,
      subject: `Hello`,
      html: `<p>hi</p>`,
      text: `hi`,
    })

    expect(sesCallInput().ReplyToAddresses).toEqual([`support@example.com`])
  })
})

describe(`sendEmailChangedNoticeEmail (the OLD address hears of the change)`, () => {
  it(`mails the old address a plain notice naming the new one`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1`, EMAIL_REPLY_TO: `support@example.com` })
    const result = await email.sendEmailChangedNoticeEmail({
      to: `old@example.com`,
      newEmail: `new@example.com`,
    })
    expect(result.delivered).toBe(true)
    const input = sesCallInput()
    expect(input.Destination.ToAddresses).toEqual([`old@example.com`])
    expect(input.Content.Simple.Subject.Data).toBe(`Your sign-in email changed`)
    expect(input.Content.Simple.Body.Text.Data).toBe(
      `You now sign in to Exponential with new@example.com. All other devices were signed out.\n\nIf this wasn't you, contact support@example.com.`
    )
    expect(input.Content.Simple.Body.Html.Data).toContain(`new@example.com`)
    // No link: a session leak cannot turn the notice into a phishing hook.
    expect(input.Content.Simple.Body.Html.Data).not.toContain(`href=`)
  })

  it.each([
    [{ CLOUD_INSTANCE: `true` }, `contact support@exponential.at.`],
    [{}, `contact the person who runs your server.`],
  ])(`names whom to ask without a reply address: %j`, async (env, whom) => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1`, ...env })
    await email.sendEmailChangedNoticeEmail({ to: `old@example.com`, newEmail: `new@example.com` })
    expect(sesCallInput().Content.Simple.Body.Text.Data).toContain(whom)
  })

  it(`is a no-op without a transport`, async () => {
    const email = await importEmail({})
    const stderrSpy = vi.spyOn(process.stderr, `write`).mockImplementation(() => true)
    await expect(
      email.sendEmailChangedNoticeEmail({ to: `old@example.com`, newEmail: `new@example.com` })
    ).resolves.toMatchObject({ delivered: false })
    expect(sesSendMock).not.toHaveBeenCalled()
    stderrSpy.mockRestore()
  })
})

describe(`send-time suppression (bounce/complaint on record)`, () => {
  it(`refuses to send to a complained address and never reaches the transport`, async () => {
    suppressionRows.push({ kind: `complaint`, bounceType: null })
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })
    const stderrSpy = vi
      .spyOn(process.stderr, `write`)
      .mockImplementation(() => true)

    const result = await email.sendEmail({
      to: `complainer@example.com`,
      subject: `Hello`,
      html: `<p>hi</p>`,
      text: `hi`,
    })

    expect(result).toEqual({
      delivered: false,
      provider: null,
      messageId: null,
      subject: `Hello`,
      suppressed: true,
    })
    expect(sesSendMock).not.toHaveBeenCalled()
    expect(email.deliveryStatus(result)).toBe(`suppressed`)
    stderrSpy.mockRestore()
  })

  it(`refuses a Permanent bounce but lets a Transient one through`, async () => {
    suppressionRows.push({ kind: `bounce`, bounceType: `Permanent` })
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })
    const stderrSpy = vi
      .spyOn(process.stderr, `write`)
      .mockImplementation(() => true)

    const hard = await email.sendEmail({
      to: `gone@example.com`,
      subject: `Hello`,
      html: `<p>hi</p>`,
      text: `hi`,
    })
    expect(hard.suppressed).toBe(true)

    suppressionRows.length = 0
    suppressionRows.push({ kind: `bounce`, bounceType: `Transient` })
    const soft = await email.sendEmail({
      to: `full-mailbox@example.com`,
      subject: `Hello`,
      html: `<p>hi</p>`,
      text: `hi`,
    })
    expect(soft.delivered).toBe(true)
    stderrSpy.mockRestore()
  })

  it(`stays suppressed on a stamped suppressedAt even if a late Transient event downgraded the classification (REV-43)`, async () => {
    // The SES-cloud belt-and-braces layer: the address is on the SES
    // account-level list (suppressed_at set), so whatever the last feedback
    // event wrote into kind/bounce_type must not resurrect sends.
    suppressionRows.push({
      kind: `bounce`,
      bounceType: `Transient`,
      suppressedAt: new Date(`2026-08-01T00:00:00Z`),
    })
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })
    const stderrSpy = vi
      .spyOn(process.stderr, `write`)
      .mockImplementation(() => true)

    const result = await email.sendEmail({
      to: `hard-bounced@example.com`,
      subject: `Hello`,
      html: `<p>hi</p>`,
      text: `hi`,
    })

    expect(result.suppressed).toBe(true)
    expect(sesSendMock).not.toHaveBeenCalled()
    stderrSpy.mockRestore()
  })
})

describe(`sendNotificationDigestEmail over the SES transport (mocked)`, () => {
  it(`bundles the items with per-item deep links, unsubscribe footer, and one-click headers`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })

    const result = await email.sendNotificationDigestEmail({
      to: `user@example.com`,
      items: [
        {
          title: `Dana assigned you MET-12`,
          body: `Fix the login flow`,
          url: `https://app.example.com/t/metric/boards/web/issues/MET-12`,
        },
        {
          title: `Dana commented on MET-9`,
          body: null,
          url: `https://app.example.com/t/metric/boards/web/issues/MET-9`,
        },
      ],
      appUrl: `https://app.example.com`,
      unsubscribeUrl: `https://app.example.com/api/email/unsubscribe?token=tok-1`,
    })

    expect(result).toEqual({
      delivered: true,
      provider: `ses`,
      messageId: `msg_1`,
      subject: `2 unread notifications in Exponential`,
    })
    expect(sesSendMock).toHaveBeenCalledTimes(1)
    const input = sesCallInput()
    expect(input.Destination.ToAddresses).toEqual([`user@example.com`])
    expect(input.Content.Simple.Subject.Data).toBe(
      `2 unread notifications in Exponential`
    )
    expect(input.Content.Simple.Headers).toContainEqual({
      Name: `List-Unsubscribe`,
      Value: `<https://app.example.com/api/email/unsubscribe?token=tok-1>`,
    })
    expect(input.Content.Simple.Headers).toContainEqual({
      Name: `List-Unsubscribe-Post`,
      Value: `List-Unsubscribe=One-Click`,
    })
    const html = input.Content.Simple.Body.Html.Data
    expect(html).toContain(
      `https://app.example.com/t/metric/boards/web/issues/MET-12`
    )
    expect(html).toContain(
      `https://app.example.com/t/metric/boards/web/issues/MET-9`
    )
    expect(html).toContain(
      `https://app.example.com/api/email/unsubscribe?token=tok-1`
    )
    const text = input.Content.Simple.Body.Text.Data
    expect(text).toContain(`Dana assigned you MET-12`)
    expect(text).toContain(`Unsubscribe`)
  })

  it(`uses a singular subject for a single pending notification`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })

    await email.sendNotificationDigestEmail({
      to: `user@example.com`,
      items: [{ title: `t`, body: null, url: null }],
      appUrl: `https://app.example.com`,
      unsubscribeUrl: `https://app.example.com/u`,
    })

    expect(sesCallInput().Content.Simple.Subject.Data).toBe(
      `1 unread notification in Exponential`
    )
  })

  it(`escapes user content in the rendered html`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })

    await email.sendNotificationDigestEmail({
      to: `user@example.com`,
      items: [
        {
          title: `<script>alert(1)</script>`,
          body: `a & b <img>`,
          url: null,
        },
      ],
      appUrl: `https://app.example.com`,
      unsubscribeUrl: `https://app.example.com/u`,
    })

    const html = sesCallInput().Content.Simple.Body.Html.Data
    expect(html).not.toContain(`<script>`)
    expect(html).toContain(`&lt;script&gt;`)
    expect(html).toContain(`a &amp; b &lt;img&gt;`)
  })

  it(`mails the reporter's title as plain words, not escaped GFM`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })

    await email.sendReporterResolutionEmail({
      to: `reporter@example.com`,
      issueTitle: `Checkout on example\\.com fails \\#2`,
    })
    expect(sesCallInput().Content.Simple.Body.Text.Data).toContain(
      `"Checkout on example.com fails #2"`
    )
  })

  it(`keeps the attacker-typed title out of the confirmation subject`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })

    await email.sendReporterConfirmationEmail({
      to: `reporter@example.com`,
      teamName: `Acme`,
      issueTitle: `Win at evil\\.example`,
      conversationUrl: `https://app.example.com/support/t`,
    })
    const input = sesCallInput()
    expect(input.Content.Simple.Subject.Data).toBe(`Acme: we got your report`)
    expect(input.Content.Simple.Body.Text.Data).toContain(`"Win at evil.example"`)
  })

  it(`keeps the reporter resolution email clean (no app links, no metadata)`, async () => {
    const email = await importEmail({ AWS_SES_REGION: `eu-central-1` })

    await email.sendReporterResolutionEmail({
      to: `reporter@example.com`,
      issueTitle: `Broken button`,
    })

    const input = sesCallInput()
    expect(input.Content.Simple.Subject.Data).toBe(
      `Your report has been resolved`
    )
    expect(input.Content.Simple.Body.Text.Data).toContain(`has been resolved`)
    // Clean template: no deep links into the team, no unsubscribe pref
    // link (reporters have no account), no metadata block.
    const html = input.Content.Simple.Body.Html.Data
    expect(html).not.toContain(`/t/`)
    expect(html).not.toContain(`/w/`)
    expect(html).not.toContain(`unsubscribe`)
    expect(html).not.toContain(`User agent`)
  })
})

describe(`sendPasswordChangedEmail`, () => {
  it(`says exactly the agreed text, with names escaped`, async () => {
    sesSendMock.mockResolvedValue({ MessageId: `m` })
    const { sendPasswordChangedEmail } = await importEmail({ AWS_SES_REGION: `eu-central-1` })
    sesSendMock.mockClear()
    await sendPasswordChangedEmail({
      to: `p@example.com`,
      ways: [`Passkey "<b>iPhone</b>", added 3 December 2026`, `Google, linked 12 May 2026`],
      url: `https://app.test/settings/account`,
    })
    const { Subject, Body } = sesCallInput().Content.Simple
    expect(Subject.Data).toBe(`Your Exponential password was changed`)
    expect(Body.Text.Data).toBe(
      [
        `Your password was changed`,
        `All devices, API keys and connected apps were signed out. These can still sign in to your account:`,
        `- Passkey "<b>iPhone</b>", added 3 December 2026\n- Google, linked 12 May 2026`,
        `Remove any you don't recognise. That also signs out everything that was signed in with it.`,
        `Review sign-in methods: https://app.test/settings/account`,
        `If you didn't reset your password, someone else may have access to your mailbox. Secure your email account first.`,
      ].join(`\n\n`)
    )
    expect(Body.Html.Data).not.toContain(`<b>iPhone`)
    expect(Body.Html.Data).toContain(`href="https://app.test/settings/account"`)
  })
})
