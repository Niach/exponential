/* The two ways to run Exponential, both free: the cloud (limits mirror
   apps/web/src/lib/billing.ts PLAN_LIMITS) and self-hosted. */
import { LINKS } from "./links.ts"

export interface Plan {
  id: `cloud` | `selfhost`
  name: string
  amount: string
  cadence: string
  highlight?: boolean
  features: string[]
  /** A technical limitation, drawn with a warning glyph. */
  caveat?: string
  cta: { label: string; href: string }
}

export const EVERY_PLAN_INCLUDES = `Both include unlimited boards, repos and coding sessions, all native apps, real-time sync, and email & remote steer.`

export const PLANS: Plan[] = [
  {
    id: `cloud`,
    name: `Cloud`,
    amount: `Free`,
    cadence: `hosted by us`,
    highlight: true,
    features: [`Unlimited members`, `500 MB storage per team`, `Unlimited feedback widgets`, `25,000 app records per team`, `Mobile push notifications`],
    cta: { label: `Sign up free`, href: LINKS.app.login },
  },
  {
    id: `selfhost`,
    name: `Self-hosted`,
    amount: `Free`,
    cadence: `your hardware`,
    features: [`Unlimited members`, `No limits`, `Unlimited storage`, `One docker compose`, `Open source (Apache-2.0)`],
    caveat: `No mobile push`,
    cta: { label: `Self-host`, href: `/docs/get-started/self-host/` },
  },
]
