/**
 * #EXP-2825: the desktop lane's screen on Linux, a hidden Xvfb of its own.
 *
 * A Linux dev machine is somebody's live desktop, so nothing of that session
 * may reach the app or the shutter:
 *
 *   - the app gets an environment built from NOTHING (`xvfbAppEnv`): its own
 *     HOME, XDG dirs and runtime dir, the private display, no Wayland socket,
 *     no session or system D-Bus, Mesa's software Vulkan instead of the GPU;
 *   - the display is an Xvfb this run started, on a number it proved its own
 *     (`/tmp/.X<N>-lock` names our child's pid), never `:0`;
 *   - the picture is taken by `scripts/lanes/capture.sh`, which refuses every
 *     display that is not a private Xvfb (#EXP-2022).
 *
 * No window manager runs there: the app's dialogs and menus sit over its main
 * window, so the shutter takes the whole display and cuts out that window's
 * rect, the picture `screencapture` gives on a Mac.
 */
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import sharp from "sharp"
import { hasCommand, killChild, run, sleep, track, type Child } from "./lib/proc.ts"
import { sessionManifestAdd } from "./lib/session-manifest.ts"
import { repoRoot } from "./paths.ts"

/** What the lane calls, with the Debian/Ubuntu package that has it. */
export const XVFB_TOOLS: Record<string, string> = {
  Xvfb: `xvfb`,
  xdotool: `xdotool`,
  xwininfo: `x11-utils`,
  xdpyinfo: `x11-utils`,
  import: `imagemagick`,
  identify: `imagemagick`,
}

/** The app paints at 2x, as on the Mac: `1440x900` is a 2880x1800 picture. */
export const XVFB_SCALE = 2
/** Room around the window, so the parked pointer never hovers it. */
const XVFB_SCREEN = `3040x1960x24`
/** Far above the numbers a person's session or Xwayland takes. */
const FIRST_DISPLAY = 190
const DISPLAY_TRIES = 60
const START_TIMEOUT_MS = 15_000

const VULKAN_ICDS = `/usr/share/vulkan/icd.d`
const MESA_EGL = `/usr/share/glvnd/egl_vendor.d/50_mesa.json`

/** Mesa's software Vulkan driver (`lvp_icd.json`, `lvp_icd.x86_64.json`). */
export function softwareVulkan(dir: string = VULKAN_ICDS): string | null {
  try {
    const name = readdirSync(dir).filter((file) => /^lvp_icd.*\.json$/.test(file)).sort()[0]
    return name ? join(dir, name) : null
  } catch {
    return null
  }
}

/** Everything this machine lacks for the lane, as one message; null = ready. */
export async function xvfbMissing(
  has: (tool: string) => Promise<boolean> = hasCommand,
  vulkan: string | null = softwareVulkan()
): Promise<string | null> {
  const missing: string[] = []
  for (const [tool, pkg] of Object.entries(XVFB_TOOLS)) {
    if (!(await has(tool))) missing.push(`${tool} (${pkg})`)
  }
  if (!vulkan) missing.push(`Mesa's software Vulkan driver (mesa-vulkan-drivers)`)
  return missing.length > 0 ? `desktop captures on Linux need ${missing.join(`, `)}` : null
}

/** The caller's variables the app keeps. Everything else is the person's. */
const KEPT_ENV = [`PATH`, `LANG`, `TMPDIR`, `TZ`, `EXP_UPDATE_API`, `EXP_DEV_APPEARANCE`, `RUST_LOG`, `RUST_BACKTRACE`]

