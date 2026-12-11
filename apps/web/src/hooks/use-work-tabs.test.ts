// #EXP-2707: the work tabs' store reads the v5 blob only; the old per-team
// v3 blobs and the v4 blob are neither merged nor removed.
import { describe, expect, it } from "vitest"
import { WORK_TABS_STORAGE_KEY } from "@/lib/work-tabs"
import { updateWorkTabs } from "@/hooks/use-work-tabs"

describe(`the work tabs' store`, () => {
  it(`no longer reads the legacy v3/v4 keys`, () => {
    const v3 = `exp:work-tabs:v3:t1`
    const v4 = `exp:work-tabs:v4`
    window.sessionStorage.setItem(v3, JSON.stringify({ tabs: [{ kind: `issue`, issueId: `i1`, from: null }] }))
    window.sessionStorage.setItem(v4, JSON.stringify({ tabs: [{ kind: `page`, page: `chats`, from: null }] }))
    let seen: unknown = null
    updateWorkTabs((state) => {
      seen = state
      return state
    })
    expect(seen).toEqual({ tabs: [] })
    expect(window.sessionStorage.getItem(WORK_TABS_STORAGE_KEY)).toBeNull()
    expect(window.sessionStorage.getItem(v3)).not.toBeNull()
    expect(window.sessionStorage.getItem(v4)).not.toBeNull()
  })
})
