// Child processes of the primary (the cron job), and the routing of their
// messages to receivers (adapter/processes.ts).
import childProcess from 'node:child_process'
import type { ChildProcess } from 'node:child_process'
import { EventEmitter } from 'node:events'
import path from 'node:path'
import chalk from 'chalk'
import nconf from 'nconf'
import logging from './logger.ts'

/** A message from a child process. */
export interface ProcessMessage {
  key?: string
  to?: string
  from?: string
  matchFrom?: boolean
  data?: unknown
}

// Whether `receiver` has every property of `rule` (a rule value that is
// undefined matches a property that is present and undefined), like the
// lodash matcher used before.
function matchesRule(receiver: Receiver, rule: Record<string, unknown>) {
  return Object.entries(rule).every(([key, value]) =>
    value === undefined
      ? key in receiver &&
        (receiver as unknown as Record<string, unknown>)[key] === undefined
      : (receiver as unknown as Record<string, unknown>)[key] === value,
  )
}

export interface Receiver {
  key: string
  to: string
  from: string
  // the receiver knows the shape of the messages for its key
  listener: (data: any) => void
}

export type MessageListener = (
  message: ProcessMessage,
  context: { event: EventEmitter; moduleName: string },
) => void

const event = new EventEmitter()
export class ProcessInteract {
  routeMap: Receiver[]

  constructor(list: Receiver[]) {
    this.routeMap = Array.isArray(list) ? list : []
  }

  register() {
    const { logger } = logging
    logger.verbose('[processInteract] prepare to register receivers.')
    // DEV only
    this.routeMap.forEach((v) => {
      logger.verbose(
        '[processInteract] receiver is registered, key: ' +
          chalk.red(v.key) +
          ' , to: ' +
          chalk.yellow(v.to) +
          ' , from: ' +
          chalk.green(v.from),
      )
    })
    event.on('message', (msg: ProcessMessage) => {
      logger.verbose(
        '[processInteract] received a message, detail: ',
        chalk.grey(JSON.stringify(msg)),
      )
      if (msg && msg.key) {
        // match route
        const matchRule =
          msg.from && msg.matchFrom
            ? { key: msg.key, to: msg.to, from: msg.from }
            : { key: msg.key, to: msg.to }
        const matches = this.routeMap.find((receiver) =>
          matchesRule(receiver, matchRule),
        )
        if (matches) {
          matches.listener(msg.data)
        } else {
          logger.warn(
            '[processInteract] route key is missing, raw data: ' +
              chalk.grey(JSON.stringify(msg)),
          )
        }
      }
    })
  }
}

export class Process {
  childProcessList: Array<{ instance: ChildProcess; name: string }>

  constructor() {
    /**
     * The childProcessList is a processes' instances collection
     * struct is:
     * [
     *   {
     *     name: String, // moduleName,
     *     instance: Class/Object // the instance of the childProcess
     *   },
     *   ...
     * ]
     */
    this.childProcessList = []
  }

  get ProcessList() {
    return this.childProcessList
  }

  spawnProcess(
    execFileAbsolutePath: string,
    moduleName: string,
    messageListener: MessageListener | null = null,
  ) {
    const child = childProcess.fork(path.join(execFileAbsolutePath), {
      env: Object.assign({}, process.env, {
        HITOKOTO_ROLE: moduleName,
        dev: String(!!nconf.get('dev')),
        config_file: nconf.get('config_file'),
      }),
    })
    this.childProcessList.push({
      instance: child,
      name: moduleName,
    })
    const ml: MessageListener =
      typeof messageListener === 'function'
        ? messageListener
        : (message, { event, moduleName }) => {
            // emit msg to global process route
            if (message && message.key) {
              message.from = moduleName
              event.emit('message', message.data, moduleName)
            }
          }
    child.on('message', (message: ProcessMessage) =>
      ml(message, { event, moduleName }),
    ) // compact event
    child.on(
      'exit',
      this.handleChildProcessExitEvent(moduleName, execFileAbsolutePath, ml),
    )
  }

  handleChildProcessExitEvent(
    moduleName: string,
    path: string,
    messageListener: MessageListener,
  ) {
    return (code: number | null, signal: NodeJS.Signals | null) => {
      const { logger } = logging
      if (code === null && !signal) {
        logger.warn(
          '[' +
            moduleName +
            '] process is exited accidentally. Try to respawn it.',
        )
        // rm invalid process
        for (let i = this.childProcessList.length - 1; i >= 0; i--) {
          if (this.childProcessList[i].name === moduleName) {
            this.childProcessList.splice(i, 1)
          }
        }
        this.spawnProcess(path, moduleName, messageListener)
      } else if (code !== null && code > 0) {
        // errors might be thrown
        logger.error(
          '[' +
            moduleName +
            '] child process exited with code: ' +
            code +
            ', master process exits to ensure the stability.',
        )
        process.exit(1)
      } else if (signal) {
        // exist ignore
        logger.info(
          '[' +
            moduleName +
            '] process is exited due to receiving a signal: ' +
            chalk.blue(signal),
        )
      } // ignore exit code: 0
    }
  }
}

let processes: Process | null = null
export function staticProcess() {
  if (!processes) {
    processes = new Process()
  }
  return processes
}
