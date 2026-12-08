// Smoke check for compiled binaries (binary.yml): import the bundle parser
// as the service does and read a sentence bundle directory to EOF.
//
//   parser-smoke <bundle dir>            prints {protocol, version, total}
//   parser-smoke <bundle dir> <code>     expects a ParseError with that code
//
// Exit code 0 on the expected outcome, 1 otherwise.
import { openBundle } from '@hitokoto/bundle-parser'

async function read(dir: string) {
  const bundle = await openBundle({ dir })
  await bundle.categories()
  let total = 0
  for (const record of bundle.version.sentences) {
    for await (const batch of bundle.sentences(record.key, { batch: 256 })) {
      total += batch.length
    }
  }
  return {
    protocol: bundle.version.protocol_version,
    version: bundle.version.bundle_version,
    total,
  }
}

const [dir, expectedCode] = process.argv.slice(2)
read(dir).then(
  (result) => {
    console.log(JSON.stringify(result))
    process.exitCode = expectedCode ? 1 : 0
  },
  (err) => {
    console.log(`${err.code ?? err.name}: ${err.message}`)
    process.exitCode = expectedCode && err.code === expectedCode ? 0 : 1
  },
)
