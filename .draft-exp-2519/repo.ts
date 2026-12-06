import { repoCiSectionTree } from "@/lib/repo-ci-view"
const t = repoCiSectionTree({ phone: false, provider: `github`, manager: true, busy: false,
  pipelines: [{ name: `test`, runId: `r1`, state: `success` }, { name: `lint`, runId: `r2`, state: `failure` }],
  suggestions: [`test`, `lint`], secrets: [{ name: `NPM_TOKEN`, updatedAt: new Date(Date.now() - 3 * 864e5).toISOString() } as any],
  config: { githubStatuses: true, actionsRunners: false, pullRequestSecrets: false } })
console.log(JSON.stringify({ tree: { id: `root`, component: `Stack`, props: { direction: `vertical`, align: `stretch` }, style: { padding: 16 }, children: [t] }, data: { } }))
