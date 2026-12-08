// Where and how the workers accept connections: `server.hosts` (doc#79
// Q11) and `server.accept` (Q27).
//
//   primary    Node's default cluster scheduling: on Linux and macOS the
//              primary accepts and hands connections round-robin to the
//              workers (SCHED_RR); on Windows the OS distributes them
//   shared     every worker accepts on the shared socket (SCHED_NONE)
//   reuseport  every worker binds its own socket with SO_REUSEPORT and
//              the kernel balances; Node on Linux only
//
// Under Bun each worker binds its own port anyway, so the setting changes
// nothing there; `reuseport` is refused so that it is not mistaken for
// working.

export const MODES = ['primary', 'shared', 'reuseport'] as const
export type AcceptMode = (typeof MODES)[number]

export class AcceptConfigError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'AcceptConfigError'
  }
}

/**
 * `server.hosts`: the addresses every worker listens on, in a list (YAML,
 * or JSON in an environment variable) or a string separated by commas or
 * spaces. Unset or empty: all interfaces, as before 2.0. Throws
 * AcceptConfigError on anything else.
 */
export function listenHosts(value: unknown): string[] {
  if (value === undefined || value === null || value === '') return []
  const list = typeof value === 'string' ? value.split(/[\s,]+/) : value
  const valid =
    Array.isArray(list) &&
    list.every((host) => typeof host === 'string' && host.trim() !== '')
  if (!valid && typeof value !== 'string') {
    throw new AcceptConfigError(
      `server.hosts must be a list of addresses; got ${JSON.stringify(value)}`,
    )
  }
  const hosts = (list as string[]).map((host) => host.trim()).filter(Boolean)
  return [...new Set(hosts)]
}

/** The configured mode; throws AcceptConfigError when it cannot be used. */
export function acceptMode(
  value: unknown,
  {
    platform = process.platform as string,
    bun = !!process.versions.bun,
  }: { platform?: string; bun?: boolean } = {},
): AcceptMode {
  const mode = value === undefined || value === '' ? 'primary' : value
  if (!(MODES as readonly unknown[]).includes(mode)) {
    throw new AcceptConfigError(
      `server.accept must be one of ${MODES.join(', ')}; got ${JSON.stringify(
        value,
      )}`,
    )
  }
  if (mode === 'reuseport' && (platform !== 'linux' || bun)) {
    throw new AcceptConfigError(
      `server.accept "reuseport" needs Node on Linux (running ${
        bun ? 'Bun' : 'Node'
      } on ${platform}); use "primary" or "shared"`,
    )
  }
  return mode as AcceptMode
}

/** Set the cluster scheduling policy; call before the first fork. */
export function applySchedulingPolicy(
  mode: AcceptMode,
  cluster: { schedulingPolicy: number; SCHED_NONE: number },
) {
  if (mode === 'shared' || mode === 'reuseport') {
    // reuseport: workers listen on their own sockets, so the primary must
    // not accept for them
    cluster.schedulingPolicy = cluster.SCHED_NONE
  }
}

/** Arguments for server.listen() in a worker; no host: all interfaces. */
export function listenOptions(mode: AcceptMode, port: number, host?: string) {
  return {
    port,
    ...(host === undefined ? {} : { host }),
    ...(mode === 'reuseport' ? { exclusive: true, reusePort: true } : {}),
  }
}
