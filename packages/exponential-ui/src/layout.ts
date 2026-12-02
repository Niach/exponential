// Round 2 (docs/round-2-contract.md §7): the shared layout numbers
// (catalog/layout.json), one place for the TS reference and the generated
// constants of every target.

import layoutJson from "../catalog/layout.json" with { type: "json" }

export const LAYOUT_CONSTANTS: Readonly<Record<string, number>> = Object.fromEntries(Object.entries(layoutJson).filter(([k]) => !k.startsWith(`$`))) as Record<string, number>
export const WINDOW_THRESHOLD: number = layoutJson.windowThreshold
export const WINDOW_OVERSCAN: number = layoutJson.windowOverscan
export const RESIZE_STEP: number = layoutJson.resizeStep
export const PANEL_MIN: number = layoutJson.panelMin
export const RESIZE_HANDLE_HIT: number = layoutJson.resizeHandleHit
export const FIELD_INTRINSIC_WIDTH: number = layoutJson.fieldIntrinsicWidth
export const MEDIA_INTRINSIC_WIDTH: number = layoutJson.mediaIntrinsicWidth
export const MEDIA_ASPECT_RATIO: number = layoutJson.mediaAspectRatio
export const TREE_GUIDE_COLUMN: number = layoutJson.treeGuideColumn
/** Round 3: the elbow's corner radius and how far the guide verticals overshoot a row's top edge (paint only). */
export const TREE_GUIDE_RADIUS: number = layoutJson.treeGuideRadius
export const TREE_GUIDE_BRIDGE: number = layoutJson.treeGuideBridge
/** EXP-1259: the pending Button's delay, the Skeleton's pulse and the SearchList's bottom fade (feedback-states.json, search-list.json). */
export const PENDING_DELAY_MS: number = layoutJson.pendingDelayMs
export const SKELETON_PULSE_MS: number = layoutJson.skeletonPulseMs
export const SKELETON_OPACITY_LOW: number = layoutJson.skeletonOpacityLow
export const SKELETON_OPACITY_HIGH: number = layoutJson.skeletonOpacityHigh
export const SKELETON_REDUCED_OPACITY: number = layoutJson.skeletonReducedOpacity
export const SEARCH_LIST_FADE: number = layoutJson.searchListFade
/** EXP-1548: the narrowest a Table column without a `width` gets; a wider table scrolls. */
export const TABLE_COLUMN_MIN: number = layoutJson.tableColumnMin
/** VAPP-279: the widest a `strip` Tabs item gets (its title truncates) and how far a pointer travels on a strip tab before the press becomes a reorder drag. */
export const TAB_STRIP_MAX_WIDTH: number = layoutJson.tabStripMaxWidth
export const TAB_DRAG_THRESHOLD: number = layoutJson.tabDragThreshold
export const TAB_LONG_PRESS_MS: number = layoutJson.tabLongPressMs
/** #EXP-2303: the smallest hit area of an interactive control on the phone form factor (src/touch-target.ts). */
export const TOUCH_TARGET: number = layoutJson.touchTarget
