// /status helpers. The request counters live in the primary, which pushes
// the `requests` block to every worker once a second (src/requests/).
import * as serving from '../../sentences/serving.ts'
import * as status from '../../requests/status.ts'

const genHitokotoStats = () => {
  const index = serving.index()!
  return {
    category: index.meta.categories,
    total: index.total,
    last_updated: index.meta.updated_at,
  }
}

const getRequestsStats = () => status.latest()

const getMemoryUsage = () => {
  let memoryUsage = 0
  Object.values(process.memoryUsage()).forEach((item) => {
    memoryUsage += item
  })
  return memoryUsage
}

export { genHitokotoStats, getRequestsStats, getMemoryUsage }
