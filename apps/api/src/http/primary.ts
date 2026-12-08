// The primary's side of the HTTP server: the worker pool and the request
// counters. Imported once the config is loaded (core.js).
import { EventEmitter } from 'node:events'
import cluster from 'node:cluster'
import os from 'node:os'
import path from 'node:path'
import nconf from 'nconf'
import * as bridges from '../bridge.ts'
import Cache from '../cache.ts'
import logging from '../logger.ts'
import * as paths from '../paths.ts'
import { Workers } from '../utils/master/workers.ts'
import type { MessageHandler } from '../utils/master/workers.ts'
import * as counting from '../requests/counter.ts'
import { acceptMode, applySchedulingPolicy, listenHosts } from './accept.ts'
import type { AcceptMode } from './accept.ts'

const workersNumber: number = nconf.get('workers') || os.cpus().length
const listeningPort: number = nconf.get('server:port') || 8000

// server.accept must be applied before the cluster is set up; an invalid
// value (or server.hosts) is reported when the pool starts
let accept: AcceptMode | undefined
let hosts: string[] = []
let acceptError: unknown
try {
  accept = acceptMode(nconf.get('server:accept'))
  applySchedulingPolicy(accept, cluster)
  hosts = listenHosts(nconf.get('server:hosts'))
} catch (err) {
  acceptError = err
}

const workers = new Workers({ workersNumber, listeningPort, accept, hosts })
const bridge = bridges.clusterPrimary(workers)

// how often requests.json is written; a crash loses at most this much
const saveInterval = () =>
  Number(nconf.get('requests:save_interval_ms')) || 10 * 1000
const requestsFile = () => path.join(paths.DATA_DIR, 'requests.json')

/**
 * Totals from DATA_DIR/requests.json; on the first start after an upgrade,
 * from the Redis keys the old versions wrote (once).
 */
async function restoreRequests(counter: counting.RequestCounter) {
  const saved = counting.load(requestsFile())
  if (saved) return counter.restore(saved)
  if (!Cache.redisConfigured()) return
  try {
    const [all, hosts] = await Promise.all([
      Cache.get('requests'),
      Cache.get('requests:hosts'),
    ])
    if (all || hosts) {
      counter.restore({ all, hosts })
      logging.logger.info('[requests] imported the request totals from Redis')
    }
  } catch (err) {
    logging.logger.warn(
      `[requests] could not import the totals from Redis: ${err}`,
    )
  }
}

let saveNow = () => {}

/** Save the request totals now (on exit); a no-op before counting starts. */
export function saveRequestsSync() {
  saveNow()
}

// Count requests in the primary and push the /status summary to every
// worker once a second (doc#79 Q17).
async function startCounting() {
  const counter = new counting.RequestCounter()
  await restoreRequests(counter)
  bridge.onMessage(
    'update_requests_statistics',
    (data: Parameters<typeof counter.add>[0]) => counter.add(data),
  )
  const push = () => {
    counter.tick()
    bridge.broadcast({ key: 'requestsStatus', data: counter.summary() })
  }
  // a worker that just started gets the summary right away
  bridge.onMessage('started', push)
  setInterval(push, 1000).unref()
  const save = () =>
    counting.save(requestsFile(), counter).catch((err) => {
      logging.logger.error(
        `[requests] could not save ${requestsFile()}: ${err}`,
      )
    })
  setInterval(save, saveInterval()).unref()
  saveNow = () => counting.saveSync(requestsFile(), counter)
  return counter
}

export async function startWorkersPool() {
  if (acceptError) throw acceptError
  logging.logger.info(`[core.http.primary] server.accept: ${accept}`)
  if (nconf.get('server:host') !== undefined) {
    logging.logger.warn(
      '[core.http.primary] server.host has no effect (it never had): the server listens on all interfaces. To listen on given addresses, set server.hosts',
    )
  }
  await startCounting()
  let startedWorkers = 0
  workers.registerMessageHandler('started', () => {
    startedWorkers++
    if (startedWorkers === workersNumber) {
      logging.logger.verbose('[core.http.primary] notify workers to start jobs')
      workers.notify({
        key: 'start_job',
      })
    }
  })
  await workers.start()
  return workers
}

const bridgeEvent = new EventEmitter()
export class WorkersBridge {
  static get bridge() {
    return bridgeEvent
  }

  static get workers() {
    return workers
  }

  /** Transport-independent messaging with the workers (src/bridge.js). */
  static get messages() {
    return bridge
  }

  static registerListener(key: string, handler: MessageHandler) {
    workers.registerMessageHandler(key, handler)
  }
}
