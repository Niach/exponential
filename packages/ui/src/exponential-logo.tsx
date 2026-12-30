import { useId } from "react"

import { LOGO_PATH } from "./logo-mark.generated"

interface ExponentialLogoProps {
  variant?: `dark` | `light`
  size?: number
  className?: string
  /** #EXP-1876: the mark wears the glassy sheen (`--sheen-from` →
   *  `--sheen-to`, top → bottom), THE mark button's look (`.fab-mark`). */
  sheen?: boolean
}

export function ExponentialLogo({
  variant = `dark`,
  size = 24,
  className,
  sheen = false,
}: ExponentialLogoProps) {
  const sheenId = `sheen-${useId()}`
  const fill = sheen ? `url(#${sheenId})` : variant === `dark` ? `#222326` : `currentColor`

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width={size}
      height={size}
      viewBox="0 0 100 100"
      className={className}
    >
      {sheen && (
        <defs>
          <linearGradient id={sheenId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" style={{ stopColor: `var(--sheen-from)` }} />
            <stop offset="1" style={{ stopColor: `var(--sheen-to)` }} />
          </linearGradient>
        </defs>
      )}
      <path d={LOGO_PATH} fill={fill} />
    </svg>
  )
}
