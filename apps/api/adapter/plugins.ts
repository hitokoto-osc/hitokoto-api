// The global Koa middlewares, in order. Evaluated once the config is loaded
// (src/middleware.ts); an entry is `[name, middleware]`, or `true` when a
// condition leaves it out.
import zlib from 'node:zlib'
import { bodyParser } from '@koa/bodyparser'
import cors from '@koa/cors'
import jsonp from '@hitokoto/koa-jsonp'
import respond from '@hitokoto/koa-respond'
import type { Middleware } from 'koa'
import compress from 'koa-compress'
import favicon from 'koa-favicon'
import helmet from 'koa-helmet'
import queryPretty from 'koa-query-pretty'
import nconf from 'nconf'
import logger from '../src/middlewares/logger.ts'
import performanceTracing from '../src/middlewares/performanceTracing.ts'
import recoverError from '../src/middlewares/recoverError.ts'
import requestId from '../src/middlewares/requestId.ts'
import requestsCounter from '../src/middlewares/RequestsCounter.ts'
import { asset } from '../src/paths.ts'

export type Plugins = Array<[string, Middleware] | true>

const plugins: Plugins = [
  ['respond', respond()],
  // MiddleWares
  ['requestId', requestId()],
  ['RequestsCounter', requestsCounter()],

  // Recover Error
  ['RecoverError', recoverError()],

  // Basic Plugins
  [
    'koa-helmet',
    helmet({
      crossOriginEmbedderPolicy: false,
      crossOriginResourcePolicy: {
        policy: 'cross-origin',
      },
    }),
  ],
  ['koa-query-pretty', queryPretty()],
  ['koa-jsonp', jsonp()],
  [
    '@koa/bodyparser',
    bodyParser({
      encoding: 'utf-8', // co-body's default; the typings require it
      enableTypes: ['json', 'form'],
      formLimit: '10mb',
      jsonLimit: '10mb',
    }),
  ],
  [
    '@koa/cors',
    cors({
      origin: '*',
      allowMethods: ['GET', 'HEAD', 'PUT', 'POST', 'DELETE', 'PATCH'],
      exposeHeaders: ['X-Request-Id'],
    }),
  ],
  ['koa-favicon', favicon(asset('public/favicon.ico'))],
  !nconf.get('server:compress_body') || [
    'koa-compress',
    compress({
      filter(contentType) {
        return /text/i.test(contentType)
      },
      threshold: 2048,
      gzip: {
        flush: zlib.constants.Z_SYNC_FLUSH,
      },
      deflate: {
        flush: zlib.constants.Z_SYNC_FLUSH,
      },
    }),
  ],
  ['logger', logger()],
  !nconf.get('telemetry:performance') ||
    nconf.get('dev') || ['performanceTracing', performanceTracing],
]

export default plugins
