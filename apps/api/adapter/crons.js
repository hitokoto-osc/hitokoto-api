// Register Cron Event
module.exports = (cron) => {
  // return true
  return [
    // Register cron
    cron.updateSentences,
    // cron.checkUpdate
  ]
}
