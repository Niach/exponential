import { conceptIcon } from "@exp/ui"

// The Drafts pile is a ROOT entry of the navigation ×4: the sidebar and the
// IDE rail (`sidebar.rs`) list it below
// Devices while any draft exists (EXP-878). NEW-2: there is no Actions entry
// any more (prompts live in the composer's `/` menu and Settings → Prompts).

export const DRAFTS_LABEL = `Drafts`

export const NavDraftsIcon = conceptIcon(`nav-drafts`)
/** #EXP-2172: THE CI page's row (sidebar-tree.json root `ci`). */
export const NavCiIcon = conceptIcon(`nav-ci`)
