import type { Context } from 'koa'

export default {
  index: async (ctx: Context) => {
    ctx.body = {
      message: 'Test Controller',
      ts: Date.now(),
    }
  },
}
