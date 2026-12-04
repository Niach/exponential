// #EXP-2417: writes the desktop's generated rows + store column lists
// (src/rows-rust.ts renders them). Run by `bun run generate`.

import { writeFileSync } from "node:fs"
import { join } from "node:path"
import { renderRowsRust, renderShapeColumnsRust, ROWS_RUST_PATH, SHAPE_COLUMNS_RUST_PATH } from "../src/rows-rust"

const repoRoot = join(import.meta.dir, `..`, `..`, `..`)
writeFileSync(join(repoRoot, ROWS_RUST_PATH), renderRowsRust())
writeFileSync(join(repoRoot, SHAPE_COLUMNS_RUST_PATH), renderShapeColumnsRust())
console.log(`wrote ${ROWS_RUST_PATH} + ${SHAPE_COLUMNS_RUST_PATH}`)
