import { createFileRoute } from "@tanstack/react-router"

// #EXP-2549: the page lives in the settings dialog (components/settings-dialog);
// the URL stays so every link opens the dialog on it (the layout's beforeLoad).
export const Route = createFileRoute(`/t/$teamSlug/settings/design-systems/$designSystemId`)({})
