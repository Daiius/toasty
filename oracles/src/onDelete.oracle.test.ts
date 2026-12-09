/**
 * This oracle owns what `Type::filter_by_id(id).delete()`, `Type::all().delete()`
 * and `parent.children().remove(&child)` leave in the database, given each
 * `#[belongs_to(.., foreign_key(on_delete = ..))]` declaration, on SQLite and on
 * PostgreSQL. The owned code is Rust (the engine's `on_delete` and remove
 * paths), run through `harness/`; `owns` names the bridge only because it must
 * name a TypeScript file.
 *
 * ```ts
 * R::filter_by_id(1).delete() // → Kc of R1 deleted, Kn of R1 get NULL, Kd of R1 get the default 0
 * R::filter_by_id(1).delete() // → is_foreign_key_violation(), nothing changed, when a Kr or a Gr under a cascaded Kc refers to R1
 * // the same history on SQLite (engine) and PostgreSQL (database) // → the same rows and the same error kind
 * r.kns().remove(&kn) // → kn stays, its key NULL; r.kds().remove(&kd) // → kd deleted
 * ```
 *
 * Why does deleting a user fail when the only thing in the way is a comment
 * two levels down, under a post that was going to be deleted anyway? Because
 * each level follows its own declaration: the post cascades, and the comment
 * restricts deletes of posts, so the whole delete fails and nothing changes,
 * not even the `set_null` that another child of the user had already been owed.
 *
 * Three parts make the rows: the declaration on each `belongs_to` (one of five
 * actions), the reach of a delete (the rows it deletes, which grows through
 * `cascade` and stops at every other action), and the refusal (any row left
 * pointing at a deleted row through `restrict` or `no_action` undoes the whole
 * statement). The executor differs: PostgreSQL's foreign keys carry out the
 * actions there, and Toasty's engine carries them out on SQLite. On
 * PostgreSQL the engine still takes over `set_default`, `set_null` on a
 * `#[version]` model, and a relation through a non-unique key (Kq), so one
 * delete can mix both executors.
 *
 * For every starting state of the schema (onDeleteModel.ts, declared the same
 * in harness/src/main.rs) and every sequence of deletes,
 * the rows after each delete are those that the declarations give (law
 * "delete follows the declarations": docs/guide/src/relationships.md, "Deleting
 * a parent: `on_delete`", its table and "Each level of a chain follows its own
 * declaration"; and "`foreign_key(disabled)`": nothing is done). For every such history, SQLite and PostgreSQL leave the same
 * rows and report the same error kind (law "both executors agree": the same
 * section, "The result is the same either way" and "The error kind is the same
 * whether the database or Toasty detected it"). For every sequence of removes
 * through a `has_many`, a child with a required key is deleted, with its own
 * children following their declarations, and a child with an optional key
 * stays with its key set to NULL (law "remove follows the key's nullability":
 * the same file, "Data consistency on unlink", and docs/guide/src/has-many.md,
 * "Removing"). A write to a row with `#[version]` sets the version to 1 on
 * create and adds 1 on each update (docs/guide/src/concurrency-control.md).
 *
 * The model is a pure step function over the rows by model name. A delete
 * collects its reach from the targets through `cascade` children, collects the
 * NULL and default updates of every other child, and refuses when a
 * `restrict` or `no_action` child of a reached row is outside the reach. A
 * remove of a required child is a delete of that child. The driver runs each
 * history on both backends and observes the result kind (`ok`, `fk`, `skip`,
 * or the error message) and every row of every table after each action. The
 * delete laws compare each backend with the model, or the two backends with
 * each other; the remove law compares each backend with the model. Removes and
 * deletes run in separate histories.
 *
 * Limits. The targets of `set_default` (R 0 and Kc 0) always exist and are
 * never deleted: the docs do not say what happens when the default parent is
 * missing, and the backends differ there (SQLite leaves the key pointing at
 * nothing; PostgreSQL refuses, with a foreign key or a NOT NULL error). Rows
 * are created only under existing parents: SQLite creates no constraints, so
 * it accepts a key that points at nothing, and PostgreSQL refuses it. A remove
 * always names the child's own parent; what a remove of another parent's child
 * does is not documented. The schema has no required `has_one` (whose owner a
 * delete of the child also deletes) and no relation that leads back to its own
 * model (which the engine refuses on SQLite). Concurrent writers are not run.
 */
