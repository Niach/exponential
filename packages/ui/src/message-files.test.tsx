import { act, fireEvent, render, screen, waitFor } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import type { ChatFile } from "@exp/domain-contract/session-tree"
import { setAttachmentSource, type AttachmentInfo, type AttachmentSource } from "./attachment-slot"
import { AttachmentImage } from "./attachment-source"
import { AttachmentFileLink, AttachmentThumb } from "./attachment-thumb"
import { ImagePreviewDialog } from "./image-preview-dialog"
import { MessageFiles } from "./message-files"
import { MessageBubble } from "./user-message-bubble"

// #EXP-2969: how a chat shows the files of an encrypted message.

const PICTURE: ChatFile = { id: `p`, name: `photo.png`, display: `picture`, gone: false, width: 640, height: 480 }
const PDF: ChatFile = { id: `d`, name: `report.pdf`, display: `download`, gone: false }
const CLIP: ChatFile = { id: `v`, name: `clip.mp4`, display: `video`, gone: false }

let known: Map<string, AttachmentInfo>
let listeners: Set<() => void>
let release: ReturnType<typeof vi.fn<() => void>>
let source: { [K in keyof AttachmentSource]: ReturnType<typeof vi.fn<AttachmentSource[K]>> }

beforeEach(() => {
  known = new Map([PICTURE, PDF, CLIP].map((file) => [`/api/attachments/${file.id}`, file]))
  listeners = new Set()
  release = vi.fn<() => void>()
  source = {
    subscribe: vi.fn((listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    }),
    info: vi.fn((src) => known.get(src) ?? null),
    open: vi.fn((src) => ({ url: Promise.resolve(`blob:${src}`), release })),
    blob: vi.fn(() => null),
    download: vi.fn(async () => {}),
    lookup: vi.fn(() => null),
    failed: vi.fn(),
  }
  setAttachmentSource(source)
})
afterEach(() => setAttachmentSource(null))

describe(`MessageFiles`, () => {
  it(`draws a picture from its opened address, held while it is mounted`, async () => {
    const { container, unmount } = render(<MessageFiles files={[PICTURE]} />)
    expect(container.querySelector(`img`)).toBeNull()
    expect(container.querySelector(`[aria-busy="true"]`)).not.toBeNull()
    await waitFor(() => expect(container.querySelector(`img`)!.getAttribute(`src`)).toBe(`blob:/api/attachments/p`))
    expect(release).not.toHaveBeenCalled()
    unmount()
    expect(release).toHaveBeenCalledTimes(1)
  })

  it(`a picture that cannot be opened says so`, async () => {
    source.open.mockReturnValue({ url: Promise.reject(new Error(`refused`)), release })
    render(<MessageFiles files={[PICTURE]} />)
    expect(await screen.findByText(`Image unavailable: photo.png`)).toBeTruthy()
  })

  it(`any other type is a button that downloads: no link, no tab`, async () => {
    const { container } = render(<MessageFiles files={[PDF]} />)
    fireEvent.click(screen.getByRole(`button`, { name: `Download report.pdf` }))
    expect(source.download).toHaveBeenCalledWith(`/api/attachments/d`)
    expect(container.querySelector(`a`)).toBeNull()
    expect(source.open).not.toHaveBeenCalled()
    source.download.mockRejectedValueOnce(new Error(`refused`))
    await waitFor(() => expect((screen.getByRole(`button`) as HTMLButtonElement).disabled).toBe(false))
    fireEvent.click(screen.getByRole(`button`))
    await waitFor(() => expect(source.failed).toHaveBeenCalledTimes(1))
  })

  it(`a video plays in the viewer, in a video element`, async () => {
    render(<MessageFiles files={[CLIP]} />)
    fireEvent.click(screen.getByRole(`button`, { name: `Open clip.mp4` }))
    await waitFor(() => expect(document.querySelector(`video`)!.getAttribute(`src`)).toBe(`blob:/api/attachments/v`))
  })

  it(`files no longer stored are named as such and never asked for`, () => {
    known.clear()
    render(<MessageFiles files={[{ ...PICTURE, gone: true }, { ...PDF, gone: true }]} />)
    expect(screen.getByText(`Image unavailable: photo.png`)).toBeTruthy()
    expect(screen.getByText(`report.pdf`)).toBeTruthy()
    expect(screen.getByText(`This file is no longer available.`)).toBeTruthy()
    expect(screen.queryByRole(`button`)).toBeNull()
    expect(source.open).not.toHaveBeenCalled()
  })

  it(`files that cannot be opened leave the text and the one line`, () => {
    render(<MessageBubble side="out" text="Here they are" attachments={<MessageFiles refused />} />)
    expect(screen.getByText(`Here they are`)).toBeTruthy()
    expect(screen.getByTestId(`files-refused`).textContent).toBe(`The files of this message can't be opened.`)
  })
})

describe(`an attachment the source does not know`, () => {
  it(`loads and links as before`, () => {
    const { container } = render(
      <>
        <AttachmentThumb src="/api/attachments/x" size="inline" />
        <AttachmentFileLink href="/api/attachments/y" name="notes.txt" />
      </>
    )
    expect(container.querySelector(`img`)!.getAttribute(`src`)).toBe(`/api/attachments/x`)
    const link = container.querySelector(`a`)!
    expect([link.getAttribute(`href`), link.target]).toEqual([`/api/attachments/y`, `_blank`])
    expect(source.open).not.toHaveBeenCalled()
  })

  it(`is looked for by its id once its picture does not load`, async () => {
    source.lookup.mockImplementation((src) => {
      known.set(src, PICTURE)
      return Promise.resolve(true)
    })
    const lost = vi.fn()
    const { container } = render(<AttachmentImage src="/api/attachments/late" onError={lost} />)
    fireEvent.error(container.querySelector(`img`)!)
    await act(async () => listeners.forEach((listener) => listener()))
    await waitFor(() => expect(container.querySelector(`img`)!.getAttribute(`src`)).toBe(`blob:/api/attachments/late`))
    expect(lost).not.toHaveBeenCalled()
  })
})

describe(`kinds`, () => {
  it(`a download never reaches an image element, wherever an embed names it`, () => {
    const { container } = render(<AttachmentThumb src="/api/attachments/d" size="inline" />)
    expect(container.querySelector(`img`)).toBeNull()
    expect(screen.getByRole(`button`, { name: `Download report.pdf` })).toBeTruthy()
    render(<ImagePreviewDialog open onOpenChange={() => {}} src="/api/attachments/d" label="report.pdf" />)
    expect(screen.getByText(`Image unavailable: report.pdf`)).toBeTruthy()
    expect(source.open).not.toHaveBeenCalled()
  })
})
