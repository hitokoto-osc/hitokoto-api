// The cron jobs to run, from src/crons (src/cron.ts).
import type { CronJobs } from '../src/cron.ts'

export default (cron: CronJobs) => [cron.updateSentences]
