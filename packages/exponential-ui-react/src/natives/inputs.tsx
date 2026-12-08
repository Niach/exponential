// VAPP-87 + round 1: the form controls. Text inputs are HOST-OWNED
// (`useHostOwnedValue`: local state, debounced `change` with a revision,
// `commit` on blur/Enter, echoes applied only when idle and acknowledged);
// the rest are controlled from the resolved prop with a local mirror
// (`useBoundState`: a bound prop is written through to the data model and
// `change` fires). Every named control speaks the Form protocol
// (`useField`: all failing checks under the field, `<id>.error` linked by
// aria-describedby, the `invalid` recipe state, Enter submits the Form).

import { useEffect, useId, useMemo, useRef, useState, type ChangeEvent, type DragEvent, type KeyboardEvent } from "react"
import { Checkbox as CheckboxPrimitive, RadioGroup as RadioPrimitive, Slider as SliderPrimitive, Switch as SwitchPrimitive } from "radix-ui"
import { resolveContextOf, useSurfaceContext } from "../context"
import { boundPath, composerDrop, composerMenuKey, composerPaste, dragHasFiles, hostPath, resolveVisible, switchTravel } from "@exponential_app/eui/web"
import { FieldErrors, joinIds, useField } from "../form"
import { CHROME, IconGlyph } from "../icons"
import { useHostOwnedValue, useWriteEpoch } from "../inputs"
import type { NativeProps } from "../node-view"
import { mergeStyle } from "../node-view"
import { useBoundState } from "./bound"
import { bool, BuiltinIcon, num, str, useParts, TextPart, objects } from "./shared"
import type { SurfaceInputEvent } from "../host"
import { parseLocaleNumber } from "@exponential_app/eui/web"
import { checkboxPress } from "@exponential_app/eui"

export function useInputSender(node: NativeProps[`node`], scope: string, prop: string, domId: string = node.id) {
  const ctx = useSurfaceContext()
  const path = boundPath(node.props, prop, scope)
  const name = str(node.props.name, node.id)
  const send = useMemo(
    () => (value: unknown, revision: number, kind: `change` | `commit`) => {
      const e: SurfaceInputEvent = { surfaceId: ctx.surfaceId, componentId: domId, name, path: hostPath(path), value, revision, kind }
      return ctx.host.onInput?.(e)
    },
    [ctx.surfaceId, ctx.host, domId, name, path]
  )
  const writeLocal = useMemo(() => (path ? (value: unknown) => ctx.setData(path, value) : undefined), [path, ctx])
  return { send, writeLocal, path, name }
}

export function InputNative(p: NativeProps) {
  return <TextFieldNative {...p} multiline={false} />
}
export function TextareaNative(p: NativeProps) {
  return <TextFieldNative {...p} multiline />
}

/** Textarea autosize (contract §3): from `rows` lines up to `maxRows`, then
 *  it scrolls. */
function autosize(el: HTMLTextAreaElement, rows: number, maxRows: number | null) {
  const cs = getComputedStyle(el)
  const lh = parseFloat(cs.lineHeight) || parseFloat(cs.fontSize) * 1.4 || 20
  const pad = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0) + (parseFloat(cs.borderTopWidth) || 0) + (parseFloat(cs.borderBottomWidth) || 0)
  const min = rows * lh + pad
  const max = maxRows ? maxRows * lh + pad : Infinity
  el.style.height = `auto`
  const h = Math.min(max, Math.max(min, el.scrollHeight + (parseFloat(cs.borderTopWidth) || 0) + (parseFloat(cs.borderBottomWidth) || 0)))
  el.style.height = `${h}px`
  el.style.overflowY = el.scrollHeight > h ? `auto` : `hidden`
}

