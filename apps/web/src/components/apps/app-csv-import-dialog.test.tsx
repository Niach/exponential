// #EXP-2999 (app-records.json `csvImport`): the rows an import leaves out are
// named before it runs, wherever they sit in the file, each one press away
// from its own line in the text.
import { beforeEach, describe, expect, it, vi } from "vitest"
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react"

const mocks = vi.hoisted(() => ({ batch: vi.fn() }))

vi.mock(`@/lib/trpc-client`, () => ({ trpc: { apps: { records: { batch: { mutate: mocks.batch } } } } }))
vi.mock(`@/lib/collections`, () => ({ appRecordCollection: { utils: { awaitTxId: () => Promise.resolve() } } }))
vi.mock(`@/lib/apps/record-undo`, () => ({ toastRecordUndo: vi.fn() }))

import { AppCsvImportDialog } from "./app-csv-import-dialog"

const schema = {
  type: `object`,
  properties: { name: { type: `string` }, stage: { type: `string`, enum: [`lead`, `active`] } },
  required: [`name`, `stage`],
} as never

const open = () => render(<AppCsvImportDialog appId="a1" kind="company" schema={schema} me="u1" members={null} open onOpenChange={vi.fn()} />)
const field = () => screen.getByTestId(`app-csv-text`) as HTMLTextAreaElement
const paste = (text: string) => fireEvent.change(field(), { target: { value: text } })
const card = () => screen.getByTestId(`app-csv-skipped`)

// Six clean rows first: the skipped ones are past the five-row sample.
const FILE = [`name,stage`, `A,lead`, `B,lead`, `C,lead`, `D,lead`, `E,lead`, `F,lead`, `Hooli,nosuch`, `Initrode,wrong`].join(`\r\n`)

beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn()
  vi.clearAllMocks()
  mocks.batch.mockResolvedValue({ txid: 1, ids: [], eventIds: [] })
})

describe(`AppCsvImportDialog`, () => {
  it(`shows a skipped row from beyond the sample, and the count beside Import`, () => {
    open()
    paste(FILE)
    expect(card().textContent).toContain(`Hooli`)
    expect(card().textContent).toContain(`Row 8`)
    expect(card().textContent).toContain(`stage: "nosuch" is not one of lead, active`)
    expect(screen.getByTestId(`app-csv-skipped-count`).textContent).toBe(`2 skipped`)
    expect(screen.getByTestId(`app-csv-confirm`).textContent).toBe(`Import 6 of 8`)
  })

  it(`steps through every skipped row and selects its line in the text`, () => {
    open()
    paste(FILE)
    fireEvent.click(screen.getByLabelText(`Next skipped row`))
    expect(card().textContent).toContain(`Initrode`)
    fireEvent.click(screen.getByTestId(`app-csv-edit-row`))
    expect(document.activeElement).toBe(field())
    expect(field().value.slice(field().selectionStart, field().selectionEnd)).toBe(`Initrode,wrong`)
  })

  it(`a corrected row leaves the card; the ready rows import in file order`, async () => {
    open()
    paste(FILE)
    paste(FILE.replace(`nosuch`, `active`))
    expect(card().textContent).toContain(`Initrode`)
    await act(async () => fireEvent.click(screen.getByTestId(`app-csv-confirm`)))
    await waitFor(() => expect(mocks.batch).toHaveBeenCalled())
    const writes = mocks.batch.mock.calls[0]![0].writes as { data: { name: string } }[]
    expect(writes.map((w) => w.data.name)).toEqual([`A`, `B`, `C`, `D`, `E`, `F`, `Hooli`])
  })

  it(`folds the mapping once every required field has a column`, () => {
    open()
    paste(`name,stage\nA,lead`)
    expect(document.getElementById(`app-csv-field-name`)).toBeNull()
    expect(screen.queryByTestId(`app-csv-skipped`)).toBeNull()
    paste(`title,phase\nA,lead`)
    expect(document.getElementById(`app-csv-field-name`)).not.toBeNull()
  })
})
