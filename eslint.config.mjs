import neostandard from 'neostandard'
import prettierRecommended from 'eslint-plugin-prettier/recommended'
import globals from 'globals'

// standard rules (neostandard is its flat-config successor) without the
// style rules, which Prettier owns, as with the old .eslintrc.js
export default [
  {
    ignores: ['**/coverage/', '**/dist/', '**/data/', '**/test/fixtures/'],
  },
  ...neostandard({ noStyle: true }),
  {
    files: ['**/*.js', '**/*.cjs'],
    languageOptions: {
      sourceType: 'commonjs',
      globals: { ...globals.node },
    },
  },
  {
    files: ['**/*.mjs'],
    languageOptions: {
      sourceType: 'module',
      globals: { ...globals.node },
    },
  },
  prettierRecommended,
]
