// Single entry for `bun build --compile`: the binary re-executes itself for
// the cron child process and the cluster workers, so pick the role here.
const cluster = require('cluster')
if (process.env.HITOKOTO_ROLE === 'cronJob') require('./src/cron')
else if (cluster.isWorker) require('./src/http/worker')
else require('./core')
