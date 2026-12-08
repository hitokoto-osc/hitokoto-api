import neostandard from 'neostandard'
import prettierRecommended from 'eslint-plugin-prettier/recommended'
import globals from 'globals'

// standard rules (neostandard is its flat-config successor) without the
// style rules, which Prettier owns, as with the old .eslintrc.js
export default [
  {
    ignores: [
      '**/coverage/',
      '**/dist/',
      '**/data/',
      'packages/test-fixtures/bundle/',
    ],
  },
  // ts: also .ts / .mts files, through typescript-eslint
  ...neostandard({ noStyle: true, ts: true }),
  {
    files: ['**/*.js', '**/*.cjs'],
    languageOptions: {
      sourceType: 'commonjs',
      globals: { ...globals.node },
    },
  },
  {
    files: ['**/*.mjs', '**/*.ts', '**/*.mts'],
    languageOptions: {
      sourceType: 'module',
      globals: { ...globals.node },
    },
  },
  prettierRecommended,
]