function TextFieldNative({ node, props, rootProps, emit, scope, domId, multiline }: NativeProps & { multiline: boolean }) {
  const part = useParts(node, props)
  const ctx = useSurfaceContext()
  const id = useId()
  const { send, writeLocal } = useInputSender(node, scope, `value`, domId)
  const external = str(props.value)
  const epoch = useWriteEpoch(ctx)
  const field = useHostOwnedValue<string>({ external, send, writeLocal, epoch })
  const focusRef = useRef<HTMLInputElement | HTMLTextAreaElement | null>(null)
  const f = useField({ node, domId, props, value: field.value, focusRef })
  const disabled = bool(props.disabled) || Boolean(f.form?.disabled)
  const label = str(props.label)
  const placeholder = str(props.placeholder)
  const description = str(props.description)
  const rows = Math.max(1, num(props.rows, 3))
  const maxRows = props.maxRows === undefined ? null : Math.max(rows, num(props.maxRows, rows))
  const auto = multiline && bool(props.autosize)
  useEffect(() => {
    if (auto && focusRef.current) autosize(focusRef.current as HTMLTextAreaElement, rows, maxRows)
  }, [auto, field.value, rows, maxRows])
  const shared = {
    id,
    name: str(props.name, node.id),
    value: field.value,
    placeholder: placeholder || undefined,
    disabled,
    "aria-invalid": f.invalid ? true : undefined,
    "aria-describedby": joinIds(description && `${id}-d`, f.describedBy),
    onFocus: () => {
      field.onFocus()
      void emit(`focus`)
    },
    onBlur: () => {
      field.onBlur()
      f.touch()
      void emit(`blur`)
    },
    onChange: (e: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      field.edit(e.target.value)
      f.change(e.target.value)
      void emit(`change`, { value: e.target.value, revision: field.revision + 1 }, { value: e.target.value })
    },
  }
  const fieldStates = [disabled && `disabled`, field.focused && `focus`, f.invalid && `invalid`] as const
  // #EXP-1629: a `row` Input IS a Group row: the `field` part is a <label>
  // wrapping the leading `label` part and the bare, end-aligned input (the
  // label span stays its accessible name; a click anywhere focuses it).
  const row = !multiline && str(props.variant) === `row`
  // #EXP-1629: a `bare`/`code` Input and a `row`/`code` Textarea draw no
  // label (the field inside a Group row): it stays the accessible name.
  const unlabelled = !row && str(props.variant, `field`) !== `field`
  const named = unlabelled && label ? { "aria-label": label } : {}
  // #EXP-2549: a `search` Input's `field` part is the box (the core's field
  // leaf): the `Input.search` glyph (its `icon` part) leads, then the bare
  // input; a press in the box focuses the input.
  const search = !multiline && !row && str(props.variant) !== `code` && str(props.type) === `search`
  void ctx
  const input = (attrs: Record<string, unknown>) => (
    <input
      ref={focusRef as React.Ref<HTMLInputElement>}
      {...attrs}
      {...shared}
      type={str(props.type, `text`)}
      onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => {
        if (e.key === `Enter`) {
          e.preventDefault()
          field.commit()
          void emit(`submit`, { value: field.value })
          f.submit()
        }
      }}
    />
  )
  return (
    <div {...(rootProps as Record<string, unknown>)} data-pending={field.pending ? `true` : undefined} data-revision={field.revision}>
      {row || unlabelled ? null : <TextPart part={part(`label`)} text={label} as="label" htmlFor={id} />}
      {multiline ? (
        <textarea ref={focusRef as React.Ref<HTMLTextAreaElement>} {...(part(`field`, ...fieldStates) as Record<string, string>)} {...named} {...shared} rows={rows} data-autosize={auto ? `true` : undefined} />
      ) : row ? (
        <label {...(part(`field`, ...fieldStates) as Record<string, string>)} htmlFor={id}>
          <TextPart part={part(`label`)} text={label} id={`${id}-l`} />
          {input({ className: `xui-Input-rowfield`, "aria-labelledby": label ? `${id}-l` : undefined })}
        </label>
      ) : search ? (
        <div
          {...(part(`field`, ...fieldStates) as Record<string, string>)}
          onMouseDown={(e) => {
            if (e.target === focusRef.current) return
            e.preventDefault()
            focusRef.current?.focus()
          }}
        >
          <BuiltinIcon slot="Input.search" part={part(`icon`)} />
          {input({ className: `xui-Input-searchfield`, ...named })}
        </div>
      ) : (
        input({ ...(part(`field`, ...fieldStates) as Record<string, unknown>), ...named })
      )}
      <TextPart part={part(`description`)} text={description} id={`${id}-d`} />
      <FieldErrors part={part} field={f} />
    </div>
  )
}

