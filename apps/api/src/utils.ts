// Turn a thrown error into the JSON body of an error response.
import _ from 'lodash'

type ErrorLike = Record<string, unknown> & {
  status?: number
  statusCode?: number
}
type Formatted = Record<string, unknown>
type Formatter = (err: ErrorLike, acum: Formatted) => Formatted

const DEFAULT_PROPERTIES = ['name', 'message', 'stack', 'type']

const toErrorObject = _.curry(
  (err: ErrorLike, acum: Formatted, propertyName: string): Formatted => {
    return err[propertyName]
      ? Object.assign({}, acum, {
          [propertyName]: err[propertyName],
        })
      : acum
  },
)

const DEFAULT_FORMATTING_PIPELINE: {
  preFormat: Formatter
  format: Formatter
  postFormat: Formatter | null
} = Object.freeze({
  // Set all enumerable properties of error onto the object
  preFormat: (err: ErrorLike) => Object.assign({}, err),
  // Add default custom properties to final error object
  format: function (err: ErrorLike, preFormattedError: Formatted) {
    const formattedError = DEFAULT_PROPERTIES.reduce(toErrorObject(err), {})
    return Object.assign({}, preFormattedError, formattedError, {
      status: err.status || err.statusCode || 500,
    })
  },
  // Final transformation after `options.format` (defaults to no op)
  postFormat: null,
})
// Extend options with default values
const formatters = Object.assign({}, DEFAULT_FORMATTING_PIPELINE)

const formattingPipeline = _.compact([
  formatters.preFormat,
  formatters.format,
  formatters.postFormat,
])

/**
 * Apply all ordered formatting functions to original error.
 * @param  err The thrown error.
 * @return     The JSON serializable formatted object.
 */
export function formatError(err: unknown): Formatted {
  return formattingPipeline.reduce(
    (acum, formatter) => formatter(err as ErrorLike, acum),
    {},
  )
}
