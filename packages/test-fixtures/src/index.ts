// @hitokoto/test-fixtures: fixed sentence bundles, broken bundles and the
// static server that serves them, for the tests of every package
// (doc#79 Q4). Private; a devDependency only.
export { FIXTURES_DIR, fixtureDir } from './paths.ts'
export {
  BASE_URL,
  PORT,
  bundleURL,
  latestURL,
  setLatest,
  start,
  stop,
} from './server.ts'
