import type { ReactNode } from "react"
import { useRouter } from "@tanstack/react-router"
import { SIDEBAR_DESIGN_SYSTEM_GLYPH } from "@exp/domain-contract/sidebar-tree"
import type { IconConcept } from "@exp/icons"
import { MobileDetailHeader, conceptIcon, useIsMobile } from "@exp/ui"
import { PushedTitle } from "@/components/team/mobile-page-header"
import { PageHeading, pageFrameClass } from "@/components/page-frame"

export const DesignSystemIcon = conceptIcon(SIDEBAR_DESIGN_SYSTEM_GLYPH as IconConcept)

/** #EXP-3001: the frame of the design system pages, the repository page's
 *  ("one look", #EXP-2169): phones = the pushed header (back + the title),
 *  wide = the entity heading (the glyph + the title). `trailing` sits in
 *  whichever of the two shows. */
export function DesignSystemFrame({
  title,
  trailing,
  onBackFallback,
  testId,
  children,
}: {
  title: string
  trailing?: ReactNode
  /** Where Back goes without a history entry. */
  onBackFallback: () => void
  testId: string
  children: ReactNode
}) {
  const phone = useIsMobile()
  const router = useRouter()
  const back = () => (router.history.canGoBack() ? router.history.back() : onBackFallback())
  return (
    <div className="h-full overflow-y-auto max-md:h-dvh" data-testid={testId}>
      {phone && (
        <div className="sticky top-0 z-20 pt-[env(safe-area-inset-top)]">
          <MobileDetailHeader title={<PushedTitle glyph={<DesignSystemIcon className="size-5 text-muted-foreground" />}>{title}</PushedTitle>} onBack={back} menu={trailing} />
        </div>
      )}
      <div className={pageFrameClass()}>
        {!phone && <PageHeading icon={DesignSystemIcon} title={title} trailing={trailing} />}
        {children}
      </div>
    </div>
  )
}