import { afterAll } from 'vitest'
import { differs, oracleProperty, pass, type Observation, type Verdict } from '@tanstack/oracles'
import { close, run, type Answer, type Backend, type Rows } from './harness'
import {
  TYPES,
  deleteArb,
  historyOf,
  model,
  removeArb,
  resolve,
  type History,
  type Plan,
  type StepExpected,
} from './onDeleteModel'

// --- driver ---

if (!process.env.TOASTY_ORACLE_PG) {
  throw new Error('set TOASTY_ORACLE_PG to a PostgreSQL server URL (see src/harness.ts)')
}
const BACKENDS: ReadonlyArray<Backend> = ['sqlite', 'postgresql']

const driver = async (plan: Plan, observe: (checkpoint: string, value: unknown) => void) => {
  for (const backend of BACKENDS) observe(backend, await run(backend, plan.rows, plan.actions))
}
afterAll(close)

// --- checks ---

const LAW_DELETE = 'delete follows the declarations'
const LAW_AGREE = 'both executors agree'
const LAW_REMOVE = 'remove follows the key nullability'

const answer = (o: ReadonlyArray<Observation>, backend: Backend) =>
  o.find((x) => x.checkpoint === backend)?.value as Answer | undefined

const againstModel =
  (law: string) =>
  (_p: Plan, o: ReadonlyArray<Observation>, e: ReadonlyArray<StepExpected>): Verdict => {
    for (const backend of BACKENDS) {
      const a = answer(o, backend)
      const bad =
        differs(backend, law, a?.setup, 'ok', 'the starting rows were created') ??
        differs(backend, law, a?.steps?.length, e.length, 'number of steps')
      if (bad) return bad
      for (const [i, x] of e.entries()) {
        const got = a?.steps?.[i]
        const v =
          differs(backend, law, got?.result, x.result, `action ${i}: result`) ??
          differs(backend, law, got?.rows, x.rows, `action ${i}: rows`)
        if (v) return v
      }
    }
    return pass
  }

const checkAgree = (_p: Plan, o: ReadonlyArray<Observation>): Verdict => {
  const lite = answer(o, 'sqlite')
  const pg = answer(o, 'postgresql')
  const bad =
    differs('postgresql', LAW_AGREE, pg?.setup, lite?.setup, 'starting rows') ??
    differs('postgresql', LAW_AGREE, pg?.steps?.length, lite?.steps?.length, 'number of steps')
  if (bad) return bad
  for (const [i, s] of (lite?.steps ?? []).entries()) {
    const other = pg?.steps?.[i]
    const kind = (r: string | undefined) => (r?.startsWith('error: ') ? 'error' : r)
    const v =
      differs('postgresql', LAW_AGREE, kind(other?.result), kind(s.result), `action ${i}: error kind`) ??
      differs('postgresql', LAW_AGREE, other?.rows, s.rows, `action ${i}: rows`)
    if (v) return v
  }
  return pass
}

// --- reach ---

const DELETE_STATES = [
  'cascade one level',
  'cascade two levels',
  'cascade three levels',
  'set_null',
  'set_null two levels down',
  'nulled parent keeps its children',
  'set_default',
  'set_default two levels down',
  'version advances',
  'restrict refuses',
  'no_action refuses',
  'restrict refuses two levels down',
  'restrict refuses three levels down',
  'refusal undoes the updates',
  'missing id',
  'delete all',
  'cascade without a has_many',
  'cascade through a non-unique key',
  'disabled child left alone',
]
const REMOVE_STATES = [
  'remove deletes a required child',
  'remove nulls an optional child',
  'remove advances the version',
  'remove refused by a grandchild',
  'remove cascades to grandchildren',
  'remove skips',
  'remove through a non-unique key',
]