// ---------------------------------------------------------------------------
// NumberField
// ---------------------------------------------------------------------------

const decimalsOf = (n: number) => {
  const s = String(n)
  const i = s.indexOf(`.`)
  return i < 0 ? 0 : s.length - i - 1
}

export function NumberFieldNative({ node, props, rootProps, emit, scope, domId }: NativeProps) {
  const ctx = useSurfaceContext()
  const part = useParts(node, props)
  const id = useId()
  const min = props.min === undefined ? null : num(props.min)
  const max = props.max === undefined ? null : num(props.max)
  const step = num(props.step, 1) || 1
  const precision = props.precision === undefined ? decimalsOf(step) : Math.max(0, num(props.precision))
  const external = props.value === undefined || props.value === null || props.value === `` ? null : num(props.value)
  const [value, setValue] = useBoundState<number | null>(node, scope, `value`, external)
  const [text, setText] = useState<string | null>(null)
  const focusRef = useRef<HTMLInputElement | null>(null)
  // VAPP-208: focus selects the seeded value, so typing replaces it. Selected
  // once the raw text is in; a press selects again on release, because the
  // press itself places the caret after focus (a drag keeps its own range).
  const selectNext = useRef(false)
  const pressFocused = useRef(false)
  useEffect(() => {
    if (!selectNext.current) return
    selectNext.current = false
    focusRef.current?.select()
  }, [text])
  const f = useField({ node, domId, props, value, focusRef })
  const disabled = bool(props.disabled) || Boolean(f.form?.disabled)
  // Display through the surface Formatter (round 2 §3); the typed text is
  // parsed in the locale's separators.
  const decimalSep = useMemo(() => new Intl.NumberFormat(ctx.locale).formatToParts(1.1).find((p) => p.type === `decimal`)?.value ?? `.`, [ctx.locale])
  const format = useMemo(() => ({ format: (n: number) => ctx.formatter.number(n, { decimals: precision }) }), [ctx.formatter, precision])
  const clamp = (n: number) => {
    let v = n
    if (min !== null) v = Math.max(min, v)
    if (max !== null) v = Math.min(max, v)
    return Number(v.toFixed(precision))
  }
  const commit = (next: number | null) => {
    setValue(next)
    f.change(next)
    void emit(`change`, { value: next }, { value: next })
  }
  const stepBy = (delta: number) => {
    const base = value ?? (min !== null && min > 0 ? min : 0)
    commit(clamp(base + delta))
    setText(null)
  }
  const shown = text ?? (value === null ? `` : format.format(value))
  const unit = str(props.unit)
  return (
    <div {...(rootProps as Record<string, unknown>)}>
      <TextPart part={part(`label`)} text={props.label} as="label" htmlFor={id} />
      <div {...(part(`field`, disabled && `disabled`, f.invalid && `invalid`) as Record<string, string>)} data-xui-numberfield="">
        <button type="button" {...(part(`decrement`, disabled && `disabled`) as Record<string, string>)} aria-label={ctx.t(`decrement`)} tabIndex={-1} disabled={disabled || (min !== null && value !== null && value <= min)} onClick={() => stepBy(-step)}>
          <BuiltinIcon slot="NumberField.decrement" />
        </button>
        <input
          ref={focusRef}
          id={id}
          {...(part(`input`) as Record<string, string>)}
          type="text"
          inputMode={precision > 0 ? `decimal` : `numeric`}
          role="spinbutton"
          aria-valuenow={value ?? undefined}
          aria-valuemin={min ?? undefined}
          aria-valuemax={max ?? undefined}
          aria-valuetext={value === null ? undefined : `${format.format(value)}${unit ? ` ${unit}` : ``}`}
          aria-invalid={f.invalid || undefined}
          aria-describedby={f.describedBy}
          name={str(props.name, node.id)}
          placeholder={str(props.placeholder) || undefined}
          disabled={disabled}
          value={shown}
          onFocus={() => {
            selectNext.current = true
            setText(value === null ? `` : String(value).replace(`.`, decimalSep))
            void emit(`focus`)
          }}
          onMouseDown={() => {
            pressFocused.current = text === null
          }}
          onMouseUp={(e) => {
            if (!pressFocused.current) return
            pressFocused.current = false
            if (e.currentTarget.selectionStart === e.currentTarget.selectionEnd) e.currentTarget.select()
          }}
          onChange={(e) => {
            setText(e.target.value)
            const n = parseLocaleNumber(e.target.value, ctx.locale)
            if (n !== null || e.target.value.trim() === ``) commit(n)
          }}
          onBlur={() => {
            if (value !== null && clamp(value) !== value) commit(clamp(value))
            pressFocused.current = false
            setText(null)
            f.touch()
            void emit(`blur`)
          }}
          onKeyDown={(e) => {
            const big = e.shiftKey ? 10 : 1
            if (e.key === `ArrowUp`) {
              e.preventDefault()
              stepBy(step * big)
            } else if (e.key === `ArrowDown`) {
              e.preventDefault()
              stepBy(-step * big)
            } else if (e.key === `PageUp`) {
              e.preventDefault()
              stepBy(step * 10)
            } else if (e.key === `PageDown`) {
              e.preventDefault()
              stepBy(-step * 10)
            } else if (e.key === `Home` && min !== null) {
              e.preventDefault()
              commit(min)
              setText(null)
            } else if (e.key === `End` && max !== null) {
              e.preventDefault()
              commit(max)
              setText(null)
            } else if (e.key === `Enter`) {
              e.preventDefault()
              const v = value === null ? null : clamp(value)
              if (v !== value) commit(v)
              setText(null)
              void emit(`submit`, { value: v }, v !== value ? { value: v } : undefined)
              f.submit()
            }
          }}
        />
        {unit ? <span {...(part(`unit`) as Record<string, string>)}>{unit}</span> : null}
        <button type="button" {...(part(`increment`, disabled && `disabled`) as Record<string, string>)} aria-label={ctx.t(`increment`)} tabIndex={-1} disabled={disabled || (max !== null && value !== null && value >= max)} onClick={() => stepBy(step)}>
          <BuiltinIcon slot="NumberField.increment" />
        </button>
      </div>
      <FieldErrors part={part} field={f} />
    </div>
  )
}

