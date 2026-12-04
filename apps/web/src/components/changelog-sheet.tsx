import { format, parseISO } from "date-fns"
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  Separator,
  useIsMobile,
} from "@exp/ui"
import { ReadMarkdown } from "@/components/read-markdown"
import { CHANGELOG } from "@/lib/changelog"

// "What's new" (EXP-164): the detailed sheet of every release note, opened
// from the sidebar card, the user menu and phone Settings. Its own chunk
// (#EXP-2422): `components/whats-new.tsx` loads it on first open.
export function ChangelogSheet({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  // EXP-449: bottom sheet on mobile (a right drawer covers the whole phone
  // viewport anyway and fights the back gesture), side panel on desktop.
  const isMobile = useIsMobile()
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side={isMobile ? `bottom` : `right`}
        className={
          isMobile
            ? `gap-0 pb-[max(1rem,env(safe-area-inset-bottom))]`
            : `overflow-y-auto sm:max-w-xl`
        }
      >
        <SheetHeader>
          <SheetTitle>What&apos;s new</SheetTitle>
          <SheetDescription>
            Recent releases and improvements.
          </SheetDescription>
        </SheetHeader>
        {/* On mobile the sheet frame stays put and this list scrolls inside
            the shared 90dvh cap (EXP-687); on desktop the panel itself
            scrolls, so the wrapper is a plain block. Keyed on `isMobile`
            (768) like `side`, not on `max-sm:` (640), so the 640-767 band
            that still gets the bottom sheet can scroll it. */}
        <div
          className={
            isMobile
              ? `min-h-0 flex-1 space-y-6 overflow-y-auto px-4 pb-6`
              : `space-y-6 px-4 pb-6`
          }
        >
          {CHANGELOG.map((entry, index) => (
            <div key={entry.id}>
              {index > 0 && <Separator className="mb-6" />}
              <div className="mb-1 text-xs text-muted-foreground">
                {format(parseISO(entry.date), `MMMM d, yyyy`)}
              </div>
              <h3 className="mb-2 text-base font-semibold">{entry.title}</h3>
              <ReadMarkdown text={entry.body} surface="document" ariaLabel={entry.title} />
            </div>
          ))}
        </div>
      </SheetContent>
    </Sheet>
  )
}
