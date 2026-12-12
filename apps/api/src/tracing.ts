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
// Off unless telemetry.error or telemetry.performance is turned on (both
// are off by default since 2.0, doc#79 Q10). Without a DSN Sentry sends
// nothing.
Sentry.init({
  debug: !!nconf.get('telemetry:debug') || false,
  dsn:
    isTelemetryErrorEnabled || isTelemetryPerformanceEnabled
      ? 'https://9e3019aa154c45ba8affa9a34c7fe162@o673612.ingest.sentry.io/5768310'
      : undefined,
  release: 'hitokoto-api@v' + nconf.get('version'),
  tracesSampler() {
    return isTelemetryPerformanceEnabled ? 0.0001 : 0
  },
  attachStacktrace: true,
  integrations: function (integrations) {
    return integrations
      .filter((integration) => {
        // TODO: 也许未来可以在这里进行全局捕获？
        return integration.name !== 'OnUncaughtException' // 禁止默认的错误捕获行为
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
