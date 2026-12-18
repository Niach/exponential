// VAPP-87 + round 1: the native component map — every `kind: native` of the
// core catalog (macros expand in the reducer and never reach here). An
// extension may add to or override this through `registerExtension`.
// `natives.test.ts` gates it against the catalog: every native has a
// painter, no painter is left without a catalog entry.

import type { ComponentType } from "react"
import { FormNative } from "../form"
import type { NativeProps } from "../node-view"
import { ButtonNative, LinkNative, ToggleNative } from "./actions"
import { ChartNative } from "./chart"
import { JobGraphNative, LogLinesNative } from "./ci"
import { DiffNative, GraphNative } from "./diff-graph"
import { ChipInputNative, FileUploadNative } from "./chips"
import { ChoiceTilesNative } from "./choice-tiles"
import { CodeBlockNative } from "./code"
import { DatePickerNative, DateRangePickerNative, TimePickerNative } from "./dates"
import { MotionNative } from "./motion"
import { CanvasNative } from "./canvas"
import { EmbedNative } from "./embed"
import { ResizableNative } from "./resizable"
import { CountBadgeNative, RingNative, SkeletonNative, SpinnerNative, TreeGuidesNative, VoiceWaveNative } from "./feedback"
import { CheckboxNative, ComposerNative, InputNative, NumberFieldNative, RadioNative, SliderNative, SwitchNative, TextareaNative } from "./inputs"
import { BoxNative, ListNative, UnknownNative } from "./layout"
import { AudioPlayerNative, AvatarNative, CarouselNative, ImageNative, VideoNative } from "./media"
import { AccordionNative, SegmentedNative, TabsNative } from "./nav"
import { DialogNative, DrawerNative, MenuNative, PopoverNative, ToastNative, TooltipNative } from "./overlays"
import { QrCodeNative, QrScannerNative } from "./qr"
import { SearchListNative } from "./search"
import { SelectNative } from "./select"
import { TableNative } from "./table"
import { IconNative, MarkdownNative, TextNative } from "./text"
import { ZoomableImageNative } from "./zoomable-image"


export const NATIVES: Record<string, ComponentType<NativeProps>> = {
  Box: BoxNative,
  List: ListNative,
  Resizable: ResizableNative,
  Text: TextNative,
  Markdown: MarkdownNative,
  CodeBlock: CodeBlockNative,
  Image: ImageNative,
  ZoomableImage: ZoomableImageNative,
  Icon: IconNative,
  Video: VideoNative,
  AudioPlayer: AudioPlayerNative,
  Avatar: AvatarNative,
  QrCode: QrCodeNative,
  Carousel: CarouselNative,
  Tabs: TabsNative,
  Segmented: SegmentedNative,
  Accordion: AccordionNative,
  Dialog: DialogNative,
  Drawer: DrawerNative,
  Popover: PopoverNative,
  Tooltip: TooltipNative,
  Menu: MenuNative,
  Toast: ToastNative,
  Ring: RingNative,
  Spinner: SpinnerNative,
  CountBadge: CountBadgeNative,
  Skeleton: SkeletonNative,
  VoiceWave: VoiceWaveNative,
  Motion: MotionNative,
  Canvas: CanvasNative,
  Embed: EmbedNative,
  Table: TableNative,
  Chart: ChartNative,
  LogLines: LogLinesNative,
  JobGraph: JobGraphNative,
  Diff: DiffNative,
  Graph: GraphNative,
  Button: ButtonNative,
  Link: LinkNative,
  Toggle: ToggleNative,
  Form: FormNative,
  Input: InputNative,
  Textarea: TextareaNative,
  NumberField: NumberFieldNative,
  Checkbox: CheckboxNative,
  Radio: RadioNative,
  ChoiceTiles: ChoiceTilesNative,
  Switch: SwitchNative,
  Slider: SliderNative,
  Select: SelectNative,
  SearchList: SearchListNative,
  ChipInput: ChipInputNative,
  DatePicker: DatePickerNative,
  DateRangePicker: DateRangePickerNative,
  TimePicker: TimePickerNative,
  FileUpload: FileUploadNative,
  QrScanner: QrScannerNative,
  Composer: ComposerNative,
  TreeGuides: TreeGuidesNative,
  Unknown: UnknownNative,
}

export const NATIVE_NAMES: readonly string[] = Object.keys(NATIVES)
