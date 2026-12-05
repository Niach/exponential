import { createFileRoute, Link, Outlet, redirect } from "@tanstack/react-router"
import type { LinkProps } from "@tanstack/react-router"
import type React from "react"
import { useEffect, useRef, useState } from "react"
import type { LucideIcon } from "lucide-react"
import {
  Button,
  Separator,
  SEGMENTED_ITEM,
  SEGMENTED_LIST,
  conceptIcon,
} from "@exp/ui"
import { isAdminUser } from "@/lib/auth/app-user"
import { getRuntimeConfig } from "@/lib/runtime-config"
import { cn } from "@/lib/utils"
import { pageTitle } from "@/lib/page-title"

const Activity = conceptIcon(`admin-performance`)
const ArrowLeft = conceptIcon(`ui-back`)
const LayoutDashboard = conceptIcon(`admin-overview`)
const MailWarning = conceptIcon(`admin-email`)
const Shield = conceptIcon(`nav-admin`)
const TrendingUp = conceptIcon(`admin-conversions`)
const Users = conceptIcon(`settings-members`)
const Building2 = conceptIcon(`settings-general`)
const Radio = conceptIcon(`admin-connections`)

export const Route = createFileRoute(`/_authenticated/admin`)({
  head: () => ({ meta: [{ title: pageTitle(`Admin`) }] }),
  ssr: false,
  beforeLoad: async ({ context }) => {
    if (!isAdminUser(context.user)) {
      throw redirect({ to: `/` })
    }
  },
  component: AdminLayout,
})

// Conversion tracking is cloud-only (EXP-362) — self-hosted admins never see
// the nav entry. One-shot module-cached fetch, same pattern as
// components/feedback-button.tsx.
let cachedIsCloud: boolean | undefined = undefined

function useIsCloud(): boolean {
  const [isCloud, setIsCloud] = useState<boolean>(cachedIsCloud ?? false)
  useEffect(() => {
    if (cachedIsCloud !== undefined) return
    void getRuntimeConfig()
      .then((config) => {
        cachedIsCloud = config.isCloud
        setIsCloud(config.isCloud)
      })
      .catch(() => {})
  }, [])
  return isCloud
}

function AdminNavLink({
  to,
  exact,
  icon: Icon,
  children,
}: {
  to: LinkProps[`to`]
  exact?: boolean
  icon: LucideIcon
  children: React.ReactNode
}) {
  return (
    <Link
      to={to}
      activeOptions={exact ? { exact: true } : undefined}
      className={SEGMENTED_ITEM}
      activeProps={{
        className: `border-glass-stroke-active bg-glass-active text-foreground`,
      }}
      inactiveProps={{
        className: `border-transparent text-muted-foreground hover:text-foreground`,
      }}
    >
      <Icon className="h-4 w-4" />
      {children}
    </Link>
  )
}

function AdminLayout() {
  const isCloud = useIsCloud()

  // EXP-698: the strip outgrows a phone, so the page you are ON can start
  // scrolled out of frame ("…Fee" for Feedback). Bring it into view once the
  // row settles — the Conversions entry appears when the cloud flag lands, so
  // this keys on that rather than plain mount. `nearest` on both axes leaves
  // an already-visible tab alone and never scrolls the page vertically.
  const navRef = useRef<HTMLElement | null>(null)
  useEffect(() => {
    navRef.current
      ?.querySelector(`[aria-current="page"]`)
      ?.scrollIntoView({ inline: `nearest`, block: `nearest` })
  }, [isCloud])

  return (
    <div className="min-h-screen flex flex-col">
      <header className="flex items-center gap-3 px-4 h-12">
        <Button asChild variant="ghost" size="sm" className="-ml-2 shrink-0">
          <Link to="/">
            <ArrowLeft className="h-4 w-4" />
            Back
          </Link>
        </Button>
        <Separator orientation="vertical" className="h-5 shrink-0" />
        <div className="flex shrink-0 items-center gap-2 text-sm font-medium">
          <Shield className="h-4 w-4" />
          <span className="hidden sm:inline">Admin</span>
        </div>
        {/* EXP-616: iOS capsule segmented control, borrowing the shared
            segmented-control classes (EXP-698) because these are route links,
            not stateful tabs. The entries outgrow narrow viewports — scroll
            the strip instead of clipping it (pills stay nowrap, so without
            this they vanish off-screen on mobile); the scrollbar itself is
            hidden so the capsule edge stays clean.
            EXP-698: `px-1` keeps the first and last pill off the capsule's
            rounded edge — flush against it they read as clipped. */}
        <nav
          ref={navRef}
          className={cn(
            SEGMENTED_LIST,
            `ml-4 min-w-0 gap-1 overflow-x-auto px-1 scrollbar-none`
          )}
        >
          <AdminNavLink to="/admin" exact icon={LayoutDashboard}>
            Overview
          </AdminNavLink>
          <AdminNavLink to="/admin/performance" icon={Activity}>
            Performance
          </AdminNavLink>
          <AdminNavLink to="/admin/connections" icon={Radio}>
            Connections
          </AdminNavLink>
          {isCloud && (
            <AdminNavLink to="/admin/conversions" icon={TrendingUp}>
              Conversions
            </AdminNavLink>
          )}
          <AdminNavLink to="/admin/users" icon={Users}>
            Users
          </AdminNavLink>
          <AdminNavLink to="/admin/teams" icon={Building2}>
            Teams
          </AdminNavLink>
          <AdminNavLink to="/admin/email" icon={MailWarning}>
            Email
          </AdminNavLink>
        </nav>
      </header>
      <main className="flex-1">
        <Outlet />
      </main>
    </div>
  )
}
