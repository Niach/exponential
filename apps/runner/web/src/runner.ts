// VAPP-269 (E6d): the web runner, runner.json's contract on the TS twin. ONE
// Engine AppInstance per page; the painter is genUI's ExponentialHost (the
// React host paints its surfaces). Every pixel is a genUI surface: `app`
// (the open screen, wrapped by `runnerPackage`), `consent`, `permissions`,
// `toast`, and `runnerFailure` in place of `app`. Those are names: a surface
// id lives once per host (round 9 §1.4), so each paint mints one and
// `surfaceId(name)` answers the live one. No server, no OTA, no
// telemetry, no account: the package comes from the bundle dir `app/`. A
// format 7 envelope's actions run on the engine (`loadEngine`), its device
// ports on the page's capabilities; it asks for no permission of its own.
//
// Browser-free: the page wiring (events, storage, capabilities) is
// `page.ts`; tests drive this with fakes.

import { A2UI_VERSION, ACTION_CALL_PREFIX, CORE_CATALOG_ID, ExponentialHost, actionCallName, hostParams, type AppPackage, type ClientMessage, type FunctionCallInfo, type FunctionOutcome, type HostFunction, type ServerMessage } from "@exponential_app/eui"
import { kindName7, verifyEnvelope } from "@exponential_app/eui/host/package7"
import {
  AppInstance,
  CAPABILITY_TOOLS,
  LoadError,
  RUNNER_BUNDLE,
  createsOf,
  cancelled,
  deviceKinds,
  engineViewer,
  localDeviceId,
  packageOf,
  runnerConfig,
  runnerFailure,
  runnerPackage,
  runnerToast,
  type BlobStore,
  type CallResult,
  type ConsentAnswer,
  type EngineRecordStore,
  type FormFactor,
  type LifecycleEvent,
  type NativeCapability,
  type RunnerConfig,
  type RunnerFailure,
  type SurfaceComponent,
  type Vault,
} from "@exp/eengine"
import { Devices } from "@exp/eengine/devices"
import type { ExpressEngine } from "@exp/eengine/express"
import { expressApp, runExpressAction, type ExpressApp, type UiEffect } from "@exp/eengine/express-run"
import lifecycle from "@exp/eengine/fixtures/lifecycle.json" with { type: "json" }
import runnerFixture from "@exp/eengine/fixtures/runner.json" with { type: "json" }

const RECORDS_FUNCTIONS = [`records_upsert`, `records_delete`, `records_batch`]
/** A toast's own duration (genUI `Toast.duration` default) plus its exit. */
const TOAST_MS = 5_500

export interface RunnerStorage {
  records: EngineRecordStore
  vault: Vault
  blobs: BlobStore
}

export interface RunnerOptions {
  /** A bundle file under `app/` (runner.json, package.app.json); null = absent. */
  readBundle(name: string): Promise<string | null>
  /** The stores of one app id (runner.json `storage`). */
  openStorage(appId: string): Promise<RunnerStorage>
  capabilities: readonly NativeCapability[]
  /** The engine a format 7 app's actions run on (one instance, loaded once). */
  loadEngine(): Promise<ExpressEngine>
  /** One tab per origin holds the instance and its stores (the web's Web Lock):
   *  resolves once this page holds it; `waiting` = another tab holds it now
   *  (the runner paints `busy` until it frees). Unset = no other page can run it. */
  hold?: (waiting: () => void) => Promise<void>
  formFactor: FormFactor
  locale?: string
  newId?: () => string
  setTimeout?: (fn: () => void, ms: number) => unknown
  clearTimeout?: (timer: unknown) => void
}

type Pending = { name: string; args: unknown; ask: Extract<CallResult, { ask: unknown }>[`ask`]; settle: (result: Promise<unknown>) => void }

/** A format 7 app as it runs here: its envelope, its device ports and this device. */
type Running = { app: ExpressApp; devices: Devices; storage: EngineRecordStore; deviceId: string }

/** A format 7 app's rows: every kind by its format 7 name, however the row spells it. */
const kinds7 = (store: EngineRecordStore): EngineRecordStore => ({
  rows: async (app) => (await store.rows(app)).map((r) => ({ ...r, kind: kindName7(r.kind) })),
  write: (app, batch, by) => store.write(app, batch, by),
  history: (app, id) => store.history(app, id),
  subscribe: (app, on) => store.subscribe(app, on),
})

