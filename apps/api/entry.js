// Single entry for every role: the primary, the cron child process and the
// cluster workers. `bun build --compile` and tsdown both start here; the
// binary or the bundle re-executes itself for the children, so pick the
// role here.
const cluster = require('cluster')
const { isCompiled } = require('./src/paths')
// In a tsdown bundle the source files of the children do not exist: fork
// and cluster.fork() this entry instead (src/paths.js entryFile()). A Bun
// binary re-executes itself whatever path it is given.
if (!isCompiled) process.env.HITOKOTO_ENTRY ??= __filename
if (process.env.HITOKOTO_ROLE === 'cronJob') require('./src/cron')
else if (cluster.isWorker) require('./src/http/worker.ts')
else require('./core')
