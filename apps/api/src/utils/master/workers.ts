import cluster from 'node:cluster'
import type { ClusterSettings, Worker } from 'node:cluster'
import { EventEmitter } from 'node:events'
import path from 'node:path'
import chalk from 'chalk'
import nconf from 'nconf'
import logging from '../../logger.ts'
import * as paths from '../../paths.ts'

/** A message between the primary and a worker; `from` is the worker pid. */
export interface WorkerMessage {
  key: string
  data?: any
  from?: number
  [key: string]: unknown
}

export type MessageHandler = (message: WorkerMessage) => unknown

function setupCluster(params: ClusterSettings) {
  cluster.setupMaster({
    exec: paths.entryFile(
      path.join(import.meta.dirname, '../../http', './worker.ts'),
    ),
    ...params,
  })
}

export interface WorkersSettings {
  workersNumber: number
  listeningPort: number
  accept?: string
  hosts?: string[]
}

export class Workers {
  workersNumbers = 0 // workers numbers
  listeningPort = 8000 // workers listening port
  accept: string
  hosts: string[]
  configFile = ''
  isDev = false // debug mode
  _workers: Record<string, Worker> = {} // store workers instance
  env: Record<string, unknown> = {} // worker env
  messagesHandler: MessagesHandler
  constructor({
    workersNumber,
    listeningPort,
    accept = 'primary',
    hosts = [],
  }: WorkersSettings) {
    this.workersNumbers = workersNumber
    this.listeningPort = listeningPort
    this.accept = accept
    this.hosts = hosts
    this.configFile = nconf.get('config_file')
    this.isDev = !!nconf.get('dev')
    this.env = { dev: this.isDev, config_file: this.configFile }
    const workers = new Proxy<Record<string, Worker>>(
      {},
      {
        get(target, key, receiver) {
          return Reflect.get(target, key, receiver)
        },
        set: (target, key, value) => {
          this._notifyWorkersChanged(value)
          return Reflect.set(target, key, value)
        },
      },
    ) // Hook cluster 的 worker 变量
    // cluster.workers is read-only in the typings, not at runtime
    ;(cluster as { workers?: Record<string, Worker> }).workers = workers
    this._workers = workers
    this.messagesHandler = new MessagesHandler(this._workers, workersNumber)
    setupCluster({})
  }

  _notifyWorkersChanged(newLength: unknown) {
    this.messagesHandler._notifyWorkersChanged(newLength)
  }

  registerMessageHandler(key: string, messageHandler: MessageHandler) {
    this.messagesHandler.register(key, messageHandler)
  }

  get workers() {
    return this._workers
  }

  // Start workers
  async start() {
    logging.logger.verbose(
      '[core.http.primary.Workers] %d workers will be spawned.',
      this.workersNumbers,
    )
    logging.logger.info(
      '[core.http.primary.Workers] web server will listen on ' +
        (this.hosts.length ? this.hosts.join(', ') : 'all interfaces') +
        ', port: ' +
        chalk.yellow(this.listeningPort),
    )
    for (let i = 0; i < this.workersNumbers; i++) {
      this.spawnWorker()
    }
    logging.logger.info('[core.http.primary.Workers] all workers are spawned.')
  }

  // Spawn Worker
  spawnWorker() {
    const worker = cluster.fork(this.env)
    logging.logger.verbose(
      `[core.http.Primary.Workers] worker process(${chalk.yellow(
        'pid',
      )}: ${chalk.blue(worker.process.pid)}) is spawned.`,
    )
    // this._workers.push({ instance: worker, pid: worker.process.pid })
    // handle worker event
    worker.on('message', (message: WorkerMessage) => {
      message.from = worker.process.pid
      this.messageHandle(message)
    })
    worker.on('error', (err: Error) => {
      logging.logger.error(
        `[core.http.primary.Workers] worker process(${chalk.yellow(
          'pid',
        )}: ${chalk.blue(worker.process.pid)}) occur error: \n %s`,
        err.stack,
      )
      throw err
    })
    worker.on('exit', this.handleExitEvent(worker.process.pid!))
    // start the server once the worker listens for messages: it loads its
    // code asynchronously (entry.ts imports the role's module), and a
    // message sent before would be lost on Bun
    const onReady = (message: WorkerMessage) => {
      if (message?.key !== 'worker_ready') return
      worker.off('message', onReady)
      worker.send({
        key: 'start_server',
        data: {
          port: this.listeningPort,
          accept: this.accept,
          hosts: this.hosts,
        },
      })
    }
    worker.on('message', onReady)
  }

