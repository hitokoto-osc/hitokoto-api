// Sentry, set up from the config when this module is imported: import it
// only once the config is loaded.
import os from 'node:os'
import * as Sentry from '@sentry/node'
import * as Tracing from '@sentry/tracing'
import {
  Dedupe as DedupeIntegration,
  ExtraErrorData as ExtraErrorDataIntegration,
  Transaction as TransactionIntegration,
} from '@sentry/integrations'
import nconf from 'nconf'

export { Sentry, Tracing }
const isTelemetryErrorEnabled = nconf.get('telemetry:error')
const isTelemetryPerformanceEnabled = nconf.get('telemetry:performance')
// Omitting the DSN alone lets the SDK fall back to SENTRY_DSN.
if (isTelemetryErrorEnabled || isTelemetryPerformanceEnabled) {
  Sentry.init({
    debug: Boolean(nconf.get('telemetry:debug')),
    dsn: 'https://9e3019aa154c45ba8affa9a34c7fe162@o673612.ingest.sentry.io/5768310',
    release: 'hitokoto-api@v' + nconf.get('version'),
    tracesSampler() {
      return isTelemetryPerformanceEnabled ? 0.0001 : 0
    },
    beforeSend: (event) => (isTelemetryErrorEnabled ? event : null),
    beforeSendTransaction: (event) =>
      isTelemetryPerformanceEnabled ? event : null,
    attachStacktrace: true,
    integrations: function (integrations) {
      return integrations
        .filter((integration) => {
          return (
            integration.name !== 'OnUncaughtException' &&
            (isTelemetryErrorEnabled ||
              integration.name !== 'OnUnhandledRejection')
          )
        })
        .concat([
          new Sentry.Integrations.LinkedErrors(),
          new DedupeIntegration(),
          new ExtraErrorDataIntegration(),
          new TransactionIntegration(),
        ])
    },
    serverName: nconf.get('api_name') || os.hostname(),
    environment: nconf.get('dev') ? 'development' : 'production',
  })
}

export function CaptureUncaughtException(error: Error) {
  const hub = Sentry.getCurrentHub()
  hub.withScope((scope) => {
    scope.setLevel('fatal')
    hub.captureException(error, {
      originalException: error,
      data: { mechanism: { handled: false, type: 'onUncaughtException' } },
    })
  })
}
