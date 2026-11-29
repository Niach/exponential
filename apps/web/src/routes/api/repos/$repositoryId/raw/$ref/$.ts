import { createFileRoute } from "@tanstack/react-router"
import { serveRaw } from "@/lib/ecode/code-raw"

// #EXP-2225: a file's raw bytes / Download (lib/ecode/code-raw.ts).
export const Route = createFileRoute(`/api/repos/$repositoryId/raw/$ref/$`)({
  server: {
    handlers: {
      GET: ({ request }) => serveRaw(request),
    },
  },
})