/** genUI's host, where a format 7 app's action (`actions_<name>`, or the bare
 *  event `<name>`) runs through the engine instead of the package's own. */
class RunnerHost extends ExponentialHost {
  express: { actions: readonly string[]; run: (call: FunctionCallInfo, action: string) => Promise<FunctionOutcome> } | null = null

  override async callFunction(call: FunctionCallInfo): Promise<FunctionOutcome> {
    const action = actionCallName(call.name)
    if (this.express && action !== null && this.express.actions.includes(action)) return this.express.run(call, action)
    return super.callFunction(call)
  }

  override action(event: Parameters<ExponentialHost[`action`]>[0]): ReturnType<ExponentialHost[`action`]> {
    if (!this.express?.actions.includes(event.name)) return super.action(event)
    const args = isObject(event.context) ? event.context : {}
    void this.callFunction({ surfaceId: event.surfaceId, componentId: event.componentId, name: `${ACTION_CALL_PREFIX}${event.name}`, args })
    return { version: A2UI_VERSION, action: { name: event.name, surfaceId: event.surfaceId, sourceComponentId: event.componentId, timestamp: event.timestamp ?? new Date().toISOString(), context: args } } as ReturnType<ExponentialHost[`action`]>
  }
}

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** `?screen=x&k=v` or `#x?k=v` → a deep link (null = a plain launch). */
export function deepLinkOf(url: URL): Extract<LifecycleEvent, { type: `deepLink` }> | null {
  const search = new URLSearchParams(url.search)
  let screen = search.get(`screen`)
  let params: URLSearchParams = search
  if (!screen && url.hash.length > 1) {
    const hash = url.hash.slice(1).replace(/^\//, ``)
    const at = hash.indexOf(`?`)
    screen = decodeURIComponent(at < 0 ? hash : hash.slice(0, at))
    params = new URLSearchParams(at < 0 ? `` : hash.slice(at + 1))
  }
  if (!screen) return null
  const out: Record<string, string> = {}
  for (const [k, v] of params) if (k !== `screen`) out[k] = v
  return { type: `deepLink`, screen, params: out }
}

export class Runner {
  readonly host: RunnerHost
  config: RunnerConfig | null = null
  instance: AppInstance | null = null
  failure: RunnerFailure | null = null
  private formFactor: FormFactor
  private pending: Pending | null = null
  private toastTimer: unknown = null
  private ids: () => string
  private blobs: BlobStore | null = null
  private surfaces = new Map<string, string>()
  private running: Running | null = null

  constructor(private readonly options: RunnerOptions) {
    this.formFactor = options.formFactor
    this.ids = options.newId ?? (() => crypto.randomUUID())
    this.host = new RunnerHost({
      functions: this.functions(),
      sources: {
        records: (source, emit) => {
          const instance = this.instance
          if (!instance) return void emit(null)
          let live = true
          const resolve = () => void instance.recordsValue(source.uri).then((v) => live && emit(v ?? null), () => live && emit(null))
          resolve()
          const stop = instance.subscribe(resolve)
          return () => {
            live = false
            stop()
          }
        },
      },
      navigate: ({ screen, params }) => void this.navigate({ screen, params }),
      onSend: (message) => this.onSend(message),
      onActionFailed: ({ message }) => this.toast(message),
    })
  }

  // ------------------------------------------------------------ start

  /** Read the bundle, load the ONE instance, launch it (a deep link = its cold launch). */
  async start(link: LifecycleEvent | null = null): Promise<void> {
    const rawConfig = await this.options.readBundle(RUNNER_BUNDLE.files.config)
    let parsedConfig: unknown = null
    try {
      parsedConfig = rawConfig === null ? null : JSON.parse(rawConfig)
    } catch {
      parsedConfig = null
    }
    const { config } = runnerConfig(parsedConfig)
    if (!config) return this.fail(`config`)
    this.config = config
    const rawPackage = await this.options.readBundle(RUNNER_BUNDLE.files.package)
    if (rawPackage === null) return this.fail(`missing`)
    let file: unknown
    try {
      file = JSON.parse(rawPackage)
    } catch {
      return this.fail(`invalid`)
    }
    // A format 7 envelope runs as its screens' package, under the config's id.
    const envelope = isObject(file) && file.format === `exponential-app` ? file : null
    let app: ExpressApp | null = null
    if (envelope) {
      if ((await verifyEnvelope(envelope, { allowUnsigned: true })).status === `invalid`) return this.fail(`signature`)
      app = expressApp(envelope, null, deviceKinds())
      if (!app) return this.fail(`invalid`)
      file = { ...app.view, id: config.id }
      // A picker opens only inside its press: the engine is there before it.
      void this.options.loadEngine().catch(() => {})
    }
    const pkg = packageOf(file)
    const appId = isObject(pkg) && typeof pkg.id === `string` ? pkg.id : config.id
    // Never a second store: a second tab waits for the first to let go.
    await this.options.hold?.(() => this.fail(`busy`))
    this.failure = null
    const storage = await this.options.openStorage(appId)
    this.blobs = storage.blobs
    const deviceId = await localDeviceId(storage.vault, runnerFixture.storage.deviceKey)
    const records = app ? kinds7(storage.records) : storage.records
    try {
      this.instance = await AppInstance.load(
        {
          host: { kind: `exported`, platform: `web`, formFactor: this.formFactor === `wide` ? `desktop` : `phone`, locale: this.options.locale ?? `en` },
          storage: records,
          blobs: storage.blobs,
          identity: { kind: `local`, deviceId },
          vault: storage.vault,
          window: { open: (_app, screen, params) => this.open(screen, params) },
          network: config.network,
          sync: null,
          capabilities: this.options.capabilities,
          newId: this.ids,
        },
        file,
      )
    } catch (error) {
      return this.fail(error instanceof LoadError ? error.kind : `invalid`)
    }
    if (app) {
      const running: Running = { app, devices: new Devices(appId, app, storage.blobs, this.options.capabilities), storage: records, deviceId }
      this.running = running
      this.host.express = { actions: app.actions, run: (call, action) => this.runAction(running, call, action) }
    }
    this.install()
    await this.event(link ?? { type: `launch` })
    // A plain launch that opens nothing (a package without screens): the derived package's first screen.
    if (!this.instance.state.screen) {
      const first = (runnerPackage(this.instance.pkg, this.formFactor).screens as { template: string }[] | undefined)?.[0]
      if (first) this.open(first.template, {})
    }
  }

  private fail(kind: RunnerFailure): void {
    this.failure = kind
    this.paint(`app`, runnerFailure(kind))
  }

  private install(): void {
    this.host.installPackage(runnerPackage(this.instance!.pkg, this.formFactor) as unknown as AppPackage)
  }

  // ------------------------------------------------------------ lifecycle

  /** One page event (launch, visibility, pagehide, online, a link or a notification tap). */
  async event(event: LifecycleEvent): Promise<void> {
    if (!this.instance) return
    for (const effect of await this.instance.event(event)) if (effect.effect === `refused`) this.toast(lifecycle.copy.refused)
  }

  /** The window crossed `md`: re-install the shell for the form factor and re-apply the screen. */
  setFormFactor(formFactor: FormFactor): void {
    if (formFactor === this.formFactor) return
    this.formFactor = formFactor
    if (!this.instance) return
    this.install()
    const { screen, params } = this.instance.state
    if (screen) this.open(screen, params ?? {})
  }

  /** The WindowHost's `open`: the screen's template onto surface `app` with `{params}`. */
  private open(screen: string, params: Record<string, string>): void {
    this.replace(`app`, (surfaceId) => this.host.applyTemplate({ surfaceId, templateId: screen, packageId: this.instance!.appId, data: { params } }))
  }

  private async navigate(args: unknown): Promise<void> {
    const result = await this.instance?.call(`app_navigate`, args)
    if (result && `refused` in result) this.toast(result.refused.message)
  }

  /** VAPP-271: an `app-file:<fileId>` src's bytes (catalog/host.json media.appFile), from the app's OPFS files. */
  async appFile(fileId: string): Promise<Blob | null> {
    const bytes = this.instance && this.blobs ? await this.blobs.get(this.instance.appId, fileId).catch(() => null) : null
    return bytes ? new Blob([bytes as BlobPart]) : null
  }

  // ------------------------------------------------------------ calls

  /** Every function the app may name goes to the instance (the package's `functions` narrow it). */
  private functions(): Record<string, HostFunction> {
    const out: Record<string, HostFunction> = {}
    for (const name of [...RECORDS_FUNCTIONS, ...CAPABILITY_TOOLS.map((t) => t.name)]) out[name] = (args) => this.call(name, args)
    return out
  }

  /** The landing an action waits for: one at a time. */
  private landing: Promise<unknown> = Promise.resolve()

  /** One press of a format 7 app's action: the engine over the app's rows,
   *  the commit as one batch, its device calls, then its effects. */
  private async runAction({ app, devices, storage, deviceId }: Running, call: FunctionCallInfo, action: string): Promise<FunctionOutcome> {
    const instance = this.instance!
    const read = async () => (await storage.rows(instance.appId)).map((r) => ({ id: r.id, kind: r.kind, data: r.data ?? {}, authorId: r.authorId ?? null, createdBy: r.createdBy ?? null }))
    let engine: ExpressEngine
    let rows: Awaited<ReturnType<typeof read>>
    try {
      engine = await this.options.loadEngine()
      rows = await read()
    } catch {
      this.toast(`failed`)
      return { decision: `allow`, error: `failed` }
    }
    const result = await runExpressAction(app, instance.appId, action, call.args, {
      engine,
      rows,
      reload: read,
      exclusive: (landing) => {
        const landed = this.landing.then(landing)
        this.landing = landed.catch(() => {})
        return landed
      },
      commit: async (writes) => {
        const answer = await instance.call(`records_batch`, { writes })
        if (`refused` in answer) throw new Error(answer.refused.message)
      },
      ui: (effect) => this.effect(call.surfaceId, effect),
      failed: (message) => this.toast(message),
      gate: async (c) => devices.refusal(c.function),
      call: (c) => devices.call(c.function, c.args),
      cancelled,
      device: deviceId,
      inputs: (now) => ({ today: hostParams(now.getTime(), (ms) => -new Date(ms).getTimezoneOffset()).today, me: engineViewer({ kind: `local`, deviceId }).id ?? undefined }),
      writeId: this.ids,
    })
    return `ok` in result ? { decision: `allow`, result: { writes: result.writes.length } } : { decision: `allow`, error: result.error }
  }

  /** A `ui` effect of a committed action. */
  private effect(surfaceId: string, { op, args }: UiEffect): void {
    if (op === `setSurface`) this.host.surface(surfaceId)?.assign(String(args.path ?? `/`), args.value ?? null)
    else if (op === `toast`) this.say(String(args.message ?? ``), String(args.tone ?? `info`))
    else if (op === `navigate`) void this.navigate({ screen: args.screen, params: args.params ?? {} })
  }

  private call(name: string, args: unknown): Promise<unknown> {
    const instance = this.instance
    if (!instance) return Promise.reject(new Error(`no app`))
    const devices = this.running?.devices
    if (devices?.functions.includes(name)) {
      return devices.call(name, isObject(args) ? args : {}).catch((error: Error) => {
        this.toast(error.message)
        throw error
      })
    }
    const ids = Array.from({ length: createsOf(name, args) }, () => this.ids())
    return instance.call(name, args, ids).then((result) => this.settle(name, args, result))
  }

  /** A call's answer: its value, a refusal's toast (the call rejects), or the consent sheet (it waits for the answer). */
  private settle(name: string, args: unknown, result: CallResult): Promise<unknown> {
    if (`value` in result) return Promise.resolve(result.value)
    if (`refused` in result) {
      this.toast(result.refused.message)
      return Promise.reject(new Error(result.refused.message))
    }
    // One sheet at a time: a second ask while one shows is dismissed.
    this.pending?.settle(Promise.reject(new Error(`consentDismissed`)))
    return new Promise((resolve, reject) => {
      this.pending = { name, args, ask: result.ask, settle: (p) => p.then(resolve, reject) }
      this.paint(`consent`, result.sheet.components, result.sheet.data)
    })
  }

  private answer(answer: ConsentAnswer): void {
    const pending = this.pending
    if (!pending || !this.instance) return
    this.pending = null
    this.close(`consent`)
    // Inside the press's task: the native picker keeps the user activation.
    const result = this.instance.answerConsent(pending.name, pending.args, pending.ask, answer).then((r) => this.settle(pending.name, pending.args, r))
    pending.settle(result)
  }

  // ------------------------------------------------------------ events

  private onSend(message: ClientMessage): void {
    if (!(`action` in message)) return
    const { name, context } = message.action
    if (name === `runner.navigate`) void this.navigate({ screen: context.screen })
    else if (name === `runner.permissions`) this.paintPermissions()
    else if (name === `consent.toggle` && typeof context.scope === `string`) this.toggle(context.scope)
    else if (name === `consent.answer`) this.answer(([`allow`, `once`, `deny`, `dismiss`] as const).find((a) => a === context.answer) ?? `dismiss`)
  }

  /** `fresh` = open it anew (its Drawer closes itself); else repaint in place (a toggle). */
  private paintPermissions(fresh = true): void {
    if (!this.instance) return
    const surfaceId = this.surfaceId(`permissions`)
    if (fresh || !this.host.surface(surfaceId)) this.paint(`permissions`, this.instance.permissionsSheet())
    else this.host.receive({ version: A2UI_VERSION, updateComponents: { surfaceId, components: this.instance.permissionsSheet() } } as ServerMessage)
  }

  /** The Switch's gesture: granted → revoke, else granted. */
  private toggle(scope: string): void {
    if (!this.instance) return
    const refused = this.instance.setGrant(`consentUi`, true, scope, this.instance.grants()[scope] === `granted` ? null : `granted`)
    if (refused) this.toast(refused)
    this.paintPermissions(false)
  }

  // ------------------------------------------------------------ surfaces

  /** The live surface id of a name (`app`, `consent`, `permissions`, `toast`); the name itself until it paints. */
  surfaceId(name: string): string {
    return this.surfaces.get(name) ?? name
  }

  /** Round 9 §1.4: a fresh id, the new surface on it, then the old one goes, so it paints until the new one exists. */
  private replace(name: string, create: (surfaceId: string) => void): void {
    const old = this.surfaces.get(name)
    const surfaceId = this.host.freshSurfaceId(name)
    this.surfaces.set(name, surfaceId)
    create(surfaceId)
    if (old !== undefined) this.delete(old)
  }

  private paint(name: string, components: SurfaceComponent[], data?: Record<string, unknown>): void {
    this.replace(name, (surfaceId) => this.host.receive({ version: A2UI_VERSION, createSurface: { surfaceId, catalogId: CORE_CATALOG_ID, components, ...(data ? { dataModel: data } : {}) } } as ServerMessage))
  }

  private close(name: string): void {
    const surfaceId = this.surfaces.get(name)
    if (surfaceId === undefined) return
    this.surfaces.delete(name)
    this.delete(surfaceId)
  }

  private delete(surfaceId: string): void {
    if (this.host.surface(surfaceId)) this.host.receive({ version: A2UI_VERSION, deleteSurface: { surfaceId } } as ServerMessage)
  }

  /** The failed-action toast; it dismisses itself. */
  toast(message: string): void {
    this.showToast(runnerToast(message))
  }

  /** The app's own toast (`ui.toast`), in its tone. */
  private say(message: string, tone: string): void {
    const type = tone === `danger` ? `error` : [`success`, `warning`, `error`].includes(tone) ? tone : `info`
    this.showToast(runnerToast(message).map((c) => ({ ...c, title: message, type })))
  }

  private showToast(components: SurfaceComponent[]): void {
    this.paint(`toast`, components)
    const clear = this.options.clearTimeout ?? ((t) => clearTimeout(t as ReturnType<typeof setTimeout>))
    const set = this.options.setTimeout ?? ((fn, ms) => setTimeout(fn, ms))
    if (this.toastTimer !== null) clear(this.toastTimer)
    this.toastTimer = set(() => {
      this.toastTimer = null
      this.close(`toast`)
    }, TOAST_MS)
  }
}
