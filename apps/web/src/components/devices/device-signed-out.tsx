// #EXP-2873 (devices-list.json `signedOut`): the alert that leads the page of
// the viewer's own device while its sign-in is ended.
import type { ReactNode } from "react"
import { Alert, AlertDescription, AlertTitle, conceptIcon } from "@exp/ui"
import { deviceSignedOutAlert } from "@exp/domain-contract/devices-list"
import { CopyIconButton } from "@/components/device-setup"

const WarningIcon = conceptIcon(`ui-warning`)

export function DeviceSignedOutAlert({ kind, origin = window.location.origin, action }: { kind: string; origin?: string; action?: ReactNode }) {
  const alert = deviceSignedOutAlert(kind, origin)
  return (
    <Alert data-testid="device-signed-out-alert" className="border-yellow-400/60 [&>svg]:text-yellow-400">
      <WarningIcon />
      <AlertTitle>{alert.title}</AlertTitle>
      <AlertDescription>
        {alert.body}
        {alert.command && (
          <div className="relative flex min-h-11 w-full items-center">
            <pre className="py-1.5 pr-10 text-left text-xs break-words whitespace-pre-wrap text-foreground">{alert.command}</pre>
            <CopyIconButton text={alert.command} />
          </div>
        )}
        {action && <div className="pt-1">{action}</div>}
      </AlertDescription>
    </Alert>
  )
}
