/* The plans on /pricing/, all genUI: one Card per plan. */
import type { NestedNode } from "@exponential_app/eui"
import EuiSurface from "@exp/docs-kit/components/eui/EuiSurface.tsx"
import { PLANS } from "./plans.ts"

const card = (plan: (typeof PLANS)[number]): NestedNode => ({
  id: `plan_${plan.id}`,
  component: `Card`,
  children: [
    {
      id: `plan_${plan.id}_body`,
      component: `Stack`,
      props: { gap: `lg` },
      children: [
        {
          id: `plan_${plan.id}_head`,
          component: `Stack`,
          props: { gap: `xs` },
          children: [
            { id: `plan_${plan.id}_name`, component: `Text`, props: { text: plan.name, variant: `label` } },
            { id: `plan_${plan.id}_amount`, component: `Heading`, props: { text: plan.amount, level: `h2` } },
            { id: `plan_${plan.id}_cadence`, component: `Text`, props: { text: plan.cadence, variant: `muted` } },
          ],
        },
        {
          id: `plan_${plan.id}_features`,
          component: `Stack`,
          props: { gap: `sm` },
          children: [
            ...plan.features.map((f, i) => ({
              id: `plan_${plan.id}_f${i}`,
              component: `Stack`,
              props: { direction: `horizontal`, gap: `sm` },
              children: [
                { id: `plan_${plan.id}_f${i}_icon`, component: `Icon`, props: { name: `ui-check`, size: `sm` } },
                { id: `plan_${plan.id}_f${i}_text`, component: `Text`, props: { text: f } },
              ],
            })),
            ...(plan.caveat
              ? [
                  {
                    id: `plan_${plan.id}_caveat`,
                    component: `Stack`,
                    props: { direction: `horizontal`, gap: `sm` },
                    children: [
                      { id: `plan_${plan.id}_caveat_icon`, component: `Icon`, props: { name: `ui-warning`, size: `sm`, tone: `muted` } },
                      { id: `plan_${plan.id}_caveat_text`, component: `Text`, props: { text: plan.caveat, variant: `muted` } },
                    ],
                  },
                ]
              : []),
          ],
        },
        { id: `plan_${plan.id}_cta`, component: `Button`, props: { label: plan.cta.label, href: plan.cta.href, variant: plan.highlight ? `default` : `outline` } },
      ],
    },
  ],
})

const TREE: NestedNode = {
  id: `cards`,
  component: `Grid`,
  props: { columns: { base: 1, md: 2 }, gap: `md` },
  style: { width: `100%` },
  children: PLANS.map(card),
}

export default function PricingPlans() {
  return <EuiSurface id="plans" tree={TREE} />
}
