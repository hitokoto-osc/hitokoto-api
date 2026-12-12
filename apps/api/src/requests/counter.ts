// Request counters, kept by the primary (doc#79 Phase 4, Q17).
//
// Workers report their increments every second; the primary adds them up,
// records the running totals once per second in a ring buffer covering the
// last 25 hours, and computes the `requests` block of /status from it (the
// same arithmetic the Redis-based version did). The totals (not the
// history) are saved to DATA_DIR/requests.json now and then and restored
// at startup.
import fs from 'node:fs'
import fsp from 'node:fs/promises'
import path from 'node:path'

// hosts listed in /status (when they have requests)
export const LIMITED_HOSTS = [
  // hitokoto.cn
  'v1.hitokoto.cn',
  'api.hitokoto.cn',
  'sslapi.hitokoto.cn',
  'international.v1.hitokoto.cn',
  // a632079's public api
  'api.a632079.me',
  'legacy.api.a632079.me',
]

const HOUR = 3600
export const SLOTS = 25 * HOUR + 2 * 60 // 25 hours of seconds, plus a margin

type Count = number | null

/** The `requests` block of /status. */
export interface Summary {
  all: {
    total: number
    past_minute: Count
    past_hour: Count
    past_day: Count
    day_map: Count[]
    five_minutes_map: Count[]
  }
  hosts: Record<
    string,
    {
      total: number
      past_minute: Count
      past_hour: Count
      past_day: Count
      day_map: Count[]
    }
  >
}

/** One worker report, or the saved totals. */
export interface Totals {
  all?: number
  hosts?: Record<string, number>
}

const seconds = (ms: number) => Math.floor(ms / 1000)
// a - b, or null when either is unknown (what parseInt(undefined) gave)
const diff = (a: Count | undefined, b: Count | undefined): Count =>
  a == null || b == null || Number.isNaN(a) || Number.isNaN(b) ? null : a - b

export class RequestCounter {
  readonly now: () => number
  total = 0
  hosts: Record<string, number> = {} // host -> total
  readonly stamps = new Float64Array(SLOTS).fill(-1) // second of each slot
  readonly ring = new Float64Array(SLOTS) // total at that second
  readonly hostRings = new Map<string, Float64Array>() // NaN: no record
  lastTick: number | null = null

  constructor({ now = Date.now }: { now?: () => number } = {}) {
    this.now = now
  }

  /** Add one worker report: { all, hosts: { host: n } }. */
  add({ all = 0, hosts = {} }: Totals = {}): void {
    if (Number.isFinite(all)) this.total += all
    for (const [host, n] of Object.entries(hosts)) {
      if (!Number.isFinite(n)) continue
      this.hosts[host] = (this.hosts[host] ?? 0) + n
    }
  }

  /** Record the totals for every second up to now. */
  tick(at = seconds(this.now())): void {
    const from =
      this.lastTick === null ? at : Math.max(this.lastTick + 1, at - SLOTS + 1)
    for (let s = from; s <= at; s++) this.#record(s)
    this.lastTick = at
  }

