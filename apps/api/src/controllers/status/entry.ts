import type { Context } from 'koa'
import pkg from '../../../package.json' with { type: 'json' }
import os from 'node:os'
import nconf from 'nconf'
import { genHitokotoStats, getRequestsStats, getMemoryUsage } from './_util.ts'

export default async (ctx: Context) => {
  const hitokoto = genHitokotoStats()
  const requests = getRequestsStats()
  const memoryUsage = getMemoryUsage()
  ctx.body = {
    name: 'hitokoto', // the package is @hitokoto/api; the API keeps its name
    version: pkg.version,
    message: 'Love us? donate at https://hitokoto.cn/donate',
    website: 'https://hitokoto.cn',
    server_id: nconf.get('api_name') ? nconf.get('api_name') : 'unallocated',
    server_status: {
      memory: {
        total: os.totalmem() / (1024 * 1024),
        free: os.freemem() / (1024 * 1024),
        usage: memoryUsage / (1024 * 1024),
      },
      // cpu: os.cpus(),
      load: os.loadavg(),
      hitokoto,
    },
    requests,
    feedback: {
      Kuertianshi: 'i@loli.online',
      freejishu: 'i@freejishu.com',
      a632079: 'a632079@qq.com',
      ada: 'adaxh@qq.com',
    },
    copyright:
      'MoeCraft © ' +
      new Date().getFullYear() +
      ' All Rights Reserved. Powered by Teng-koa. Open Source at https://github.com/hitokoto-osc/hitokoto-api .',
    now: new Date(Date.now()).toString(),
    ts: Date.now(),
  }
}