// ---------------------------------------------------------------------------
// Checkbox, Switch, Radio, Slider
// ---------------------------------------------------------------------------

export function CheckboxNative({ node, props, rootProps, emit, scope, domId }: NativeProps) {
  const id = useId()
  const [checked, setChecked] = useBoundState(node, scope, `checked`, bool(props.checked))
  // Round 8 (§2): `indeterminate` = the mixed look (the checked box with the
  // dash); mixed wins over checked for a11y; a press on a mixed box checks
  // it and clears the dash (`checkboxPress`, interactions-round1 `checkbox`).
  const [mixed, setMixed] = useBoundState(node, scope, `indeterminate`, bool(props.indeterminate))
  const partProps = useMemo(() => (bool(props.indeterminate) === mixed ? props : { ...props, indeterminate: mixed }), [props, mixed])
  const part = useParts(node, partProps)
  const focusRef = useRef<HTMLButtonElement | null>(null)
  const f = useField({ node, domId, props, value: checked, focusRef })
  const disabled = bool(props.disabled) || Boolean(f.form?.disabled)
  return (
    <div {...(rootProps as Record<string, unknown>)}>
      <CheckboxPrimitive.Root
        ref={focusRef}
        id={id}
        {...(part(`box`, checked && `checked`, disabled && `disabled`, f.invalid && `invalid`) as Record<string, string>)}
        checked={mixed ? `indeterminate` : checked}
        disabled={disabled}
        name={str(props.name, node.id)}
        aria-invalid={f.invalid || undefined}
        aria-describedby={f.describedBy}
        onCheckedChange={() => {
          const press = checkboxPress(checked, mixed)
          setChecked(press.checked)
          if (press.writesIndeterminate) setMixed(false)
          f.change(press.checked)
          f.touch()
          void emit(`change`, press.change, press.change)
        }}
      >
        <CheckboxPrimitive.Indicator {...(part(`check`) as Record<string, string>)}>
          <BuiltinIcon slot={mixed ? `Checkbox.check.indeterminate` : `Checkbox.check`} />
        </CheckboxPrimitive.Indicator>
      </CheckboxPrimitive.Root>
      <div className="xui-field-text">
        <TextPart part={part(`label`)} text={props.label} as="label" htmlFor={id} />
        <TextPart part={part(`description`)} text={props.description} />
        <FieldErrors part={part} field={f} />
      </div>
    </div>
  )
}

