// Messages between the primary and its workers, independent of how they
// travel (doc#79 Q27). Messages are `{ key, data }`. Today the only
// transport is cluster IPC; a worker_threads transport (MessagePort) would
// implement the same three calls.
//
// primary: broadcast(message), onMessage(key, (data, from) => ...)
// worker:  send(message),      onMessage(key, (data) => ...)
import type { Workers } from './utils/master/workers.ts'
import { send } from './utils/worker/ipc.ts'

export type Message = {
  key: string
  data?: unknown
}

/** Primary side over the cluster workers (src/utils/master/workers.ts). */
export function clusterPrimary(workers: Workers) {
  return {
    broadcast(message: Message) {
      workers.notify(message)
    },
    // the handlers know the shape of the messages they registered for
    onMessage<T = any>(key: string, handler: (data: T, from: number) => void) {
      workers.registerMessageHandler(key, (message) =>
        handler(message.data as T, message.from as number),
      )
    },
  }
}

/** Worker side over process IPC. */
export const clusterWorker = {
  send(message: Message) {
    send(message, 'bridge')
  },
  onMessage<T = any>(key: string, handler: (data: T) => void) {
    process.on('message', (message: Partial<Message> | undefined) => {
      if (message?.key === key) handler(message.data as T)
    })
  },
}
