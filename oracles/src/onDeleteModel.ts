// The schema, the history grammar and the model of the on_delete oracles,
// with no tests in it, so that a measurement script can import them. The prose
// is in onDelete.oracle.test.ts.

import fc from 'fast-check'
import type { HarnessAction, RowSpec, Rows } from './harness'

// --- the schema (the harness declares the same, in harness/src/main.rs) ---

/** `disabled` is `foreign_key(disabled)`: no action by anyone. */
export type OnDelete = 'cascade' | 'set_null' | 'set_default' | 'restrict' | 'no_action' | 'disabled'
export interface Decl {
  readonly parent: string
  readonly onDelete: OnDelete
  /** The key field is `Option<_>`. */
  readonly optional: boolean
  readonly versioned?: true
  /** The parent has no `has_many` for it, so it cannot be removed through one. */
  readonly unpaired?: true
}

export const SCHEMA: Readonly<Record<string, Decl>> = {
  Kc: { parent: 'R', onDelete: 'cascade', optional: false },
  Kn: { parent: 'R', onDelete: 'set_null', optional: true },
  Kd: { parent: 'R', onDelete: 'set_default', optional: false },
  Kr: { parent: 'R', onDelete: 'restrict', optional: false },
  Kx: { parent: 'R', onDelete: 'no_action', optional: false },
  Vn: { parent: 'R', onDelete: 'set_null', optional: true, versioned: true },
  Ku: { parent: 'R', onDelete: 'cascade', optional: false, unpaired: true },
  /** Through R's non-unique `code`: no database constraint, so the engine acts on PostgreSQL too. */
  Kq: { parent: 'R', onDelete: 'cascade', optional: false },
  Kz: { parent: 'R', onDelete: 'disabled', optional: false, unpaired: true },
  Gc: { parent: 'Kc', onDelete: 'cascade', optional: false },
  Gn: { parent: 'Kc', onDelete: 'set_null', optional: true },
  Gr: { parent: 'Kc', onDelete: 'restrict', optional: false },
  Gd: { parent: 'Kc', onDelete: 'set_default', optional: false },
  Gk: { parent: 'Kn', onDelete: 'cascade', optional: false },
  Hc: { parent: 'Gc', onDelete: 'cascade', optional: false },
  Hr: { parent: 'Gc', onDelete: 'restrict', optional: false },
}
export const CHILDREN = Object.keys(SCHEMA)
/** Parents before children. */
export const TYPES = ['R', ...CHILDREN]
/** `#[default(0)]` on every `set_default` key. */
export const DEFAULT_KEY = 0
/**
 * The default parents, created by `resolve` in every history and never a
 * target (see the limits). Model-only: production has no such notion.
 */
export const ANCHORS: ReadonlyArray<RowSpec> = [
  ['R', DEFAULT_KEY, null],
  ['Kc', DEFAULT_KEY, DEFAULT_KEY],
]
export const UNTARGETABLE = new Set(['R', 'Kc'])

// --- histories ---

export interface RowGen {
  readonly id: number
  readonly p: number | null
}
export type Action =
  | { readonly op: 'delete'; readonly type: string; readonly id: number }
  | { readonly op: 'deleteAll'; readonly type: string }
  | { readonly op: 'remove'; readonly type: string; readonly id: number }
export interface History {
  /** Rows by model name. A row whose parent does not exist is dropped by `resolve`. */
  readonly rows: Readonly<Record<string, ReadonlyArray<RowGen>>>
  readonly actions: ReadonlyArray<Action>
}
export interface Plan {
  readonly rows: ReadonlyArray<RowSpec>
  readonly actions: ReadonlyArray<HarnessAction>
}

const id = fc.integer({ min: 1, max: 3 })
const parentKey = fc.integer({ min: 0, max: 3 })
const rowsOf = (type: string): fc.Arbitrary<RowGen[]> =>
  fc.uniqueArray(
    fc.record({
      id,
      p:
        type === 'R'
          ? fc.constant(null)
          : SCHEMA[type].optional
            ? fc.option(parentKey, { nil: null, freq: 5 })
            : parentKey,
    }),
    { selector: (r) => r.id, maxLength: 3 },
  )
const rowsArb = fc.record(
  Object.fromEntries(TYPES.map((t) => [t, rowsOf(t)])) as Record<string, fc.Arbitrary<RowGen[]>>,
)
/** Ids 1 to 3 may exist; 4 never does. */
const target = fc.integer({ min: 1, max: 4 })
export /**
 * Deletes aim at parents more often than at leaves: a parent's delete is where
 * the declarations act. Every model can still be a target.
 */
const targetType = fc.oneof(
  { weight: 4, arbitrary: fc.constant('R') },
  { weight: 3, arbitrary: fc.constant('Kc') },
  { weight: 2, arbitrary: fc.constantFrom('Kn', 'Gc') },
  { weight: 2, arbitrary: fc.constantFrom(...TYPES) },
)
export const deleteArb: fc.Arbitrary<Action> = fc.oneof(
  {
    weight: 5,
    arbitrary: fc.record({ op: fc.constant('delete' as const), type: targetType, id: target }),
  },
  {
    weight: 1,
    arbitrary: fc.record({
      op: fc.constant('deleteAll' as const),
      type: fc.constantFrom(...TYPES.filter((t) => !UNTARGETABLE.has(t))),
    }),
  },
)
export const removeArb: fc.Arbitrary<Action> = fc.record({
  op: fc.constant('remove' as const),
  type: fc.constantFrom(...CHILDREN.filter((t) => !SCHEMA[t].unpaired)),
  id: target,
})
export const historyOf = (action: fc.Arbitrary<Action>): fc.Arbitrary<History> =>
  fc.record({ rows: rowsArb, actions: fc.array(action, { minLength: 1, maxLength: 6 }) })