/** The app's whole base environment on `display`, its dirs under `rig`. */
export function xvfbAppEnv(
  caller: Record<string, string | undefined>,
  display: string,
  rig: string,
  vulkan: string | null = softwareVulkan()
): Record<string, string> {
  const env: Record<string, string> = {}
  for (const name of KEPT_ENV) {
    const value = caller[name]
    if (value) env[name] = value
  }
  const home = join(rig, `home`)
  const run = join(rig, `run`)
  // A path nothing listens on: libdbus and zbus would otherwise look for a
  // bus themselves.
  const noBus = `unix:path=${join(run, `no-bus`)}`
  return {
    ...env,
    HOME: home,
    XDG_CONFIG_HOME: join(home, `.config`),
    XDG_DATA_HOME: join(home, `.local/share`),
    XDG_STATE_HOME: join(home, `.local/state`),
    XDG_CACHE_HOME: join(home, `.cache`),
    XDG_RUNTIME_DIR: run,
    XDG_SESSION_TYPE: `x11`,
    DBUS_SESSION_BUS_ADDRESS: noBus,
    DBUS_SYSTEM_BUS_ADDRESS: noBus,
    DISPLAY: display,
    GPUI_X11_SCALE_FACTOR: String(XVFB_SCALE),
    CUDA_VISIBLE_DEVICES: ``,
    ...(vulkan ? { VK_ICD_FILENAMES: vulkan, VK_DRIVER_FILES: vulkan } : {}),
    ...(existsSync(MESA_EGL) ? { __EGL_VENDOR_LIBRARY_FILENAMES: MESA_EGL } : {}),
  }
}

export interface XWindow {
  id: string
  x: number
  y: number
  width: number
  height: number
}

/** `xwininfo -id <id>`'s rect, undefined when it is no mapped window. */
export function parseXwininfo(id: string, text: string): XWindow | undefined {
  const number = (label: string): number => Number.parseInt(new RegExp(`${label}:\\s*(-?\\d+)`).exec(text)?.[1] ?? ``, 10)
  const window = {
    id,
    x: number(`Absolute upper-left X`),
    y: number(`Absolute upper-left Y`),
    width: number(`Width`),
    height: number(`Height`),
  }
  if (!/Map State:\s*IsViewable/.test(text)) return undefined
  return [window.x, window.y, window.width, window.height].every(Number.isFinite) ? window : undefined
}

/** The app's main window: the largest one (dialogs and menus are smaller). */
export function mainWindow(windows: readonly XWindow[]): XWindow | undefined {
  return windows
    .filter((window) => window.width >= 200 && window.height >= 200)
    .sort((a, b) => b.width * b.height - a.width * a.height)[0]
}

/** One running Xvfb with the dirs of the app that runs in it. */
export class XvfbScreen {
  private constructor(
    readonly display: string,
    readonly rig: string,
    private readonly server: Child
  ) {}

  static async start(): Promise<XvfbScreen> {
    const rig = mkdtempSync(join(tmpdir(), `exp-shots-xvfb-`))
    sessionManifestAdd(`dir`, rig)
    mkdirSync(join(rig, `home`))
    mkdirSync(join(rig, `run`))
    chmodSync(join(rig, `run`), 0o700)
    try {
      for (let n = FIRST_DISPLAY; n < FIRST_DISPLAY + DISPLAY_TRIES; n++) {
        if (existsSync(`/tmp/.X${n}-lock`) || existsSync(`/tmp/.X11-unix/X${n}`)) continue
        const server = track(
          Bun.spawn({
            cmd: [`Xvfb`, `:${n}`, `-screen`, `0`, XVFB_SCREEN, `-nolisten`, `tcp`],
            env: { PATH: process.env.PATH ?? `/usr/bin:/bin` },
            stdout: `ignore`,
            stderr: `ignore`,
            stdin: `ignore`,
          })
        )
        if (await answers(n, server)) {
          const screen = new XvfbScreen(`:${n}`, rig, server)
          // The pointer starts in the middle: a list opening under it would
          // take the row there as hovered and keep it selected.
          await screen.parkPointer()
          return screen
        }
        // Another server took the number first, or this one never came up.
        killChild(server)
        await server.exited
      }
      throw new Error(`no Xvfb came up on :${FIRST_DISPLAY} to :${FIRST_DISPLAY + DISPLAY_TRIES - 1}`)
    } catch (error) {
      rmSync(rig, { recursive: true, force: true })
      throw error
    }
  }