export function SwitchNative({ node, props, rootProps, emit, scope, domId }: NativeProps) {
  const part = useParts(node, props)
  const id = useId()
  const ctx = useSurfaceContext()
  const [checked, setChecked] = useBoundState(node, scope, `checked`, bool(props.checked))
  const focusRef = useRef<HTMLButtonElement | null>(null)
  const f = useField({ node, domId, props, value: checked, focusRef })
  const disabled = bool(props.disabled) || Boolean(f.form?.disabled)
  const size = str(props.size, `default`)
  const travel = useMemo(() => switchTravel(ctx.theme, size), [ctx.theme, size])
  const description = str(props.description)
  // Round 2 §7: [label + description][switch] — label first, the track at
  // the END; the whole row toggles (the label already clicks the control).
  const onRow = (e: React.MouseEvent) => {
    const target = e.target as Element
    if (disabled || target.closest(`button,label,a,input`)) return
    focusRef.current?.click()
  }
  return (
    <div {...(rootProps as Record<string, unknown>)} onClick={onRow}>
      <div {...(part(`body`) as Record<string, string>)}>
        <TextPart part={part(`label`)} text={props.label} as="label" htmlFor={id} />
        <TextPart part={part(`description`)} text={description} id={`${id}-d`} />
        <FieldErrors part={part} field={f} />
      </div>
      <SwitchPrimitive.Root
        ref={focusRef}
        id={id}
        {...(part(`track`, checked && `checked`, disabled && `disabled`) as Record<string, string>)}
        checked={checked}
        disabled={disabled}
        name={str(props.name, node.id)}
        aria-describedby={joinIds(description && `${id}-d`, f.describedBy)}
        style={{ "--xui-switch-travel": `${travel}px` } as React.CSSProperties}
        onCheckedChange={(next) => {
          setChecked(next)
          f.change(next)
          void emit(`change`, { checked: next }, { checked: next })
        }}
      >
        <SwitchPrimitive.Thumb {...(part(`thumb`, checked && `checked`) as Record<string, string>)} />
      </SwitchPrimitive.Root>
    </div>
  )
}

interface Option {
  label: string
  value: string
  icon?: string
  disabled?: boolean
}