const reached = (plan: Plan, _t: ReadonlyArray<Observation>, e: ReadonlyArray<StepExpected>) => {
  const out = new Set<string>()
  const on = (cond: boolean, state: string) => cond && out.add(state)
  for (const [i, x] of e.entries()) {
    const ev = new Set(x.events)
    on(ev.has('cascade Kc'), 'cascade one level')
    on(ev.has('cascade Gc'), 'cascade two levels')
    on(ev.has('cascade Hc'), 'cascade three levels')
    on(ev.has('null Kn') || ev.has('null Vn'), 'set_null')
    on(ev.has('null Gn'), 'set_null two levels down')
    on(ev.has('null Kn') && x.result === 'ok' && x.rows.Gk.length > 0, 'nulled parent keeps its children')
    on(ev.has('default Kd'), 'set_default')
    on(ev.has('default Gd'), 'set_default two levels down')
    on(ev.has('null Vn') && x.result === 'ok', 'version advances')
    on(ev.has('refused by Kr'), 'restrict refuses')
    on(ev.has('refused by Kx'), 'no_action refuses')
    on(ev.has('refused by Gr') && plan.actions[i].type === 'R', 'restrict refuses two levels down')
    on(ev.has('refused by Hr') && plan.actions[i].type === 'R', 'restrict refuses three levels down')
    on(x.result === 'fk' && x.events.some((v) => v.startsWith('null ') || v.startsWith('default ')), 'refusal undoes the updates')
    on(ev.has('missing id'), 'missing id')
    on(ev.has('delete all'), 'delete all')
    on(ev.has('cascade Ku'), 'cascade without a has_many')
    on(ev.has('cascade Kq'), 'cascade through a non-unique key')
    const parents = new Set(x.rows.R.map((r) => r[0]))
    on(x.result === 'ok' && x.rows.Kz.some((r) => !parents.has(r[1])), 'disabled child left alone')
    const removed = x.events.find((v) => v.startsWith('remove deletes '))
    on(removed !== undefined && x.result === 'ok', 'remove deletes a required child')
    on(x.events.some((v) => v.startsWith('remove nulls ')), 'remove nulls an optional child')
    on(ev.has('remove nulls Vn'), 'remove advances the version')
    on(removed !== undefined && ev.has('refused by Gr'), 'remove refused by a grandchild')
    on(removed !== undefined && ev.has('cascade Gc') && x.result === 'ok', 'remove cascades to grandchildren')
    on(ev.has('remove skip'), 'remove skips')
    on(ev.has('remove deletes Kq') && x.result === 'ok', 'remove through a non-unique key')
  }
  return out
}

// --- constructed histories ---

const none: History['rows'] = Object.fromEntries(TYPES.map((t) => [t, []]))
const rowsWith = (rows: Record<string, Array<[number, number | null]>>): History['rows'] => ({
  ...none,
  ...Object.fromEntries(Object.entries(rows).map(([t, rs]) => [t, rs.map(([i, p]) => ({ id: i, p }))])),
})

