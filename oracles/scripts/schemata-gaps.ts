// The gap check for the Rust code the on_delete oracles own: mutant schemata.
//
// Builds the harness with every mutant of the engine's on_delete code
// compiled in, runs the oracles once with none active (recording the sites
// each history reached, and whether a mutant would have changed the value
// there), then once per reached mutant, and reports which law killed it.
//
//   TOASTY_ORACLE_PG=... pnpm exec tsx scripts/schemata-gaps.ts [--jobs 4] [--only <id,id>]
//
// Only the laws that pass with no mutant active judge: a failing law judges
// nothing.

import { spawn, spawnSync } from 'node:child_process'
import { mkdirSync, readFileSync, readdirSync, existsSync, writeFileSync } from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const TARGET = path.join(ROOT, 'harness/target/schemata-build')
const TABLE = path.join(TARGET, 'table')
const BINARY = path.join(TARGET, 'debug/toasty-oracle-harness')
const ORACLE = 'src/onDelete.oracle.test.ts'
/** The judging laws: the remove law fails with no mutant active. */
const PROPERTIES = '^toasty-on-delete-'
const RUN_MS = 10 * 60_000

const arg = (name: string) => {
  const i = process.argv.indexOf(name)
  return i < 0 ? undefined : process.argv[i + 1]
}
const jobs = Number(arg('--jobs') ?? 4)
const only = arg('--only')?.split(',').map(Number)

interface Mutant {
  id: number
  function: string
  operator: string
  original: string
  replacement: string
}
interface Run {
  passed: boolean
  /** The properties with a failing test. */
  failed: string[]
  record: { sites: Array<[number, boolean, boolean]>; maxHits: number; exceeded: boolean }[]
  seconds: number
  note?: string
}

const out = path.join(TARGET, 'runs', new Date().toISOString().replace(/[:.]/g, '-'))
mkdirSync(out, { recursive: true })

console.log('schemata: building the harness with the mutants compiled in')
const build = spawnSync(
  'cargo',
  ['build', '-q', '--features', 'schemata', '--manifest-path', 'harness/Cargo.toml', '--target-dir', TARGET],
  { cwd: ROOT, env: { ...process.env, SCHEMATA_TABLE_DIR: TABLE }, stdio: 'inherit' },
)
if (build.status !== 0) process.exit(2)

const mutants: Mutant[] = readdirSync(TABLE)
  .flatMap((f) => readFileSync(path.join(TABLE, f), 'utf8').split('\n').filter(Boolean))
  .map((l) => JSON.parse(l) as Mutant)
  .sort((a, b) => a.function.localeCompare(b.function) || a.id - b.id)

function runOracles(name: string, env: Record<string, string>): Promise<Run> {
  const report = path.join(out, `${name}.json`)
  const record = path.join(out, `${name}.record`)
  const started = Date.now()
  return new Promise((resolve) => {
    const child = spawn(
      'pnpm',
      ['exec', 'vitest', 'run', ORACLE, '-t', PROPERTIES, '--bail=1', '--reporter=json', `--outputFile=${report}`],
      {
        cwd: ROOT,
        detached: true,
        stdio: 'ignore',
        env: { ...process.env, ...env, TOASTY_ORACLE_HARNESS: BINARY, SCHEMATA_RECORD: record },
      },
    )
    let note: string | undefined
    const timer = setTimeout(() => {
      note = 'timeout'
      if (child.pid) process.kill(-child.pid, 'SIGKILL')
    }, RUN_MS)
    child.on('exit', () => {
      clearTimeout(timer)
      const failed = new Set<string>()
      let passed = false
      if (existsSync(report)) {
        const r = JSON.parse(readFileSync(report, 'utf8')) as {
          success: boolean
          testResults: { assertionResults: { ancestorTitles: string[]; status: string }[] }[]
        }
        passed = r.success
        for (const f of r.testResults)
          for (const a of f.assertionResults) if (a.status === 'failed') failed.add(a.ancestorTitles[0])
      }
      const rec = existsSync(record)
        ? readFileSync(record, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l) as Run['record'][number])
        : []
      resolve({ passed, failed: [...failed], record: rec, seconds: (Date.now() - started) / 1000, note })
    })
  })
}