  appEnv(): Record<string, string> {
    return xvfbAppEnv(process.env, this.display, this.rig)
  }

  /** The prompt for a machine without zsh (the Mac's is in `ZDOTDIR`). */
  writeBashPrompt(prompt: string): void {
    const rc = `PS1=${JSON.stringify(prompt)}\n`
    for (const name of [`.bashrc`, `.bash_profile`]) writeFileSync(join(this.rig, `home`, name), rc)
    // Ubuntu's bash.bashrc prints its sudo hint into a home without this.
    writeFileSync(join(this.rig, `home`, `.hushlogin`), ``)
  }

  /** `pid`'s windows, bottom to top. */
  private async windows(pid: number): Promise<XWindow[]> {
    const found = await this.x([`xdotool`, `search`, `--onlyvisible`, `--pid`, String(pid)])
    const windows: XWindow[] = []
    for (const id of found.stdout.split(`\n`).map((line) => line.trim()).filter((line) => /^\d+$/.test(line))) {
      const window = parseXwininfo(id, (await this.x([`xwininfo`, `-id`, id])).stdout)
      if (window) windows.push(window)
    }
    return windows
  }

  async windowRect(pid: number): Promise<string | undefined> {
    const main = mainWindow(await this.windows(pid))
    return main && `${main.x},${main.y},${main.width},${main.height}`
  }

  /** Focus the app's topmost window: no window manager does it here. */
  async raise(pid: number): Promise<void> {
    const top = (await this.windows(pid)).filter((window) => window.width > 1 && window.height > 1).at(-1)
    if (!top) return
    const focused = await this.x([`xdotool`, `getwindowfocus`])
    if (focused.stdout.trim() !== top.id) await this.x([`xdotool`, `windowfocus`, top.id])
  }

  async parkPointer(): Promise<void> {
    const [width, height] = XVFB_SCREEN.split(`x`).map(Number) as [number, number]
    await this.x([`xdotool`, `mousemove`, String(width - 2), String(height - 2)])
  }

  /** The display, cut to `rect` (what lies over the window included). */
  async shoot(rect: string, out: string): Promise<void> {
    const full = join(this.rig, `screen.png`)
    rmSync(full, { force: true })
    const shot = await run({ cmd: [join(repoRoot(), `scripts/lanes/capture.sh`), this.display, full], timeoutMs: 60_000 })
    if (shot.code !== 0 || !existsSync(full)) {
      throw new Error(`capture.sh exited ${shot.code}: ${shot.stderr.trim()}`)
    }
    const [left, top, width, height] = rect.split(`,`).map(Number) as [number, number, number, number]
    await sharp(readFileSync(full)).extract({ left, top, width, height }).flatten({ background: `#000000` }).png().toFile(out)
  }

  async stop(): Promise<void> {
    killChild(this.server)
    await Promise.race([this.server.exited, sleep(5_000)])
    rmSync(this.rig, { recursive: true, force: true })
  }

  /** One X client on OUR display, never the caller's. */
  private x(cmd: string[]) {
    return run({ cmd, env: { DISPLAY: this.display, WAYLAND_DISPLAY: undefined, XAUTHORITY: undefined }, timeoutMs: 10_000 })
  }
}

/** Our own Xvfb serves `:n`: the lock holds its pid and it takes clients. */
async function answers(n: number, server: Child): Promise<boolean> {
  const deadline = Date.now() + START_TIMEOUT_MS
  while (Date.now() < deadline && server.exitCode === null) {
    let holder = ``
    try {
      holder = readFileSync(`/tmp/.X${n}-lock`, `utf8`).trim()
    } catch {}
    if (holder === String(server.pid)) {
      const info = await run({
        cmd: [`xdpyinfo`, `-display`, `:${n}`],
        env: { DISPLAY: undefined, WAYLAND_DISPLAY: undefined, XAUTHORITY: undefined },
        timeoutMs: 5_000,
      })
      if (info.code === 0) return true
    }
    await sleep(100)
  }
  return false
}