/** Creates parents before children, and drops a row whose parent is absent. */
export const resolve = (h: History): Plan => {
  const exists = new Map<string, Set<number>>(TYPES.map((t) => [t, new Set<number>()]))
  const rows: RowSpec[] = []
  const add = (row: RowSpec) => {
    rows.push(row)
    exists.get(row[0])?.add(row[1])
  }
  ANCHORS.forEach(add)
  for (const type of TYPES) {
    for (const r of h.rows[type] ?? []) {
      if (type !== 'R' && r.p !== null && !exists.get(SCHEMA[type].parent)?.has(r.p)) continue
      add([type, r.id, type === 'R' ? null : r.p])
    }
  }
  return { rows, actions: h.actions }
}

// --- model ---

export interface Row {
  readonly p: number | null
  readonly v: number
}
export type State = ReadonlyMap<string, ReadonlyMap<number, Row>>
export interface StepExpected {
  readonly result: 'ok' | 'fk' | 'skip'
  readonly rows: Rows
  /** Model-only: what the step did, for `reached`. */
  readonly events: ReadonlyArray<string>
}

const key = (type: string, rowId: number) => `${type}:${rowId}`

/** A delete of `ids` of `type`: its reach, its updates, or its refusal. */
const deleteRows = (
  state: State,
  type: string,
  ids: ReadonlyArray<number>,
): { result: 'ok' | 'fk'; state: State; events: string[] } => {
  const reach = new Set<string>()
  const queue: Array<[string, number]> = []
  for (const i of ids) {
    if (state.get(type)?.has(i)) {
      reach.add(key(type, i))
      queue.push([type, i])
    }
  }
  const updates = new Map<string, number | null>()
  const events: string[] = []
  for (let next = queue.shift(); next; next = queue.shift()) {
    const [t, parentId] = next
    for (const child of CHILDREN) {
      const decl = SCHEMA[child]
      if (decl.parent !== t || decl.onDelete === 'disabled') continue
      for (const [cid, row] of state.get(child) ?? []) {
        if (row.p !== parentId) continue
        const k = key(child, cid)
        if (decl.onDelete === 'cascade') {
          if (!reach.has(k)) {
            reach.add(k)
            queue.push([child, cid])
            events.push(`cascade ${child}`)
          }
        } else if (decl.onDelete === 'set_null') {
          updates.set(k, null)
          events.push(`null ${child}`)
        } else if (decl.onDelete === 'set_default') {
          updates.set(k, DEFAULT_KEY)
          events.push(`default ${child}`)
        } else if (!reach.has(k)) {
          return { result: 'fk', state, events: [...events, `refused by ${child}`] }
        }
      }
    }
  }
  const out = new Map<string, Map<number, Row>>()
  for (const [t, rows] of state) {
    const kept = new Map<number, Row>()
    for (const [rid, row] of rows) {
      const k = key(t, rid)
      if (reach.has(k)) continue
      kept.set(rid, updates.has(k) ? { p: updates.get(k) ?? null, v: row.v + 1 } : row)
    }
    out.set(t, kept)
  }
  return { result: 'ok', state: out, events }
}

const step = (state: State, a: Action): { result: 'ok' | 'fk' | 'skip'; state: State; events: string[] } => {
  if (a.op === 'delete') {
    const missing = state.get(a.type)?.has(a.id) ? [] : ['missing id']
    const d = deleteRows(state, a.type, [a.id])
    return { ...d, events: [...d.events, ...missing] }
  }
  if (a.op === 'deleteAll') {
    const d = deleteRows(state, a.type, [...(state.get(a.type)?.keys() ?? [])])
    return { ...d, events: [...d.events, 'delete all'] }
  }
  const decl = SCHEMA[a.type]
  const row = state.get(a.type)?.get(a.id)
  if (!row || row.p === null || !state.get(decl.parent)?.has(row.p))
    return { result: 'skip', state, events: ['remove skip'] }
  if (decl.optional) {
    const rows = new Map(state.get(a.type))
    rows.set(a.id, { p: null, v: row.v + 1 })
    return { result: 'ok', state: new Map(state).set(a.type, rows), events: [`remove nulls ${a.type}`] }
  }
  const d = deleteRows(state, a.type, [a.id])
  return { ...d, events: [...d.events, `remove deletes ${a.type}`] }
}

/** Every row of every table, as the harness reports them. */
const rowsOfState = (state: State): Rows =>
  Object.fromEntries(
    TYPES.map((t) => [
      t,
      [...(state.get(t) ?? [])]
        .sort(([a], [b]) => a - b)
        .map(([rid, r]) => (t === 'R' ? [rid] : SCHEMA[t].versioned ? [rid, r.p, r.v] : [rid, r.p])),
    ]),
  )

export const model = (plan: Plan): StepExpected[] => {
  let state: State = new Map(TYPES.map((t) => [t, new Map<number, Row>()]))
  for (const [t, rid, p] of plan.rows) {
    state = new Map(state).set(t, new Map(state.get(t)).set(rid, { p, v: 1 }))
  }
  return plan.actions.map((a) => {
    const s = step(state, a)
    state = s.state
    return { result: s.result, rows: rowsOfState(s.state), events: s.events }
  })
}
