const flatstr = require('flatstr')

module.exports = exports = {}
const allowedEncode = new Set(['json', 'js', 'text'])
const MIME = new Map([
  ['json', 'application/json'],
  ['js', 'application/javascript'],
  ['text', 'text/plain'],
])

exports.getParamEncode = (encode) => {
  const tmp = encode ?? 'json'
  return allowedEncode.has(tmp) ? tmp : 'json'
}

exports.getParamCategory = (c) => {
  if (!c) {
    return []
  } else if (!Array.isArray(c)) {
    c = [c]
  }
  return c
}

exports.fail = (ctx, msg, code) => {
  ctx.status = code > 0 ? code : 200
  ctx.body = {
    status: code,
    message: msg,
    data: [],
    ts: Date.now(),
  }
}

/** @param {{payload: string, text: string}} hit from SentenceIndex.pick */
exports.ok = (ctx, hit, type, select = '.hitokoto') => {
  ctx.status = 200
  ctx.body = flatstr(handleData[type](hit, select))
  ctx.type = MIME.get(type)
}

const handleData = {
  json: (hit) => hit.payload,
  js: (hit, select) =>
    `(function hitokoto(){var hitokoto=${JSON.stringify(
      hit.text,
    )};var dom=document.querySelector('${select}');Array.isArray(dom)?dom[0].innerText=hitokoto:dom.innerText=hitokoto;})()`,
  text: (hit) => hit.text,
}
