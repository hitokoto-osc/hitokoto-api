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
    // ES modules: Node's globals without require, module, exports and
    // __dirname, so CommonJS left in a converted file is an error
    files: ['**/*.mjs', '**/*.ts', '**/*.mts'],
    languageOptions: {
      sourceType: 'module',
      globals: { ...globals.nodeBuiltin },
    },
    rules: {
      // no-undef is off for TypeScript, and @types/node declares these
      'no-restricted-globals': [
        'error',
        ...['require', 'module', 'exports', '__dirname', '__filename'].map(
          (name) => ({ name, message: 'CommonJS in an ES module' }),
        ),
      ],
    },
  },
  prettierRecommended,
]
