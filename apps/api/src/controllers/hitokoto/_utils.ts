import type { Context } from 'koa'
import flatstr from 'flatstr'
import type { Picked as Hit } from '@hitokoto/sentence-store'

export type Encode = 'json' | 'js' | 'text'

const allowedEncode = new Set<unknown>(['json', 'js', 'text'])
const MIME = new Map<Encode, string>([
  ['json', 'application/json'],
  ['js', 'application/javascript'],
  ['text', 'text/plain'],
])

export const getParamEncode = (encode: unknown): Encode => {
  const tmp = encode ?? 'json'
  return allowedEncode.has(tmp) ? (tmp as Encode) : 'json'
}

export const getParamCategory = (c: string | string[] | undefined) => {
  if (!c) {
    return []
  } else if (!Array.isArray(c)) {
    c = [c]
  }
  return c
}

export const fail = (ctx: Context, msg: string, code: number) => {
  ctx.status = code > 0 ? code : 200
  ctx.body = {
    status: code,
    message: msg,
    data: [],
    ts: Date.now(),
  }
}

/** `hit` comes from SentenceIndex.pick */
export const ok = (
  ctx: Context,
  hit: Hit,
  type: Encode,
  select = '.hitokoto',
) => {
  ctx.status = 200
  ctx.body = flatstr(handleData[type](hit, select))
  ctx.type = MIME.get(type)!
}

const handleData: Record<Encode, (hit: Hit, select: string) => string> = {
  json: (hit) => hit.payload,
  js: (hit, select) =>
    `(function hitokoto(){var hitokoto=${JSON.stringify(
      hit.text,
    )};var dom=document.querySelector('${select}');Array.isArray(dom)?dom[0].innerText=hitokoto:dom.innerText=hitokoto;})()`,
  text: (hit) => hit.text,
}
