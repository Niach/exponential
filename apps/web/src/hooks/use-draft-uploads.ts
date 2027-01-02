import { useEffect, useRef, useState } from "react"
import { dismissUploadToast, uploadableFiles, uploadEach, uploadFailedToast } from "@/lib/upload-failures"

// #EXP-3045: the New issue page's uploads. They run as the files are picked;
// one that fails stays on the page (a Files row) until it landed or the
// person removes it, and no issue is created meanwhile.

export interface DraftUpload {
  key: string
  file: File
  /** Where it goes once it landed: the text, or the Files section. */
  kind: `image` | `media` | `file`
  asFile: boolean
}

export function useDraftUploads({
  upload,
  beginUpload,
  endUpload,
}: {
  /** Uploads one file and puts it where it belongs. */
  upload: (item: DraftUpload) => Promise<void>
  beginUpload: () => void
  endUpload: () => void
}) {
  const [failed, setFailedState] = useState<DraftUpload[]>([])
  const failedRef = useRef(failed)
  const setFailed = (next: DraftUpload[]) => {
    failedRef.current = next
    setFailedState(next)
  }
  const uploadRef = useRef(upload)
  uploadRef.current = upload
  const toastRef = useRef<string | number | null>(null)
  const settling = useRef<Promise<boolean> | null>(null)
  /** Picks uploading right now. */
  const adding = useRef(new Set<Promise<void>>())
  const [uploading, setUploading] = useState(false)

  const run = async (items: readonly DraftUpload[]) => {
    beginUpload()
    try {
      return await uploadEach(items, (item) => uploadRef.current(item))
    } finally {
      endUpload()
    }
  }

  const add = async (files: readonly File[], kind: DraftUpload[`kind`], asFile = false) => {
    const items = uploadableFiles(files).map((file) => ({ key: crypto.randomUUID(), file, kind, asFile }))
    if (items.length === 0) return
    const task = uploadPicks(items)
    adding.current.add(task)
    setUploading(true)
    try {
      await task
    } finally {
      adding.current.delete(task)
      setUploading(adding.current.size > 0)
    }
  }

  const uploadPicks = async (items: readonly DraftUpload[]) => {
    const failures = await run(items)
    if (failures.length === 0) return
    setFailed([...failedRef.current, ...failures.map(({ item }) => item)])
    uploadFailedToast(
      failures.map(({ item, error }) => ({ file: item.file, error })),
      { slot: toastRef, retry: () => void settle() }
    )
  }

  /** Uploads what failed once more; true = nothing is left behind. */
  const settle = (retry: () => void = () => void settle()): Promise<boolean> => {
    if (settling.current) return settling.current
    const items = failedRef.current
    if (items.length === 0) return Promise.resolve(true)
    settling.current = run(items)
      .then((failures) => {
        const still = new Set(failures.map(({ item }) => item.key))
        const tried = new Set(items.map((item) => item.key))
        setFailed(failedRef.current.filter((item) => !tried.has(item.key) || still.has(item.key)))
        uploadFailedToast(
          failures.map(({ item, error }) => ({ file: item.file, error })),
          { slot: toastRef, retry }
        )
        if (failures.length === 0) dismissUploadToast(toastRef)
        return failedRef.current.length === 0
      })
      .finally(() => {
        settling.current = null
      })
    return settling.current
  }

  /** Before the page is left: waits for what still uploads, then `settle`.
   *  One that failed meanwhile is named already: it is not tried at once. */
  const finish = async (): Promise<boolean> => {
    const known = new Set(failedRef.current.map((item) => item.key))
    while (adding.current.size > 0) await Promise.all(adding.current)
    if (failedRef.current.some((item) => !known.has(item.key))) return false
    return settle()
  }

  const remove = (key: string) => {
    setFailed(failedRef.current.filter((item) => item.key !== key))
    if (failedRef.current.length === 0) dismissUploadToast(toastRef)
  }

  useEffect(() => () => dismissUploadToast(toastRef), [])

  return { failed, uploading, add, settle, finish, remove }
}