export function RadioNative({ node, props, rootProps, emit, scope, domId }: NativeProps) {
  const part = useParts(node, props)
  const ctx = useSurfaceContext()
  const id = useId()
  const options = objects<Option>(props.options)
  const [value, setValue] = useBoundState(node, scope, `value`, str(props.value))
  const focusRef = useRef<HTMLDivElement | null>(null)
  // Focus goes to the checked item (else the first), the group's tab stop.
  const itemRef = useMemo(
    () => ({
      get current(): HTMLElement | null {
        return (focusRef.current?.querySelector(`[data-state="checked"]`) ?? focusRef.current?.querySelector(`button`)) as HTMLElement | null
      },
    }),
    []
  )
  const f = useField({ node, domId, props, value, focusRef: itemRef })
  return (
    <div {...(rootProps as Record<string, unknown>)} role="group" aria-labelledby={props.label ? `${id}-l` : undefined} aria-describedby={f.describedBy}>
      <TextPart part={part(`label`)} text={props.label} id={`${id}-l`} />
      <RadioPrimitive.Root
        ref={focusRef}
        {...(part(`items`) as Record<string, string>)}
        className={`${(part(`items`) as { className: string }).className} xui-radio-items`}
        value={value}
        name={str(props.name, node.id)}
        orientation={str(props.orientation, `vertical`) as `vertical` | `horizontal`}
        dir={ctx.direction}
        loop
        aria-invalid={f.invalid || undefined}
        onValueChange={(next) => {
          setValue(next)
          f.change(next)
          void emit(`change`, { value: next }, { value: next })
        }}
      >
        {options.map((o, i) => {
          const checked = o.value === value
          const oid = `${id}-${o.value}`
          // Placed parts (round 2 §6): the option ROW = `item.<i>`, its
          // circle = `dot.<i>` (the recipe's item), its text = `label.<i>`.
          // #EXP-1781: a host's forced `<id>.item.<i>` paints the row and its circle.
          const forcedRow = part.forced(`${part.domId}.item.${i}`)
          return (
            <label key={o.value} className="xui-radio-row" htmlFor={oid} data-xui-id={`${part.domId}.item.${i}`} data-xs={forcedRow.length ? forcedRow.join(` `) : undefined}>
              <RadioPrimitive.Item id={oid} value={o.value} disabled={bool(o.disabled)} {...(part(`item`, checked && `checked`, bool(o.disabled) && `disabled`, f.invalid && `invalid`, ...forcedRow) as Record<string, string>)} data-xui-id={`${part.domId}.dot.${i}`}>
                <RadioPrimitive.Indicator {...(part(`dot`, checked && `checked`) as Record<string, string>)} />
              </RadioPrimitive.Item>
              {o.icon ? <IconGlyph icons={ctx.host.icons} name={o.icon} className="xui-icon" width={16} height={16} /> : null}
              <span {...(part.at(`label`, i) as Record<string, string>)}>{str(o.label)}</span>
            </label>
          )
        })}
      </RadioPrimitive.Root>
      <FieldErrors part={part} field={f} />
    </div>
  )
}

