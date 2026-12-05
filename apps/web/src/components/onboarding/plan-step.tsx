import { planStep } from "@exp/domain-contract/cloud-device"
import { useCloudDeviceSource } from "@/components/devices/cloud-device"

// #EXP-2372 (cloud-device.json THE PLAN STEP): the seam the Creem trial
// (#EXP-2286) fills. Shown only when a trial is offered to a person without
// a plan; nothing offers one yet, so it draws nothing and, with no plan, the
// cloud device's create card stays hidden as before.

/** Until #EXP-2286 no trial is offered. */
export const TRIAL_OFFERED = false

/** Whether the devices step leads with the plan step. */
export function usePlanStep(): boolean {
  const source = useCloudDeviceSource()
  return planStep({ entitled: (source.plan ?? null) !== null, trialOffered: TRIAL_OFFERED })
}

/** The plan step's slot over the device-setup block (nothing until #EXP-2286). */
export function PlanStepSeam() {
  const shown = usePlanStep()
  if (!shown) return null
  return null
}
