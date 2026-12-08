// Worker side: the latest `requests` block of /status pushed by the primary
// once a second (src/http/primary.js).
import * as bridge from '../bridge.ts'
import type { Summary } from './counter.ts'

let current: Summary = {
  all: {
    total: 0,
    past_minute: null,
    past_hour: null,
    past_day: null,
    day_map: [],
    five_minutes_map: [],
  },
  hosts: {},
}

let listening = false

export function listen(): void {
  if (listening) return
  listening = true
  bridge.clusterWorker.onMessage('requestsStatus', (data: Summary) => {
    current = data
  })
}

/** The summary last received from the primary. */
export const latest = (): Summary => current