export function SliderNative({ node, props, rootProps, emit, scope }: NativeProps) {
  const part = useParts(node, props)
  const ctx = useSurfaceContext()
  const id = useId()
  const min = num(props.min, 0)
  const max = num(props.max, 100)
  const step = num(props.step, 1)
  const [value, setValue] = useBoundState(node, scope, `value`, num(props.value, min))
  // #VAPP-286: `showValue: false` prints no value; a leading `icon` and/or an
  // `endLabel` put the track in the `row` part (the core's volume row).
  const showValue = props.showValue !== false
  const icon = str(props.icon)
  const endLabel = props.endLabel == null ? `` : String(props.endLabel)
  const root = (
      <SliderPrimitive.Root
        className="xui-slider-root"
        value={[value]}
        min={min}
        max={max}
        step={step}
        dir={ctx.direction}
        name={str(props.name) || undefined}
        onValueChange={([next]) => setValue(next)}
        onValueCommit={([next]) => void emit(`change`, { value: next }, { value: next })}
      >
        <SliderPrimitive.Track {...(part(`track`) as Record<string, string>)}>
          <SliderPrimitive.Range {...(part(`range`) as Record<string, string>)} />
        </SliderPrimitive.Track>
        <SliderPrimitive.Thumb id={id} {...(part(`thumb`) as Record<string, string>)} aria-label={str(props.label) || undefined} />
      </SliderPrimitive.Root>
  )
  return (
    <div {...(rootProps as Record<string, unknown>)}>
      {str(props.label) || showValue ? (
        <div {...(part(`header`) as Record<string, string>)} className={`${(part(`header`) as { className: string }).className} xui-slider-head`}>
          <TextPart part={part(`label`)} text={props.label} as="label" htmlFor={id} />
          {showValue ? <span {...(part(`value`) as Record<string, string>)}>{ctx.formatter.number(value)}</span> : null}
        </div>
      ) : null}
      {icon || endLabel ? (
        <div {...(part(`row`) as Record<string, string>)} className={`${(part(`row`) as { className: string }).className} xui-slider-row`}>
          {icon ? (
            <span {...(part(`icon`) as Record<string, string>)} aria-hidden="true">
              <IconGlyph icons={ctx.host.icons} name={icon} />
            </span>
          ) : null}
          {root}
          {endLabel ? <span {...(part(`end`) as Record<string, string>)}>{endLabel}</span> : null}
        </div>
      ) : (
        root
      )}
    </div>
  )
}

// ---------------------------------------------------------------------------
// Composer
// ---------------------------------------------------------------------------

