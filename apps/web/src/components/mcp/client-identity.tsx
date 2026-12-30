import { cn, ListRow } from "@exp/ui"

export interface ConsentClient {
  /** The app's own word for itself. */
  name: string
  /** The host that serves its metadata document: proven. Null = it isn't. */
  host: string | null
  /** Where the answer goes (lib/auth/callback-place.ts). */
  answersTo: string
}

/** Who asks, on both consent pages: the name it gives itself, the address it
 *  proved (or that it proved none), and where the answer goes. */
export function ClientIdentity({ client, className }: { client: ConsentClient; className?: string }) {
  return (
    <ListRow className={cn(`rounded-md border`, className)} data-testid="consent-client">
      <div data-part="body" className="min-w-0 flex-1">
        <p data-part="title" className="truncate text-sm font-medium">{client.name}</p>
        <p data-part="subtitle" className="text-xs break-words text-muted-foreground">Sends you back to {client.answersTo}</p>
      </div>
      <span data-part="value" className="max-w-1/2 shrink-0 text-right text-xs break-all text-muted-foreground">{client.host ?? `Not verified`}</span>
    </ListRow>
  )
}
