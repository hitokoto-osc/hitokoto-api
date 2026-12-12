// Untyped dependencies.
declare module 'passthrough-counter' {
  function Counter(): NodeJS.ReadWriteStream & { length: number }
  export default Counter
}

declare module 'humanize-number' {
  function humanize(value: number | string): string
  export default humanize
}

declare module 'flatstr' {
  function flatstr(s: string): string
  export default flatstr
}

declare module 'koa-query-pretty' {
  import type { Middleware } from 'koa'
  export default function queryPretty(): Middleware
}

declare module '@hitokoto/koa-jsonp' {
  import type { Middleware } from 'koa'
  export default function jsonp(options?: object): Middleware
}

declare module '@hitokoto/koa-respond' {
  import type { Middleware } from 'koa'
  export default function respond(options?: object): Middleware
}

declare module 'nconf-yaml' {
  const format: {
    parse(text: string): unknown
    stringify(value: unknown): string
  }
  export default format
}
