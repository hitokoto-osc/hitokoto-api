const { version } = require('../apps/api/package.json')
if (!version || process.argv[2] !== `v${version}`) {
  console.error(`Expected tag v${version} from apps/api/package.json`)
  process.exitCode = 1
}
