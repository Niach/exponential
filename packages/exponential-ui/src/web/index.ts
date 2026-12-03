// @exponential_app/eui/web — FEED-128: the FRAMEWORK-FREE web layer every web
// renderer (React, Solid) shares: the theme → CSS compiler (+ the base sheet
// and the per-node box sheet), the data model and bind pass, the URL/media
// policy plumbing, the host plugin types, and the pure helpers natives need
// (coercions, table sort, calendar math, locale numbers, the host-owned
// input controller, the media cache, the markdown parser, the form
// registry, list measurements, listbox arithmetic). Nothing here imports a
// UI framework. The DOM contract: `.xui-surface` roots, `data-xui-id` /
// `data-xui-part` / `data-r-*` / `data-m-*` / `data-xs` attributes,
// `xui-<Component>-<part>` classes, the `LAYERS` cascade order.

export { compileTheme, compiledTheme, globalsCss, themeScope, partClass, propAttribute, tokenVar, tokenVarName, propColor, cssValue, declarations, animationDeclarations, shimmerRule, rule, ruleSelectors, isMacroComponent, STATE_SELECTORS, LAYERS } from "./theme-css"
export type { CompiledTheme } from "./theme-css"
export { BACKGROUND_IMAGE_VAR, backgroundPicture, backgroundPlaceholder } from "./theme-css"
export { backgroundImageSrc, backgroundImageVar, backgroundPlaceholderFill, decodePicture } from "./background"
export { nodeSheet, compileNodeSheet, nodeSheetBatches, dynamicStyleEntries, queryToken, nodeClass, surfaceClass, walkNodes, cssEscape, resolvedMediaKey, styleDirection } from "./box-css"
export type { NodeSheet, NodeSheetBatch, DynamicStyleEntry } from "./box-css"
export { tailRules, tailGeometry, isBubbleTail, TAIL } from "./bubble-tail"
export type { BubbleTail } from "./bubble-tail"
export { BASE_CSS } from "./base-css"
export { CI_FOLLOW_SLACK, CODE_BLOCK_GEOMETRY, LOG_VIEW, ciBottom, ciColumns, ciCompact, ciOffsets, ciRevealOffset, ciSegments, ciSized, ciWindow } from "./ci"
export type { CiSegment, CiToken } from "./ci"
export { QUIET_FOCUS_ATTR, openFocusTarget, overlayOpenFocus, tooltipFocusHost, tooltipPhysicalSide } from "./focus"
export { findAnchor, isFieldAnchor, isFieldAnchorElement, linkAnchor, markAnchor, popoverPanelWidth, virtualAnchor, watchAnchor, withinAnchor, withinOtherOverlay } from "./anchor"
export type { AnchorLink, VirtualAnchor } from "./anchor"
export { HOSTED_POPUP_ATTR, hostedPopupOf, mountHostedPopup } from "./popup-host"
export type { HostedPopup, PopupHost } from "./popup-host"
export { DIALOG_HOLD_ATTR, DIALOG_HOLD_VAR, holdDialogBottom } from "./dialog-hold"
export { getPointer, setPointer, pointerTokens, absolutePath, resolveValue, resolveProps, resolveNodeProps, resolveVisible, resolveAccessibility, ariaAttributes, liveOf, bindTree, boundPath, hostPath, isBinding, isCall, hasDynamic, memoFormatter, formatterOf, viewOf, CLIENT_FUNCTIONS, LITERAL_ROWS_ROOT } from "./data"
export type { DataModel, DataBinding, FunctionCall, ClientFunction, ResolveContext } from "./data"
export { linkedMarkdown } from "./markdown-linked"
export { linkHref, textLinkSegments, mediaRequestOf, mediaUrlAllowed, openAllowed, ownPrivateHosts, urlPolicyOf } from "./urls"
export { lookupIcon } from "./host-types"
export { CUSTOM_ICON_NODES } from "./custom-icons.generated"
export type { CustomIconNode } from "./custom-icons.generated"
export type { HostPlugin, AnyHostPlugin, IconMap, PaintError, SourceOption, SurfaceActionEvent, SurfaceInputEvent, TextLinkSegment, TextLinkChip, MarkdownAttachmentInfo } from "./host-types"
export { str, num, bool, arr, objects, phrase, formatFileSize, mediaClock, audioClockReserve, acceptsFile, failingChecks, resolvedFieldChecks, failingCheck, builtinIconName, joinIds } from "./coerce"
export { sortRows, tableMinWidth, tableTemplate, tableTotals } from "./table"
export type { TableColumn, TableSort } from "./table"
export { isoDate, parseIsoDate, addDays, addMonths, sameDay, monthGrid, calendarStop, markTones, openingMonth, isoMonth, monthView } from "./dates"
export type { DateMark, MonthCell } from "./dates"
export { DEBOUNCE_MS, HostOwnedController, parseLocaleNumber, switchTravel } from "./inputs"
export type { HostOwnedControllerOptions, HostOwnedSend } from "./inputs"
export { MEDIA_CACHE_IDLE_MAX, acquireMedia, releaseMedia, mediaCacheKey, mediaCacheStats, clearMediaCache, openMediaSource, streamEntry, fetchStream, fetchLimited } from "./media"
export type { MediaKind, MediaCacheEntry, MediaSourcePlan } from "./media"
export { MAX_LINK_NESTING, MAX_LINK_DEST, MAX_BLOCK_NESTING, LIST_ITEM, linkAt, wholeImage, parseInline, parseList, parseMarkdown, resetMarkdownStreamMemo, MARKDOWN_LAZY_BLOCKS, linkMarkdownText, markdownCodeLines, hostMarkdown, glueChips, glueWidth, markdownImageBox, markdownImageCap, markdownImageStyle, markdownImageSizeOf, loadedImageSize, rememberImageSize, MARKDOWN_UNSIZED_ASPECT, validChip, CHIP_KINDS, ATTACHMENT_KINDS, MARKDOWN_IMAGE_MAX_HEIGHT } from "./markdown"
export { markdownPartAttrs, markdownChipOverlay, markdownProfileHost } from "./markdown-parts"
export type { MarkdownDensity, MarkdownVariant } from "./markdown-parts"
export type { MarkdownInline, MarkdownGlued, MarkdownBlock, MarkdownList, MarkdownListItem, MarkdownChip, MarkdownAttachment, MarkdownHooks, MarkdownOptions } from "./markdown"
export { FormRegistry, documentOrder, fieldErrorsVisible, validateOnDefault } from "./form"
export type { FormField, FormError, FormCheck } from "./form"
export { scrollParent, listViewport } from "./list"
export { stripFit, stripKeyMove, isReorderKey, startStripDrag } from "./tabs-strip"
export type { StripDragSource, StripDragHandlers } from "./tabs-strip"
export { startListDrag, listDropBox, listReorderRows, listReorderStart, registerBoardList, REORDER_BOARD_ATTR, REORDER_KEY_ATTR, REORDER_DEPTH_ATTR, REORDER_GROUP_ATTR, REORDER_INDENT_ATTR, LIST_DRAG_DIM, LIST_DROP_LINE, LIST_DROP_RING } from "./list-reorder"
export type { ListDragSource, ListDragHandlers } from "./list-reorder"
export { startTabSwipe, swipeBlocked, tabPage, tabPageStyle, tabSpans, sameSpans, tabThumbStyle } from "./tabs-swipe"
export type { TabSwipeDrag, TabSpan, TabSwipeSource, TabSwipeHandlers } from "./tabs-swipe"
export type { ListAxis } from "./list"
export { layoutSize, visualScale, elementScale } from "./primitives/measure"
export type { LayoutSize } from "./primitives/measure"
export { nextEnabledIndex, typeaheadStep, TYPEAHEAD_RESET_MS, selectPopupGeometry, revealOption, valueAnchorOffsets, firstEnabledIndex, openingCursorIndex, selectItemJoins, optionSection, selectSectionOrder, selectSectionHeading, listMoreBelow, selectLoadingNode, selectOpensWithoutCursor, selectClearSize, insetPopupNudge } from "./listbox"
export type { TypeaheadBuffer } from "./listbox"
export { PLACED, placedPartId } from "./parts"
export { share } from "./share"
export { IMAGE_MENU_ATTR, IMAGE_NAME_ATTR, CONTENT_IMAGE_SELECTOR, imageMenuProps, contentImageAt, imageReady, readyContentImage, contentImageSrc, imageSourceOf, claimImageMenu, imageMenuOwns } from "./image-actions"
export type { ImageSourceVerdict } from "./image-actions"
// Motion, Canvas and the VoiceWave helpers: `@exponential_app/eui/web/motion` (./motion.ts).
// VAPP-162: the round-5 natives' shared halves (QrCode paint, the QrScanner host hook, the count badge, the Button hold machine).
export { qrPaint, qrScanReporter, qrScanFormats, qrCornerPath, qrFeedColour, QR_CORNERS, QR_SCANNER, segmentedBadge, ButtonHold, HOLD_SLOP, withinSlop } from "./round5"
export type { QrPaint, QrScannerHost, QrCorner, HoldEvent, HoldRect } from "./round5"
// #VAPP-285: the Tree keys in the DOM (React + Solid Box).
export { treeKeyTarget } from "./tree-keys"
// #EXP-1629: the KeyRecorder field's DOM capture (React + Solid Box).
export { keyRecorderKey, keyRecorderCode, keyRecorderKeyPayload, keyRecorderMousePayload, isKeyRecorderField } from "./key-recorder"
export type { KeyRecorderPayload } from "./key-recorder"
// #EDE-247: the Box's `auxPress` + `scroll` in the DOM (React + Solid Box).
export { attachBoxPointer, wheelSteps, WHEEL_PIXEL_STEP, WHEEL_LINES_PER_NOTCH } from "./box-pointer"
export type { BoxAuxButton, BoxScrollDirection, WheelAccumulator } from "./box-pointer"
export { isPickerPick, isPickerPopover } from "./picker"
// #EDE-65 lane M: Embed's sandboxed host plugin + box (React + Solid).
export { embedHost, embedDenied, embedBoxStyle } from "./embed-host"
// #EDE-65: the Composer's `menuKeys` (React + Solid Composer).
export { composerMenuKey } from "./composer-keys"
export type { ComposerMenuKey, ComposerKeyEvent } from "./composer-keys"
export { composerDrop, composerPaste, dragHasFiles } from "./composer-paste"
export { fitMiddle, watchMiddleTruncate } from "./text-truncate"
export { HIGHLIGHT_NAMES, highlightPieces, markdownHighlightCount, markdownHighlightTexts, nodeHighlightCount, paintHighlights } from "./highlight"
export { MARKDOWN_CELL_TEXT, fitMarkdownTable, watchMarkdownTable } from "./table-fit"
export type { ComposerFileMeta, ComposerPaste } from "./composer-paste"
export { readPresence } from "./presence-probe"
export type { PresenceScenario, PresencePainted } from "./presence-probe"
export { reactCss, solidCss, textRunsPaint } from "./text-runs"
export type { RunPaint, TextRunsInput, TextRunsPaint } from "./text-runs"