const deleteConstructed: Array<{ name: string; enters: string[]; build: (h: History) => History }> = [
  {
    name: 'one parent, every action',
    enters: [
      'cascade one level',
      'cascade two levels',
      'cascade three levels',
      'set_null',
      'set_null two levels down',
      'nulled parent keeps its children',
      'set_default',
      'set_default two levels down',
      'version advances',
      'cascade without a has_many',
      'cascade through a non-unique key',
      'disabled child left alone',
    ],
    build: (): History => ({
      rows: rowsWith({
        R: [[1, null]],
        Ku: [[1, 1]],
        Kq: [[1, 1]],
        Kz: [[1, 1]],
        Kc: [[1, 1]],
        Kn: [[1, 1]],
        Kd: [[1, 1]],
        Vn: [[1, 1]],
        Gc: [[1, 1]],
        Gn: [[1, 1]],
        Gd: [[1, 1]],
        Gk: [[1, 1]],
        Hc: [[1, 1]],
      }),
      actions: [{ op: 'delete', type: 'R', id: 1 }],
    }),
  },
  {
    name: 'restrict at each level',
    enters: ['restrict refuses', 'no_action refuses', 'restrict refuses two levels down', 'refusal undoes the updates'],
    build: (): History => ({
      rows: rowsWith({
        R: [[1, null], [2, null], [3, null]],
        Kr: [[1, 1]],
        Kn: [[1, 1]],
        Kx: [[1, 2]],
        Kc: [[1, 3]],
        Gr: [[1, 1]],
      }),
      actions: [
        { op: 'delete', type: 'R', id: 1 },
        { op: 'delete', type: 'R', id: 2 },
        { op: 'delete', type: 'R', id: 3 },
      ],
    }),
  },
  {
    name: 'restrict three levels down',
    enters: ['restrict refuses three levels down', 'refusal undoes the updates'],
    build: (): History => ({
      rows: rowsWith({ R: [[1, null]], Kc: [[1, 1]], Gc: [[1, 1]], Gn: [[1, 1]], Hr: [[1, 1]] }),
      actions: [{ op: 'delete', type: 'R', id: 1 }],
    }),
  },
  {
    name: 'a missing id, then all of a model',
    enters: ['missing id', 'delete all', 'cascade three levels'],
    build: (): History => ({
      rows: rowsWith({ R: [[1, null]], Kc: [[1, 1]], Gc: [[1, 1], [2, 0]], Hc: [[1, 2]] }),
      actions: [
        { op: 'delete', type: 'Gr', id: 4 },
        { op: 'deleteAll', type: 'Gc' },
      ],
    }),
  },
]

const removeConstructed: Array<{ name: string; enters: string[]; build: (h: History) => History }> = [
  {
    name: 'remove each kind of child',
    enters: [
      'remove nulls an optional child',
      'remove advances the version',
      'remove deletes a required child',
      'remove skips',
      'remove through a non-unique key',
    ],
    build: (): History => ({
      rows: rowsWith({ R: [[1, null]], Kn: [[1, 1]], Vn: [[1, 1]], Kd: [[1, 1]], Kr: [[1, 1]], Kq: [[1, 1]] }),
      actions: [
        { op: 'remove', type: 'Kq', id: 1 },
        { op: 'remove', type: 'Kn', id: 1 },
        { op: 'remove', type: 'Vn', id: 1 },
        { op: 'remove', type: 'Kd', id: 1 },
        { op: 'remove', type: 'Kr', id: 1 },
        { op: 'remove', type: 'Kn', id: 1 },
      ],
    }),
  },
  {
    name: 'remove a child that has children',
    enters: ['remove refused by a grandchild', 'remove cascades to grandchildren'],
    build: (): History => ({
      rows: rowsWith({ R: [[1, null], [2, null]], Kc: [[1, 1], [2, 2]], Gr: [[1, 1]], Gc: [[1, 2]] }),
      actions: [
        { op: 'remove', type: 'Kc', id: 1 },
        { op: 'remove', type: 'Kc', id: 2 },
      ],
    }),
  },
]

const deleteHistories = {
  arbitrary: historyOf(deleteArb),
  states: DELETE_STATES,
  runs: 50,
  fixedSeeds: [20261210],
  constructed: deleteConstructed,
}
const removeHistories = {
  arbitrary: historyOf(removeArb),
  states: REMOVE_STATES,
  runs: 50,
  fixedSeeds: [20261210],
  constructed: removeConstructed,
}

