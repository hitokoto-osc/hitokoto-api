import bytes from 'bytes'
import chalk from 'chalk'
import humanize from 'humanize-number'
import Counter from 'passthrough-counter'
import type { Context, Middleware } from 'koa'
import logging from '../logger.js'

/**
 * Color map.
 */

const colorCodes: Record<
  number,
  'magenta' | 'red' | 'yellow' | 'cyan' | 'green'
> = {
  7: 'magenta',
  5: 'red',
  4: 'yellow',
  3: 'cyan',
  2: 'green',
  1: 'green',
  0: 'yellow',
}

/**
 * Development logger.
 */

export default function dev(): Middleware {
  return async function (ctx, next) {
    // request
    const start = Date.now()
    logging.logger.verbose(
      '[web] ' +
        chalk.gray('<--') +
        ' ' +
        chalk.bold('%s') +
        ' ' +
        chalk.gray('%s') +
        ' ' +
        chalk.gray('%s'),
      ctx.method,
      ctx.originalUrl,
      ctx.reqId,
    )

    try {
      await next()
    } catch (err) {
      // log uncaught downstream errors
      log(ctx, start, null, err as LoggedError)
      throw err
    }

    // calculate the length of a streaming response
    // by intercepting the stream with a counter.
    // only necessary if a content-length header is currently not set.
    const length = ctx.response.length
    const body = ctx.body as NodeJS.ReadableStream | null
    let counter: (NodeJS.ReadWriteStream & { length: number }) | undefined
    if (length == null && body && body.readable) {
      counter = Counter()
      ctx.body = body.pipe(counter).on('error', ctx.onerror)
    }

    // log when the response is finished or closed,
    // whichever happens first.
    const res = ctx.res

    const onfinish = done.bind(null, 'finish')
    const onclose = done.bind(null, 'close')

    res.once('finish', onfinish)
    res.once('close', onclose)

    function done(event: string) {
      res.removeListener('finish', onfinish)
      res.removeListener('close', onclose)
      log(ctx, start, counter ? counter.length : length, null, event)
    }
  }
}

/**
 * Log helper.
 */

interface LoggedError {
  isBoom?: boolean
  output?: { statusCode: number }
  status?: number
}

function log(
  ctx: Context,
  start: number,
  len: number | null | undefined,
  err: LoggedError | null,
  event?: string,
) {
  // get the status code of the response
  const status = err
    ? err.isBoom
      ? err.output!.statusCode
      : err.status || 500
    : ctx.status || 404

  // set the color of the status code; as it has always been, `colorCodes.s`
  // is not `colorCodes[s]`, so every status is yellow
  const s = (status / 100) | 0
  const color = (colorCodes as Record<string, unknown>).s ? s : 0

  // get the human readable response length
  let length: string
  if (~[204, 205, 304].indexOf(status)) {
    length = ''
  } else if (len == null) {
    length = '-'
  } else {
    length = (bytes(len) ?? '').toLowerCase()
  }

  const upstream = err
    ? chalk.red('xxx')
    : event === 'close'
      ? chalk.yellow('-x-')
      : chalk.gray('-->')
  logging.logger.verbose(
    '[web] ' +
      upstream +
      ' ' +
      chalk.bold('%s') +
      ' ' +
      chalk.gray('%s') +
      ' ' +
      chalk[colorCodes[color]]('%s') +
      ' ' +
      chalk.gray('%s') +
      ' ' +
      chalk.gray('%s'),
    ctx.method,
    ctx.originalUrl,
    status,
    time(start),
    length,
  )
}

/**
 * Show the response time in a human readable format.
 * In milliseconds if less than 10 seconds,
 * in seconds otherwise.
 */

function time(start: number) {
  const delta = Date.now() - start
  return humanize(delta < 10000 ? delta + 'ms' : Math.round(delta / 1000) + 's')
}
