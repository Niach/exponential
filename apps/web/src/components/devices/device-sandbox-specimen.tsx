import { useState } from "react"
import { sandboxBadge } from "@exp/domain-contract/device-sandbox"
import deviceSandboxFixture from "@exp/domain-contract/fixtures/device-sandbox.json" with { type: "json" }
import { GlassGroup } from "@exp/ui"
import { DeviceSandboxGroup, SandboxBadge, SandboxSessionChip } from "@/components/devices/device-sandbox"

// #EXP-2231: the sandbox specimen board (its own module: it reads the
// fixture's case names, the sandbox UI only the runtime slice, #EXP-2422).

const SPECIMEN_HOSTS = [`registry.lan:5000`, `192.168.1.20:5432`]
const badgeOf = (shared: boolean, sandbox: boolean, available: boolean) => sandboxBadge({ shared, sandbox, available })

/** DEV-ONLY `?dev=device-sandbox` (the view catalog's `device-sandbox`): the
 *  fixture's states side by side. Live, the group sits under Sharing in a
 *  server's Device settings; the badge on the Devices page cards and the
 *  device pickers; the chip in the session header. Captions = the
 *  fixture's case names. */
export function DeviceSandboxSpecimen() {
  const [checked, setChecked] = useState(true)
  const [hosts, setHosts] = useState<string[]>(SPECIMEN_HOSTS)
  const cases = deviceSandboxFixture.badgeCases
  const caption = (text: string) => <p className="px-1 pb-1 text-xs text-muted-foreground">{text}</p>
  return (
    <div data-testid="device-sandbox-specimen" className="mx-auto grid max-w-5xl grid-cols-1 gap-6 md:grid-cols-2">
      <div className="flex min-w-0 flex-col gap-2">
        {caption(cases[1]!.name)}
        <DeviceSandboxGroup
          checked={checked}
          owner
          badge={badgeOf(true, checked, true)}
          hosts={hosts}
          onToggle={setChecked}
          onHosts={setHosts}
        />
        {caption(deviceSandboxFixture.hostCases.find((c) => !c.expected)?.name ?? ``)}
        <DeviceSandboxGroup checked owner badge={badgeOf(true, true, true)} hosts={[]} hostsRefused onToggle={() => {}} onHosts={() => {}} />
        {caption(cases[3]!.name)}
        <DeviceSandboxGroup checked owner badge={badgeOf(true, true, false)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
      </div>
      <div className="flex min-w-0 flex-col gap-2">
        {caption(cases[2]!.name)}
        <DeviceSandboxGroup checked={false} owner badge={badgeOf(true, false, true)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
        {caption(deviceSandboxFixture.toggleCases.find((c) => c.caller === `teamOwner` && c.expected)?.name ?? ``)}
        <DeviceSandboxGroup checked={false} owner={false} teamOwner badge={badgeOf(true, false, true)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
        {caption(deviceSandboxFixture.toggleCases.find((c) => c.caller === `member`)?.name ?? ``)}
        <DeviceSandboxGroup checked owner={false} badge={badgeOf(true, true, true)} hosts={[]} onToggle={() => {}} onHosts={() => {}} />
        {caption(cases.map((c) => c.name).slice(1, 4).join(` · `))}
        <GlassGroup>
          <div className="flex flex-wrap items-center gap-2 px-4 py-3">
            {cases.slice(1, 4).map((c) => (
              <SandboxBadge key={c.name} badge={badgeOf(c.shared, c.sandbox, c.available)} />
            ))}
          </div>
        </GlassGroup>
        {caption(deviceSandboxFixture.sandboxedCases[0]!.name)}
        <GlassGroup>
          <div className="flex min-w-0 items-center gap-2 px-4 py-3">
            <span className="min-w-0 truncate text-lg font-semibold tracking-tight">Sort today's widget reports</span>
            <SandboxSessionChip device="Acme build server" />
          </div>
        </GlassGroup>
      </div>
    </div>
  )
}