  #record(s: number) {
    const i = s % SLOTS
    this.stamps[i] = s
    this.ring[i] = this.total
    for (const host of Object.keys(this.hosts)) {
      let ring = this.hostRings.get(host)
      if (!ring) {
        ring = new Float64Array(SLOTS).fill(NaN)
        this.hostRings.set(host, ring)
      }
      ring[i] = this.hosts[host]
    }
  }

  /** Total at second `s`, or null if not recorded. */
  totalAt(s: number): Count {
    const i = s % SLOTS
    return this.stamps[i] === s ? this.ring[i] : null
  }

  /** Host totals at second `s` (host -> total, NaN if unknown), or null. */
  hostsAt(s: number): ((host: string) => number) | null {
    const i = s % SLOTS
    if (this.stamps[i] !== s) return null
    return (host: string) => this.hostRings.get(host)?.[i] ?? NaN
  }

  /** The `requests` block of /status. */
  summary(at = seconds(this.now())): Summary {
    const now = this.total
    const all = {
      total: now,
      past_minute: diff(now, this.totalAt(at - 60)),
      past_hour: diff(now, this.totalAt(at - HOUR)),
      past_day: diff(now, this.totalAt(at - 24 * HOUR)),
      day_map: changes(now, (k) => this.totalAt(at - k * HOUR), 25),
      five_minutes_map: changes(now, (k) => this.totalAt(at - k * 60), 6),
    }
    const hosts: Summary['hosts'] = {}
    const pastMinute = this.hostsAt(at - 60)
    const pastHour = this.hostsAt(at - HOUR)
    const pastDay = this.hostsAt(at - 24 * HOUR)
    const hourly = Array.from({ length: 25 }, (_, k) =>
      this.hostsAt(at - (k + 1) * HOUR),
    )
    for (const host of LIMITED_HOSTS) {
      const total = this.hosts[host]
      if (!total) continue
      const dayMap: Count[] = [hourly[0] ? diff(total, hourly[0](host)) : 0]
      for (let k = 0; k < hourly.length - 2; k++) {
        dayMap.push(
          hourly[k] && hourly[k + 1]
            ? diff(hourly[k]!(host), hourly[k + 1]!(host))
            : null,
        )
      }
      hosts[host] = {
        total,
        past_minute: pastMinute ? diff(total, pastMinute(host)) : null,
        past_hour: pastHour ? diff(total, pastHour(host)) : null,
        past_day: pastDay ? diff(total, pastDay(host)) : null,
        day_map: dayMap,
      }
    }
    return { all, hosts }
  }

  toJSON(): Totals {
    return { all: this.total, hosts: this.hosts }
  }

  /** Set the totals from a saved { all, hosts }. */
  restore({ all, hosts }: { all?: unknown; hosts?: unknown } = {}): void {
    this.total = Number.isFinite(Number(all)) ? Number(all) : 0
    this.hosts = {}
    for (const [host, n] of Object.entries(hosts ?? {})) {
      if (Number.isFinite(Number(n))) this.hosts[host] = Number(n)
    }
  }
}

// [now - v(1), v(1) - v(2), ..., v(count - 2) - v(count - 1)]
function changes(
  now: number,
  valueAgo: (k: number) => Count,
  count: number,
): Count[] {
  const values = Array.from({ length: count }, (_, k) => valueAgo(k + 1))
  const out = [diff(now, values[0])]
  for (let k = 0; k < count - 2; k++) out.push(diff(values[k], values[k + 1]))
  return out
}

/** Read DATA_DIR/requests.json; null when missing or unreadable. */
export function load(file: string): Totals | null {
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'))
  } catch {
    return null
  }
}

// Serialize periodic writes per file. An exit save supersedes the queue,
// including a write already in flight.
interface SaveQueue {
  next?: RequestCounter
  done: Promise<void>
}
const pending = new Map<string, SaveQueue>()

// Coalesce ticks while the disk is busy. There is at most one writer and
// one pending set of totals per file, even on a very slow volume.
export function save(file: string, counter: RequestCounter): Promise<void> {
  const active = pending.get(file)
  if (active) {
    active.next = counter
    return active.done
  }

  const queue: SaveQueue = { next: counter, done: Promise.resolve() }
  const current = () => pending.get(file) === queue
  async function drain() {
    try {
      while (queue.next && current()) {
        const next = queue.next
        delete queue.next
        await savePeriodic(file, next, current)
      }
    } finally {
      if (current()) pending.delete(file)
    }
  }
  pending.set(file, queue)
  queue.done = drain()
  return queue.done
}

async function savePeriodic(
  file: string,
  counter: RequestCounter,
  current: () => boolean,
) {
  await fsp.mkdir(path.dirname(file), { recursive: true })
  const tmp = `${file}.tmp`
  await fsp.writeFile(
    tmp,
    JSON.stringify({ ...counter.toJSON(), saved_at: new Date().toISOString() }),
  )
  // No await between checking for an exit save and committing the file.
  if (current()) fs.renameSync(tmp, file)
  else await fsp.rm(tmp, { force: true })
}

/** Same as save(), synchronously (on exit). */
export function saveSync(file: string, counter: RequestCounter) {
  pending.delete(file)
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(
    `${file}.exit.tmp`,
    JSON.stringify({ ...counter.toJSON(), saved_at: new Date().toISOString() }),
  )
  fs.renameSync(`${file}.exit.tmp`, file)
}