export function ComposerNative({ node, props, rootProps, emit, slots, scope, domId }: NativeProps) {
  const part = useParts(node, props)
  const ctx = useSurfaceContext()
  const { send, writeLocal } = useInputSender(node, scope, `value`, domId)
  const external = str(props.value)
  const epoch = useWriteEpoch(ctx)
  const field = useHostOwnedValue<string>({ external, send, writeLocal, epoch })
  const busy = bool(props.busy)
  const ref = useRef<HTMLTextAreaElement>(null)
  // #EXP-1762: `flat` = one row: the leading slot LEFT of the field, the
  // controls right of it (bottom-aligned while the field grows upward).
  const flat = str(props.layout) === `flat`
  const grow = () => {
    const el = ref.current
    if (!el) return
    if (flat) {
      // A flat field STRETCHES across the row, its text at its own
      // padding-top (the app's row): it grows by its min-height, as a
      // height would stop the stretch.
      el.style.height = ``
      el.style.minHeight = `0px`
      el.style.minHeight = `${Math.min(200, el.scrollHeight)}px`
      return
    }
    el.style.minHeight = ``
    el.style.height = `auto`
    el.style.height = `${Math.min(200, el.scrollHeight)}px`
  }
  useEffect(grow, [field.value, flat])
  const submit = () => {
    if (busy) {
      void emit(`stop`)
      return
    }
    const text = field.value.trim()
    if (!text) return
    field.commit()
    void emit(`submit`, { value: text })
    field.edit(``)
  }
  const placeholder = str(props.placeholder)
  const submitLabel = str(props.submitLabel) || ctx.t(`send`)
  const leading = slots.leading ? <div className="xui-composer-leading">{slots.leading}</div> : null
  // #EXP-1762: `above` = one child over the field, inside the card, the
  // content's full width (a flat root wraps it onto its own line). #EDE-65: a
  // hidden child = no slot at all (no wrapper, so no root gap).
  const aboveNode = node.slots?.above
  const above = aboveNode && resolveVisible(aboveNode.visible, resolveContextOf(ctx, scope)) ? <div className="xui-composer-above">{slots.above}</div> : null
  // #EXP-2253 composerDrop: with `attachments`, a drag carrying files paints
  // the root's `dragover` and a drop attaches every file. The depth counter
  // keeps the state across the card's own children (each fires enter/leave).
  const attachments = bool(props.attachments)
  const [drag, setDrag] = useState(false)
  const depth = useRef(0)
  const dragOn = (e: DragEvent) => {
    if (!attachments || !dragHasFiles(e.dataTransfer)) return false
    e.preventDefault()
    if (e.dataTransfer) e.dataTransfer.dropEffect = `copy`
    return true
  }
  return (
    <div
      {...(rootProps as Record<string, unknown>)}
      data-busy={busy ? `true` : undefined}
      data-above={above ? `true` : undefined}
      data-dragover={drag ? `` : undefined}
      onDragEnter={(e) => {
        if (!dragOn(e)) return
        depth.current += 1
        setDrag(true)
      }}
      onDragOver={(e) => {
        if (dragOn(e) && !drag) setDrag(true)
      }}
      onDragLeave={(e) => {
        if (!drag) return
        depth.current = Math.max(0, depth.current - 1)
        if (depth.current === 0 || (e.relatedTarget instanceof Node && !(e.currentTarget as HTMLElement).contains(e.relatedTarget))) {
          depth.current = 0
          setDrag(false)
        }
      }}
      onDrop={(e) => {
        depth.current = 0
        setDrag(false)
        if (!attachments) return
        const dropped = composerDrop(e.dataTransfer)
        if (dropped.files.length === 0) return
        e.preventDefault()
        void ctx.host.onUpload?.(dropped.files, { nodeId: domId, name: node.id })
        void emit(`attach`, { files: dropped.meta })
      }}
    >
      {above}
      {flat && leading ? <div className="xui-composer-bar">{leading}</div> : null}
      <textarea
        ref={ref}
        {...(part(`field`, field.focused && `focus`) as Record<string, string>)}
        rows={1}
        placeholder={placeholder || undefined}
        value={field.value}
        aria-label={ctx.t(`message`)}
        onFocus={field.onFocus}
        onBlur={field.onBlur}
        onChange={(e) => {
          field.edit(e.target.value)
          void emit(`change`, { value: e.target.value }, { value: e.target.value })
        }}
        onPaste={(e) => {
          // #EDE-65 R: a pasted image fires `attach` {files}; files without
          // one do nothing; text stays the field's own.
          const paste = composerPaste(e.clipboardData)
          if (!paste.take) return
          e.preventDefault()
          if (paste.images.length === 0) return
          void ctx.host.onUpload?.(paste.images, { nodeId: domId, name: node.id })
          void emit(`attach`, { files: paste.files })
        }}
        onKeyDown={(e) => {
          // #EDE-65: an IME composition's keys are the IME's; menuKeys hands the
          // arrows, Enter, Tab and Escape to the host's menu.
          if (e.nativeEvent.isComposing) return
          const menuKey = bool(props.menuKeys) ? composerMenuKey(e.nativeEvent) : undefined
          if (menuKey) {
            e.preventDefault()
            e.stopPropagation()
            void emit(`key`, { key: menuKey })
            return
          }
          if (e.key === `Enter` && !e.shiftKey) {
            e.preventDefault()
            submit()
          }
        }}
      />
      <div className="xui-composer-bar">
        {flat ? null : leading}
        {bool(props.attachments) ? (
          <button type="button" {...(part(`attachment`) as Record<string, string>)} aria-label={ctx.t(`browse`)} onClick={() => void emit(`attach`)}>
            <BuiltinIcon slot="Composer.attachment" />
          </button>
        ) : null}
        {slots.trailing ? <div className="xui-composer-trailing">{slots.trailing}</div> : null}
        <button type="button" {...(part(`send`, busy && `pressed`) as Record<string, string>)} aria-label={busy ? ctx.t(`stop`) : submitLabel} disabled={!busy && field.value.trim() === ``} onClick={submit}>
          {busy ? <BuiltinIcon slot="Composer.stop" part={part(`sendIcon`)} /> : <BuiltinIcon slot="Composer.send" part={part(`sendIcon`)} />}
        </button>
      </div>
    </div>
  )
}

export { CHROME, mergeStyle, parseLocaleNumber }
