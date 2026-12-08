// The little of NeteaseCloudMusicApi's module interface this service uses.
export type Cookie = Record<string, string>

export interface NeteaseQuery {
  cookie?: Cookie | string
  [key: string]: unknown
}

export interface NeteaseResponse {
  status: number
  body: any
  cookie?: string[]
}

export type NeteaseRequest = (...args: unknown[]) => Promise<NeteaseResponse>

export type NeteaseModule = (
  query: NeteaseQuery & { cookie: Cookie },
  request: NeteaseRequest,
) => Promise<NeteaseResponse>
