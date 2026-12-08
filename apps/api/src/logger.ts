import fs from 'node:fs'
import path from 'node:path'
import nconf from 'nconf'
import winston from 'winston'
import type { Logger } from 'winston'
import { DATA_DIR } from './paths.ts'

function getLogFilePath() {
  const logFile =
    nconf.get('log_path') || path.join(DATA_DIR, 'logs', 'hitokoto_error.log')

  // createDir while running at docker
  const dirPath = path.join(logFile, '../')
  if (!fs.existsSync(dirPath)) fs.mkdirSync(dirPath, { recursive: true })
  if (!fs.existsSync(logFile)) fs.writeFileSync(logFile, '')
  return logFile
}

function getConsoleFormatter() {
  const formatList = [
    winston.format.colorize({
      all: !!nconf.get('log-colorize'),
    }),
    winston.format.timestamp({
      format: () => {
        const date = new Date()
        return nconf.get('json_logging')
          ? date.toJSON()
          : date.toISOString() + ' [' + process.pid + ']'
      },
    }),
    winston.format.splat(),
  ]
  if (nconf.get('json_logging')) {
    formatList.push(
      winston.format.prettyPrint(),
      winston.format.json(),
      winston.format.printf((info) => {
        if ((info.message as object)?.constructor === Object) {
          info.message = JSON.stringify(info.message, null, 4)
        }
        return `${info.level}: ${info.message}`
      }),
    )
  } else {
    formatList.push(
      winston.format.printf((info) => {
        return `${info.timestamp} - ${info.level}: ${info.message}`
      }),
    )
  }
  return winston.format.combine(...formatList)
}

/**
 * The shared logger. Read `logging.logger` when logging, not once at
 * import: SetupLogger and setLogger replace it.
 */
const logging = {
  logger: winston.createLogger({
    level: 'verbose',
  }),
}
export default logging

function getCurrentLevel() {
  return nconf.get('dev') ? 'verbose' : 'info'
}

/**
 * Factory: a logger writing to the console and, when `logFile` is given,
 * errors to that file. Options default to the current config.
 */
export function createLogger({
  level = getCurrentLevel(),
  logFile,
  console = true,
}: { level?: string; logFile?: string; console?: boolean } = {}): Logger {
  const logger = winston.createLogger({ level })
  if (console) {
    logger.add(
      new winston.transports.Console({
        format: getConsoleFormatter(),
        handleExceptions: false,
        stderrLevels: ['error'],
      }),
    )
  }
  if (logFile) {
    logger.add(
      new winston.transports.File({
        filename: logFile,
        level: 'error', // strict log level
        handleExceptions: false,
        maxsize: 5242880,
        maxFiles: 10,
      }),
    )
  }
  return logger
}

/** Injection point: replace the shared logger. */
export function setLogger(logger: Logger): Logger {
  logging.logger = logger
  return logger
}

/** The logger the config asks for (console, and errors to the log file). */
export async function SetupLogger() {
  setLogger(createLogger({ logFile: getLogFilePath() }))
}