  notify(message: WorkerMessage) {
    for (const workerID in this._workers) {
      this._workers[workerID].send(message)
    }
  }

  // Handle worker messages
  messageHandle(message: WorkerMessage) {
    this.messagesHandler.handle(message)
  }

  // Handle Worker Exited event
  handleExitEvent(pid: number) {
    return (code: number | null, signal: string | null) => {
      if (code === null && !signal) {
        logging.logger.error(
          `[core.http.primary.Workers] worker(${chalk.yellow(
            'pid',
          )}: ${chalk.blue(pid)}) is exited accidentally. Try to respawn it.`,
        )
        //  _.remove(this._workers, { pid })
        this.spawnWorker() // 重新生成工作进程
      } else if (code !== null && code > 0) {
        // errors might be thrown
        const errMsg = `[core.http.primary.Workers] worker process(${chalk.yellow(
          'pid',
        )}: ${chalk.blue(
          pid,
        )}) exited with code: ${code}, master process exits to ensure the stability.`
        logging.logger.error(errMsg)
        throw new Error(errMsg) // 抛出 uncaughtException 来让进程可控得中断
      } else if (signal) {
        // exit ignore
        logging.logger.info(
          `[core.http.primary.Workers] worker process(${chalk.yellow(
            'pid',
          )}: ${chalk.blue(
            pid,
          )})  is exited due to receiving a signal: ${chalk.blue(signal)}`,
        )
      } // ignore exit code: 0
    }
  }
}

export class MessagesHandler {
  init: boolean
  workersTarget: number
  _workers: Record<string, Worker>
  messageEvent: EventEmitter
  currentStartIndicator: number

  /**
   * @param workers cluster workers object
   * @param configuredWorkersTarget
   */
  constructor(
    workers: Record<string, Worker>,
    configuredWorkersTarget: number,
  ) {
    this.init = true
    this.workersTarget = configuredWorkersTarget
    this._workers = workers // Worker Instance maps
    this.messageEvent = new EventEmitter()
    this._handleMessageEvent(this.messageEvent)

    this.currentStartIndicator = 0
  }

  register(key: string, handler: MessageHandler) {
    this.messageEvent.on(key, handler)
  }

  // default handle
  _handleMessageEvent(event: EventEmitter) {
    event.on('started', async ({ from }: WorkerMessage) => {
      // worker started event
      logging.logger.verbose(
        `[core.http.primary.Workers] worker process(${chalk.yellow(
          'pid',
        )}: ${chalk.blue(from)}) start handle requests.`,
      )
      this.currentStartIndicator++
      if (this.init && this.currentStartIndicator === this.workersTarget) {
        logging.logger.info(
          `[core.http.primary.Workers] spawn ${this.workersTarget} workers successfully, and all workers start to handle requests.`,
        )
        if (process.send) {
          // test only
          process.send({
            key: 'started',
          })
        }
      }
    })
    event.on('error', (err: Error) => {
      throw err
    })
  }

  _notifyWorkersChanged(newLength: unknown) {
    if (!this.init) {
      logging.logger.verbose(
        '[core.http.primary.Workers] workers number changed, current: %d. configured: %d',
        this.workersTarget,
        newLength,
      )
    }
  }

  finishedInit() {
    this.init = false
  }

  handle(message: WorkerMessage) {
    this.messageEvent.emit(message.key, message)
  }
}
