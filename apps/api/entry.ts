// Single entry for every role: the primary, the cron child process and the
// cluster workers. `bun build --compile` and tsdown both start here; the
// binary or the bundle re-executes itself for the children, so pick the
// role here.
import cluster from 'node:cluster'
import { isCompiled } from './src/paths.ts'

// In a tsdown bundle the source files of the children do not exist: fork
// and cluster.fork() this entry instead (src/paths.ts entryFile()). A Bun
// binary re-executes itself whatever path it is given.
if (!isCompiled) process.env.HITOKOTO_ENTRY ??= import.meta.filename
if (process.env.HITOKOTO_ROLE === 'cronJob') await import('./src/cron.ts')
else if (cluster.isWorker) await import('./src/http/worker.ts')
else await import('./core.ts')
