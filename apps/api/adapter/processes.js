// This file is a map of child processes
const path = require('path')
const chalk = require('chalk')
const { messages } = require('@hitokoto/sentence-store')
const { logger } = require('../src/logger')
const { WorkersBridge } = require('../src/http/primary.ts')
module.exports = {
  processes: [
    {
      // The absolute path of the process file
      path: require('../src/paths').entryFile(
        path.join(__dirname, '../src/cron.js'),
      ),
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
  ],
  receivers: [
    {
      // a new snapshot was committed: every worker loads it
      key: messages.UPDATED,
      to: 'core',
      from: 'cronJob',
      listener: (pointer) => {
        logger.info(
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
      listener: (message, moduleName) => {
        logger.verbose('[init] all cronJobs are loaded. ')
      },
    },
    {
      key: 'error',
      to: 'core',
      from: 'cronJob',
      listener: (data, moduleName) => {
        logger.error(chalk.red(data))
        logger.error(
          '[init] error was thrown while loading cron jobs, process existing.',
        )
        process.exit(1)
      },
    },
  ],
}
