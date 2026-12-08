// /status helpers. The request counters live in the primary, which pushes
// the `requests` block to every worker once a second (src/requests/).

const genHitokotoStats = () => {
  const index = require('../../sentences/serving.ts').index()
  return {
    category: index.meta.categories,
    total: index.total,
    last_updated: index.meta.updated_at,
  }
}

const getRequestsStats = () => require('../../requests/status.ts').latest()

const getMemoryUsage = () => {
  let memoryUsage = 0
  Object.values(process.memoryUsage()).forEach((item) => {
    memoryUsage += parseInt(item)
  })
  return memoryUsage
}

module.exports = {
  genHitokotoStats,
  getRequestsStats,
  getMemoryUsage,
}
