// Measures the share of generated histories that break each on_delete law,
// by the kind of break. Not an oracle: it samples the oracles' own grammar and
// model, runs the harness, and counts.
//
//   TOASTY_ORACLE_PG=... pnpm exec tsx scripts/measure.ts <delete|remove> <count> [seed]

import fc from 'fast-check'
import { close, run, type Answer } from '../src/harness'
import { deleteArb, historyOf, model, removeArb, resolve, type StepExpected } from '../src/onDeleteModel'

const [kind = 'remove', countArg = '200', seedArg = '20261211'] = process.argv.slice(2)
const histories = fc.sample(historyOf(kind === 'delete' ? deleteArb : removeArb), {
  numRuns: Number(countArg),
  seed: Number(seedArg),
})

/** JSON with object keys in a fixed order, so that two equal values print the same. */
const canon = (v: unknown): string =>
  JSON.stringify(v, (_k, x: unknown) =>
    x && typeof x === 'object' && !Array.isArray(x)
      ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1)))
      : x,
  )

/** The first difference from the model, as a class name; null when none. */
const breakOf = (a: Answer, e: ReadonlyArray<StepExpected>): string | null => {
  if (a.setup !== 'ok') return `setup: ${a.setup}`
  for (const [i, x] of e.entries()) {
    const got = a.steps?.[i]
    if (got?.result !== x.result) return `result ${x.result} → ${got?.result?.slice(0, 70)}`
    if (canon(got.rows) !== canon(x.rows)) return `rows after ${x.events.join(',') || 'nothing'}`
  }
  return null
}

const classes = new Map<string, number>()
let broken = 0
let disagree = 0
for (const h of histories) {
  const plan = resolve(h)
  const e = model(plan)
  const lite = await run('sqlite', plan.rows, plan.actions)
  const pg = await run('postgresql', plan.rows, plan.actions)
  const b = [breakOf(lite, e) && `sqlite: ${breakOf(lite, e)}`, breakOf(pg, e) && `postgresql: ${breakOf(pg, e)}`].filter(Boolean)
  if (b.length > 0) broken++
  for (const c of b) classes.set(c as string, (classes.get(c as string) ?? 0) + 1)
  const kinds = (a: Answer) => ({ ...a, steps: a.steps?.map((s) => ({ ...s, result: s.result.startsWith('error: ') ? 'error' : s.result })) })
  if (canon(kinds(lite)) !== canon(kinds(pg))) disagree++
}
await close()
const pct = (n: number) => `${n}/${histories.length} (${((100 * n) / histories.length).toFixed(1)}%)`
console.log(`${kind}: histories breaking the model: ${pct(broken)}; sqlite and postgresql answers differ: ${pct(disagree)}`)
for (const [c, n] of [...classes].sort((a, b) => b[1] - a[1])) console.log(`  ${pct(n)}  ${c}`)
