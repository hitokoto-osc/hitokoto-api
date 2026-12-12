// JSON Schemas of the sentence bundle, from @hitokoto/bundle-parser (draft 2020-12).
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import Ajv2020 from 'ajv/dist/2020.js'

const ajv = new Ajv2020({ allErrors: true })
// formats used by the generated schemas
const integer = (min, max) => ({
  type: 'number',
  validate: (n) => Number.isInteger(n) && n >= min && n <= max,
})
ajv.addFormat('uint32', integer(0, 2 ** 32 - 1))
ajv.addFormat('uint64', integer(0, Number.MAX_SAFE_INTEGER))
ajv.addFormat(
  'int64',
  integer(Number.MIN_SAFE_INTEGER, Number.MAX_SAFE_INTEGER),
)
ajv.addFormat(
  'date-time',
  /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/i,
)

/** validator for one of sentence, sentences, category, categories, version */
export function schema(name) {
  const file = fileURLToPath(
    import.meta.resolve(
      `@hitokoto/bundle-parser/json-schema/${name}.schema.json`,
    ),
  )
  return ajv.compile(JSON.parse(readFileSync(file, 'utf8')))
}
