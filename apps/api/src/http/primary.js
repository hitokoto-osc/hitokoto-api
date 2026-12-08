// This exec file is intended to impl http server entrance
const os = require('os')
const path = require('path')
const { EventEmitter } = require('events')
const nconf = require('nconf')
const { logger } = require('../logger')
const { Workers } = require('../utils/master/workers.ts')
const { clusterPrimary } = require('../bridge')
const counting = require('../requests/counter.ts')
const { acceptMode, applySchedulingPolicy } = require('./accept')
module.exports = exports = {}

const workersNumber = nconf.get('workers') || os.cpus().length
const listeningPort = nconf.get('server:port') || 8000

// server.accept must be applied before the cluster is set up; an invalid
// value is reported when the pool starts
let accept
let acceptError
try {
  accept = acceptMode(nconf.get('server:accept'))
  applySchedulingPolicy(accept, require('cluster'))
} catch (err) {
  acceptError = err
}

const workers = new Workers({ workersNumber, listeningPort, accept })
const bridge = clusterPrimary(workers)

// how often requests.json is written; a crash loses at most this much
const saveInterval = () =>
  Number(nconf.get('requests:save_interval_ms')) || 10 * 1000
const requestsFile = () =>
  path.join(require('../paths').DATA_DIR, 'requests.json')

/**
 * Totals from DATA_DIR/requests.json; on the first start after an upgrade,
 * from the Redis keys the old versions wrote (once).
 */
async function restoreRequests(counter) {
  const saved = counting.load(requestsFile())
  if (saved) return counter.restore(saved)
  const Cache = require('../cache')
  if (!Cache.redisConfigured()) return
  try {
    const [all, hosts] = await Promise.all([
      Cache.get('requests'),
      Cache.get('requests:hosts'),
    ])
    if (all || hosts) {
      counter.restore({ all, hosts })
      logger.info('[requests] imported the request totals from Redis')
    }
  } catch (err) {
    logger.warn(`[requests] could not import the totals from Redis: ${err}`)
  }
}

// Count requests in the primary and push the /status summary to every
// worker once a second (doc#79 Q17).
async function startCounting() {
  const counter = new counting.RequestCounter()
  await restoreRequests(counter)
  bridge.onMessage('update_requests_statistics', (data) => counter.add(data))
  const push = () => {
    counter.tick()
    bridge.broadcast({ key: 'requestsStatus', data: counter.summary() })
  }
  // a worker that just started gets the summary right away
  bridge.onMessage('started', push)
  setInterval(push, 1000).unref()
  const save = () =>
    counting.save(requestsFile(), counter).catch((err) => {
      logger.error(`[requests] could not save ${requestsFile()}: ${err}`)
    })
  setInterval(save, saveInterval()).unref()
  exports.saveRequestsSync = () => counting.saveSync(requestsFile(), counter)
  return counter
}

/** Save the request totals now (on exit); a no-op before counting starts. */
exports.saveRequestsSync = () => {}

exports.startWorkersPool = async () => {
  if (acceptError) throw acceptError
  logger.info(`[core.http.primary] server.accept: ${accept}`)
  await startCounting()
  let startedWorkers = 0
  workers.registerMessageHandler('started', (message) => {
    startedWorkers++
    if (startedWorkers === workersNumber) {
      logger.verbose('[core.http.primary] notify workers to start jobs')
      workers.notify({
        key: 'start_job',
      })
    }
  })
  await workers.start()
  return workers
}

const bridgeEvent = new EventEmitter()
exports.WorkersBridge = class WorkersBridge {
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

  static registerListener(key, handler) {
    workers.registerMessageHandler(key, handler)
  }
}
