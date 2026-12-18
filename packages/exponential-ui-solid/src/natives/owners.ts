// FEED-128: which natives file paints which core native (React's split,
// file for file). natives/index.ts composes NATIVES from the per-file
// records in THIS key order (React's), so the fan-out lanes never edit one
// shared file; natives.test.ts checks every file paints only what it owns.

export const NATIVE_ORDER: readonly string[] = [`Box`, `List`, `Resizable`, `Text`, `Markdown`, `CodeBlock`, `Image`, `ZoomableImage`, `Icon`, `Video`, `AudioPlayer`, `Avatar`, `QrCode`, `Carousel`, `Tabs`, `Segmented`, `Accordion`, `Dialog`, `Drawer`, `Popover`, `Tooltip`, `Menu`, `Toast`, `Ring`, `Spinner`, `CountBadge`, `Skeleton`, `VoiceWave`, `Motion`, `Canvas`, `Embed`, `Table`, `Chart`, `LogLines`, `JobGraph`, `Diff`, `Graph`, `Button`, `Link`, `Toggle`, `Form`, `Input`, `Textarea`, `NumberField`, `Checkbox`, `Radio`, `ChoiceTiles`, `Switch`, `Slider`, `Select`, `SearchList`, `ChipInput`, `DatePicker`, `DateRangePicker`, `TimePicker`, `FileUpload`, `QrScanner`, `Composer`, `TreeGuides`, `Unknown`]

export const OWNERS: Readonly<Record<string, readonly string[]>> = {
  layout: [`Box`, `List`, `Unknown`],
  text: [`Text`, `Markdown`, `Icon`],
  form: [`Form`],
  "actions": [`Button`, `Link`, `Toggle`],
  "chart": [`Chart`],
  "ci": [`LogLines`, `JobGraph`],
  "diff-graph": [`Diff`, `Graph`],
  "chips": [`ChipInput`, `FileUpload`],
  "choice-tiles": [`ChoiceTiles`],
  "code": [`CodeBlock`],
  "dates": [`DatePicker`, `DateRangePicker`, `TimePicker`],
  "feedback": [`Ring`, `Spinner`, `CountBadge`, `Skeleton`, `TreeGuides`, `VoiceWave`],
  "inputs": [`Input`, `Textarea`, `NumberField`, `Checkbox`, `Radio`, `Switch`, `Slider`, `Composer`],
  "media": [`Image`, `Video`, `AudioPlayer`, `Avatar`, `Carousel`],
  "nav": [`Tabs`, `Segmented`, `Accordion`],
  "qr": [`QrCode`, `QrScanner`],
  "overlays": [`Dialog`, `Drawer`, `Popover`, `Tooltip`, `Menu`, `Toast`],
  "resizable": [`Resizable`],
  "search": [`SearchList`],
  "select": [`Select`],
  "table": [`Table`],
  "zoomable-image": [`ZoomableImage`],
  "motion": [`Motion`],
  "canvas": [`Canvas`],
  "embed": [`Embed`],
}
