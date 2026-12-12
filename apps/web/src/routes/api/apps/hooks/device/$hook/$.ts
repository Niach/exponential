import { createFileRoute } from "@tanstack/react-router"
import { errorToResponse } from "@/lib/http-errors"
import { handleDeviceHookDelivery } from "@/lib/apps/device-hooks"

// #VAPP-325 (ports.json `inbound.relay`): a public webhook for a member's
// desktop, `<device>.<token>/<path...>`, relayed by id (lib/apps/device-hooks.ts).
// The static `device` segment outranks the app hooks' `$appId/$name`.
export const Route = createFileRoute(`/api/apps/hooks/device/$hook/$`)({
  server: {
    handlers: {
      POST: async ({ request, params }) => {
        try {
          return await handleDeviceHookDelivery(request, params.hook, params._splat ?? ``)
        } catch (error) {
          return errorToResponse(error, request)
        }
      },
    },
  },
})
