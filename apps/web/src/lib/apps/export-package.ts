// #VAPP-327: the package an app file carries (fixtures/app-export.json: the
// HEAD package as synced): the head format 7 envelope (`express_draft`, else
// the published `express`) whenever the app has one; an app with no format
// 7 version exports its format 6 head as before. Its records keep their
// stored kinds: an import of the envelope stores them PascalCase.
type ExportRow = { expressDraft?: unknown; express?: unknown; draftPackage?: unknown; package?: unknown }

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

export function exportPackage(row: ExportRow): Record<string, unknown> | null {
  for (const pkg of [row.expressDraft, row.express, row.draftPackage, row.package]) if (isObject(pkg)) return pkg
  return null
}
