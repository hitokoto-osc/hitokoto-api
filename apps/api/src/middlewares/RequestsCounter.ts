// Counts the requests a worker serves and reports them to the primary
// every `requests.dump_interval` ms (src/requests/counter.ts adds them up).
import { setTimeout as sleep } from 'node:timers/promises'
import nconf from 'nconf'
import type { Middleware } from 'koa'
import * as bridge from '../bridge.ts'
import logging from '../logger.ts'

const dumpInterval = parseInt(nconf.get('requests:dump_interval')) || 1000
const allowedHost = new Set<string>(nconf.get('requests:hosts') || [])

class RequestsStatistic {
  all = 0
  hosts: Record<string, number> = {}

  checkHostValid(host: string) {
    return allowedHost.has(host)
  }

  addRequest(host?: string) {
    this.all++
    if (host) this.hosts[host] = (this.hosts[host] ?? 0) + 1
  }

  clear() {
    this.hosts = {}
    this.all = 0
  }

  dump() {
    return { all: this.all, hosts: this.hosts }
  }
}

const temporaryRequests = new RequestsStatistic()

nconf.set('emitRequestsLoopTerminalSignal', false)
async function emitRequests() {
  while (true) {
    // 用于解决堆栈溢出问题；提供一个终止信号用于终止
    if (nconf.get('emitRequestsLoopTerminalSignal')) break
    bridge.clusterWorker.send({
      key: 'update_requests_statistics',
      data: temporaryRequests.dump(),
    })
    temporaryRequests.clear()
    await sleep(dumpInterval)
  }
}

process.on('message', (msg: { key?: string }) => {
  if (msg?.key === 'start_job') {
    emitRequests().catch((err) => {
      throw err
    })
    logging.logger.verbose(`[http.Worker] RequestsCounter IPC job started.`)
  }
})

export default function requestsCounter(): Middleware {
  return async (ctx, next) => {
    await next()
    const host = String(ctx.request.host)
    temporaryRequests.addRequest(
      temporaryRequests.checkHostValid(host) ? host : undefined,
    )
  } // add counter
}