// --- calibrations ---

const corrupt =
  (backend: Backend, index: number, change: (s: { result: string; rows: Rows }) => { result: string; rows: Rows }) =>
  (trace: ReadonlyArray<Observation>) =>
    trace.map((x) => {
      if (x.checkpoint !== backend) return x
      const a = x.value as Answer
      return {
        ...x,
        value: {
          ...a,
          steps: a.steps?.map((s, i) => (i === index && typeof s.rows !== 'string' ? change({ result: s.result, rows: s.rows }) : s)),
        },
      }
    })

oracleProperty({
  id: 'toasty-on-delete-follows-declarations',
  owns: ['src/harness.ts'],
  law: {
    statement:
      'For every starting state and every sequence of deletes, the rows after each delete are those the on_delete declarations give: cascade deletes, set_null sets NULL, set_default sets the default, and a restrict or no_action row left pointing at a deleted row fails the delete with a foreign key violation and changes nothing; each level follows its own declaration.',
    authority:
      'docs/guide/src/relationships.md, "Deleting a parent: on_delete" (its table, "Each level of a chain follows its own declaration"); docs/guide/src/concurrency-control.md for #[version]',
    limits:
      'The default parents of set_default always exist. Rows are created only under existing parents. No required has_one, no relation back to its own model, no concurrent writers.',
  },
  histories: deleteHistories,
  resolve,
  model,
  reached,
  driver,
  check: againstModel(LAW_DELETE),
  calibrations: [
    {
      name: 'a cascade left undone',
      law: LAW_DELETE,
      history: { constructed: 'one parent, every action' },
      corrupt: corrupt('sqlite', 0, (s) => ({ ...s, rows: { ...s.rows, Kc: [[0, 0], [1, 1]] } })),
    },
  ],
})

oracleProperty({
  id: 'toasty-on-delete-executors-agree',
  owns: ['src/harness.ts'],
  law: {
    statement:
      'For every starting state and every sequence of deletes, SQLite (where Toasty carries out on_delete) and PostgreSQL (where the database does) leave the same rows after each delete and report the same error kind.',
    authority:
      'docs/guide/src/relationships.md, "Who carries out the action": "The result is the same either way", and "The error kind is the same whether the database or Toasty detected it"',
    limits:
      'Error messages differ by backend and are not compared, only the kind (ok, foreign key violation, other). The limits of the delete law apply.',
  },
  histories: deleteHistories,
  resolve,
  model,
  reached,
  driver,
  check: checkAgree,
  calibrations: [
    {
      name: 'postgresql reports another error kind',
      law: LAW_AGREE,
      history: { constructed: 'restrict at each level' },
      corrupt: corrupt('postgresql', 0, (s) => ({ ...s, result: 'error: refused' })),
    },
  ],
})

oracleProperty({
  id: 'toasty-remove-follows-key-nullability',
  owns: ['src/harness.ts'],
  law: {
    statement:
      'For every starting state and every sequence of removes through a has_many, a child whose key is required is deleted (its own children following their on_delete declarations), and a child whose key is optional stays with its key set to NULL.',
    authority:
      'docs/guide/src/relationships.md, "Data consistency on unlink"; docs/guide/src/has-many.md, "Removing"',
    limits:
      "A remove always names the child's own parent. Removes run without deletes in between. The limits of the delete law apply.",
  },
  histories: removeHistories,
  resolve,
  model,
  reached,
  driver,
  check: againstModel(LAW_REMOVE),
  calibrations: [
    {
      name: 'an optional child is deleted instead',
      law: LAW_REMOVE,
      history: { constructed: 'remove each kind of child' },
      corrupt: corrupt('sqlite', 0, (s) => ({ ...s, rows: { ...s.rows, Kn: [] } })),
    },
  ],
})
