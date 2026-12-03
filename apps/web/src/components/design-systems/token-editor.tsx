import { useEffect, useMemo, useState } from "react"
import { builtinTheme } from "@exponential_app/eui"
import {
  DESIGN_SYSTEM_DEFAULT_MODE,
  DESIGN_SYSTEM_PAGES_COPY as COPY,
  DESIGN_SYSTEM_TOKEN_GROUPS,
  fieldOptions,
  fieldValue,
  normalizeHex,
  setField,
  type DesignSystemMode,
  type TokenField,
} from "@exp/domain-contract/design-system-pages"
import { DESIGN_SYSTEMS, type DesignSystemDocument } from "@exp/domain-contract/design-systems"
import {
  BARE_FIELD_CLASS,
  Button,
  FieldError,
  GlassGroup,
  GlassSectionHeader,
  Input,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@exp/ui"
import { ModeSwitch } from "./specimen"

// #EXP-2329 (fixtures/design-system-pages.json THE TOKEN EDITOR): the
// `tokenGroups` in order, each a group of label + control rows; a field's
// value = the document's (`fieldValue`) else the BASE theme's; an edit =
// `setField` (clamped, pruned), Reset = `setField(…, null)`.

/** The base theme's values in the document's shape (the controls' fallback). */
function baseDocument(extendsId: string) {
  const known = (DESIGN_SYSTEMS.builtinThemes as string[]).includes(extendsId) ? extendsId : DESIGN_SYSTEMS.defaultTheme
  const base = builtinTheme(known)
  return {
    theme: { extends: known, modes: base.modes, tokens: base.tokens },
    density: `default`,
    icons: DESIGN_SYSTEMS.emptyDocument.icons,
  }
}

export function TokenEditor({
  document,
  onChange,
}: {
  document: DesignSystemDocument
  onChange: (next: DesignSystemDocument) => void
}) {
  const [mode, setMode] = useState<DesignSystemMode>(DESIGN_SYSTEM_DEFAULT_MODE)
  const base = useMemo(() => baseDocument(document.theme.extends), [document.theme.extends])
  return (
    <div className="flex flex-col gap-5" data-testid="design-system-tokens">
      {DESIGN_SYSTEM_TOKEN_GROUPS.map((group) => (
        <section key={group.id} className="flex flex-col gap-2">
          <GlassSectionHeader
            label={(COPY.tokenGroups as Record<string, string>)[group.id] ?? group.id}
            trailing={group.modeSwitch ? <ModeSwitch mode={mode} onChange={setMode} /> : undefined}
          />
          <GlassGroup>
            {group.fields.map((field) => (
              <TokenRow
                key={`${field.path}:${mode}`}
                field={field}
                mode={mode}
                value={fieldValue(document, field.path, mode)}
                fallback={fieldValue(base, field.path, mode)}
                onChange={(value) => onChange(setField(document, field.path, mode, value))}
              />
            ))}
          </GlassGroup>
        </section>
      ))}
    </div>
  )
}

function TokenRow({
  field,
  mode,
  value,
  fallback,
  onChange,
}: {
  field: TokenField
  mode: DesignSystemMode
  value: unknown
  fallback: unknown
  onChange: (value: unknown) => void
}) {
  const shown = value ?? fallback
  const resettable = field.resettable !== false && value !== null
  return (
    <div className="flex flex-col gap-1 px-4 py-2.5" data-testid="design-system-token" data-path={field.path.replace(`{mode}`, mode)}>
      <div className="flex min-h-9 items-center gap-3">
        <span className="min-w-0 flex-1 truncate text-sm">{field.label}</span>
        {field.kind === `select` ? (
          <Select value={typeof shown === `string` ? shown : ``} onValueChange={onChange}>
            <SelectTrigger className="min-w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {fieldOptions(field).map((option) => (
                <SelectItem key={option} value={option}>
                  {option}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : field.kind === `color` ? (
          <ColorField value={typeof shown === `string` ? shown : ``} onCommit={onChange} />
        ) : (
          <NumberInput field={field} value={typeof shown === `number` ? shown : null} onCommit={onChange} />
        )}
        {resettable ? (
          <Button size="sm" variant="ghost" onClick={() => onChange(null)}>
            {COPY.reset}
          </Button>
        ) : (
          <span className="w-[3.25rem] shrink-0" aria-hidden />
        )}
      </div>
    </div>
  )
}

/** A colour row: the swatch + the mono hex (`normalizeHex` on commit). */
function ColorField({ value, onCommit }: { value: string; onCommit: (value: string) => void }) {
  const [text, setText] = useState(value)
  const [invalid, setInvalid] = useState(false)
  useEffect(() => {
    setText(value)
    setInvalid(false)
  }, [value])
  const commit = () => {
    if (text === value) return
    const hex = normalizeHex(text)
    if (hex) {
      setInvalid(false)
      onCommit(hex)
    } else setInvalid(true)
  }
  return (
    <div className="flex flex-col items-end gap-1">
      <div className="flex items-center gap-2">
        <span className="size-5 shrink-0 rounded-full border border-glass-stroke" style={{ backgroundColor: value || `transparent` }} />
        <Input
          value={text}
          onChange={(event) => setText(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => event.key === `Enter` && commit()}
          aria-invalid={invalid || undefined}
          className={`${BARE_FIELD_CLASS} w-24 font-mono text-sm`}
          spellCheck={false}
        />
      </div>
      {invalid && <FieldError>{COPY.colorInvalid}</FieldError>}
    </div>
  )
}

/** A number row: typed numbers apply on commit (clamped by `setField`). */
function NumberInput({ field, value, onCommit }: { field: TokenField; value: number | null; onCommit: (value: number) => void }) {
  const [text, setText] = useState(value === null ? `` : String(value))
  useEffect(() => setText(value === null ? `` : String(value)), [value])
  const commit = () => {
    const n = Number(text)
    if (text.trim() === `` || !Number.isFinite(n)) {
      setText(value === null ? `` : String(value))
      return
    }
    if (n !== value) onCommit(n)
  }
  return (
    <div className="flex items-center gap-1">
      <Input
        type="number"
        value={text}
        min={field.min}
        max={field.max}
        step={field.step}
        onChange={(event) => setText(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => event.key === `Enter` && commit()}
        className={`${BARE_FIELD_CLASS} w-20 text-right tabular-nums`}
      />
      {field.unit && <span className="w-5 text-xs text-muted-foreground">{field.unit}</span>}
    </div>
  )
}
