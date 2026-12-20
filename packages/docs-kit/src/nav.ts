/* A docs site's map as the kit's header reads it: a menu item = an icon and
   a name; the featured card = a picture and a name. */
import type { LucideIcon } from "lucide-react"

export interface NavItem {
  label: string
  href: string
  icon?: LucideIcon
}
export interface NavMenu {
  label: string
  items: NavItem[]
  featured: { label: string; href: string; src: string; alt: string }
}
