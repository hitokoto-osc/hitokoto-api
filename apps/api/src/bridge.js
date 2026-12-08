'use strict'
// Messages between the primary and its workers, independent of how they
// travel (doc#79 Q27). Messages are `{ key, data }`. Today the only
// transport is cluster IPC; a worker_threads transport (MessagePort) would
// implement the same three calls.
//
// primary: broadcast(message), onMessage(key, (data, from) => ...)
// worker:  send(message),      onMessage(key, (data) => ...)

/** Primary side over the cluster workers (src/utils/master/workers.js). */
function clusterPrimary(workers) {
  return {
    broadcast(message) {
      workers.notify(message)
    },
    onMessage(key, handler) {
      workers.registerMessageHandler(key, (message) =>
        handler(message.data, message.from),
      )
    },
  }
}

/** Worker side over process IPC. */
const clusterWorker = {
  send(message) {
    require('./utils/worker/ipc.ts').send(message, 'bridge')
  },
  onMessage(key, handler) {
    process.on('message', (message) => {
      if (message?.key === key) handler(message.data)
    })
  },
}

module.exports = { clusterPrimary, clusterWorker }
