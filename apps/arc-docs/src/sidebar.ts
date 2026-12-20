/* The ARC docs' sidebar: exponential.at's tree (Get started, Using, Build,
   SDK). Links are relative to the site's base (/docs); the SDK group is the
   kit's, the same as exponential.at's. */
import { LIBRARIES_GROUP, underDocsBase } from "@exp/docs-kit/sidebar/sdk.ts"

export const SIDEBAR = [
  {
    label: `Get started`,
    items: [
      { label: `Overview`, link: `/` },
      { label: `Set up your ARC`, link: `/get-started/` },
      { label: `Connect an agent`, link: `/get-started/agent/` },
    ],
  },
  {
    label: `Using ARC`,
    items: [
      { label: `Talking`, link: `/using/talking/` },
      { label: `Answering questions`, link: `/using/asks/` },
      { label: `The phone app`, link: `/using/phone-app/` },
    ],
  },
  {
    label: `Build apps`,
    items: [
      { label: `What an ARC app is`, link: `/build/` },
      { label: `Ask your agent for one`, link: `/build/ask-your-agent/` },
      { label: `Screens`, link: `/build/screens/` },
      { label: `Taps and keys`, link: `/build/input/` },
      { label: `Example: focus time`, link: `/build/example/` },
      { label: `Try a screen`, link: `/build/try/` },
      { label: `Drawing reference`, link: `/build/reference/` },
    ],
  },
  { ...underDocsBase(LIBRARIES_GROUP), collapsed: true },
]
