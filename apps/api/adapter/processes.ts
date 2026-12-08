// The child processes of the primary and the receivers of their messages.
// Imported once the config is loaded (it imports src/http/primary.ts).
import path from 'node:path'
import chalk from 'chalk'
import { messages } from '@hitokoto/sentence-store'
import type { Pointer } from '@hitokoto/sentence-store'
import { WorkersBridge } from '../src/http/primary.ts'
import logging from '../src/logger.ts'
import { entryFile } from '../src/paths.ts'
import type { MessageListener, Receiver } from '../src/process.ts'

export interface ChildProcessSpec {
  path: string
  name: string
  messageListener: MessageListener
  isDev: boolean
  isProd: boolean
}

export const processes: ChildProcessSpec[] = [
  {
    // The absolute path of the process file
    path: entryFile(path.join(import.meta.dirname, '../src/cron.ts')),
    name: 'cronJob', // The name of the process module
    messageListener: (message, { event, moduleName }) => {
      // emit msg to global process route
      if (message && message.key) {
        message.from = moduleName
        event.emit('message', message, moduleName)
      }
    }, // the handler of the receiving message
    isDev: false, // if set true, this process will start only in Dev
    isProd: false, // if set true, this process will start only in prod
    // if isDev and isProd both be set false, process will both start in Dev and Prod
  },
]

export const receivers: Receiver[] = [
  {
    // a new snapshot was committed: every worker loads it
    key: messages.UPDATED,
    to: 'core',
    from: 'cronJob',
    listener: (pointer: Pointer) => {
      logging.logger.info(
        '[sentences] new snapshot ' +
          chalk.yellow(pointer.dir) +
          ', notifying workers...',
      )
      WorkersBridge.messages.broadcast({
        key: messages.UPDATED,
        data: pointer,
      })
    },
  },
  {
    key: 'loaded',
    to: 'core',
    from: 'cronJob',
    listener: () => {
      logging.logger.verbose('[init] all cronJobs are loaded. ')
    },
  },
  {
    key: 'error',
    to: 'core',
    from: 'cronJob',
    listener: (data: string) => {
      logging.logger.error(chalk.red(data))
      logging.logger.error(
        '[init] error was thrown while loading cron jobs, process existing.',
      )
      process.exit(1)
    },
  },
]