console.log(`schemata: ${mutants.length} mutants in ${new Set(mutants.map((m) => m.function)).size} functions; baseline run`)
const base = await runOracles('baseline', {})
if (!base.passed) {
  console.log(`schemata: the oracles fail with no mutant active (${base.failed.join(', ') || base.note}); nothing judged`)
  process.exit(1)
}
const reached = new Set<number>()
const infected = new Set<number>()
let maxHits = 0
for (const r of base.record) {
  maxHits = Math.max(maxHits, r.maxHits)
  for (const [id, re, inf] of r.sites) {
    if (re) reached.add(id)
    if (inf) infected.add(id)
  }
}
const budget = Math.max(100_000, maxHits * 50)
console.log(`schemata: baseline ${base.seconds.toFixed(1)}s, ${reached.size} sites reached, most sites per request ${maxHits}, budget ${budget}`)

type Outcome = { mutant: Mutant; outcome: string; laws: string[]; seconds: number }
const results: Outcome[] = []
const todo: Mutant[] = []
for (const m of mutants) {
  if (only && !only.includes(m.id)) continue
  if (!reached.has(m.id)) results.push({ mutant: m, outcome: 'not reached', laws: [], seconds: 0 })
  else if (!infected.has(m.id)) results.push({ mutant: m, outcome: 'not infected', laws: [], seconds: 0 })
  else todo.push(m)
}

let next = 0
let done = 0
await Promise.all(
  Array.from({ length: jobs }, async () => {
    for (let m = todo[next++]; m; m = todo[next++]) {
      const r = await runOracles(String(m.id), { SCHEMATA_ACTIVE: String(m.id), SCHEMATA_BUDGET: String(budget) })
      const exceeded = r.record.some((x) => x.exceeded)
      const outcome = r.note === 'timeout' ? 'killed (timeout)' : r.passed ? 'gap' : exceeded ? 'killed (budget)' : 'killed'
      results.push({ mutant: m, outcome, laws: r.failed, seconds: r.seconds })
      done++
      console.log(`  [${done}/${todo.length}] ${m.id} ${m.function} ${m.operator}: ${outcome}${r.failed.length ? ` by ${r.failed.join(', ')}` : ''} (${r.seconds.toFixed(0)}s)`)
    }
  }),
)

results.sort((a, b) => a.mutant.function.localeCompare(b.mutant.function) || a.mutant.id - b.mutant.id)
const count = (o: string) => results.filter((r) => r.outcome.startsWith(o)).length
const summary = [
  `# schemata gap check (${new Date().toISOString()})`,
  '',
  `${results.length} mutants: ${count('killed')} killed, ${count('gap')} gaps, ${count('not infected')} not infected, ${count('not reached')} not reached.`,
  '',
  '| id | function | operator | original | replacement | outcome | laws |',
  '|---|---|---|---|---|---|---|',
  ...results.map(
    (r) =>
      `| ${r.mutant.id} | ${r.mutant.function} | ${r.mutant.operator} | \`${r.mutant.original.replace(/\|/g, '\\|').slice(0, 90)}\` | \`${r.mutant.replacement.replace(/\|/g, '\\|').slice(0, 60)}\` | ${r.outcome} | ${r.laws.join(', ')} |`,
  ),
].join('\n')
writeFileSync(path.join(out, 'summary.md'), `${summary}\n`)
writeFileSync(path.join(out, 'results.json'), JSON.stringify(results, null, 2))
console.log(summary.split('\n').slice(0, 3).join('\n'))
console.log(`schemata: report ${path.join(out, 'summary.md')}`)
console.log('schemata: done')
