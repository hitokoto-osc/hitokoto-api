module.exports = {
  root: true,
  extends: ['standard', 'plugin:prettier/recommended'],
  plugins: ['prettier'],
  parserOptions: {
    ecmaVersion: 'latest',
    sourceType: 'script',
  },
  env: {
    commonjs: true,
    es2022: true,
    node: true,
  },
  overrides: [
    {
      files: ['**/*.mjs'],
      parserOptions: { sourceType: 'module' },
    },
  ],
  rules: {
    'prettier/prettier': ['error'],
  },
}
