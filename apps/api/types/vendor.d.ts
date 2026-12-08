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
