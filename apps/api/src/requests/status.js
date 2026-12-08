'use strict'
// Worker side: the latest `requests` block of /status pushed by the primary
// once a second (src/http/primary.js).
const { clusterWorker } = require('../bridge')

let latest = {
  all: {
    total: 0,
    past_minute: null,
    past_hour: null,
    past_day: null,
    day_map: [],
    five_minutes_map: [],
  },
  hosts: {},
}

let listening = false
function listen() {
  if (listening) return
  listening = true
  clusterWorker.onMessage('requestsStatus', (data) => {
    latest = data
  })
}

module.exports = {
  listen,
  /** The summary last received from the primary. */
  latest: () => latest,
}
