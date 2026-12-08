// Before anything else: the environment check, the config and the logger.
import fs from 'node:fs'
import path from 'node:path'
import chalk from 'chalk'
import yaml from 'js-yaml'
import nconf from 'nconf'
import nconfYaml from 'nconf-yaml'
import semver from 'semver'
import { DEFAULTS as SENTENCES_DEFAULTS } from '@hitokoto/sentence-store'
import pkg from '../package.json' with { type: 'json' }
import logging, { SetupLogger } from './logger.ts'
import { DATA_DIR, asset } from './paths.ts'

const dirname = path.join(import.meta.dirname, '../')

export async function checkProgramUpdates() {
  const { logger } = logging
  logger.verbose('[core.selfCheck] start self update checking...')
  try {
    const response = await fetch(
      'https://api.github.com/repos/hitokoto-osc/hitokoto-api/releases/latest',
      {
        headers: { Accept: 'application/vnd.github+json' },
        signal: AbortSignal.timeout(15000),
      },
    )
    if (response.status !== 200) {
      logger.error(
        `[core.selfCheck] can't fetch latest program version information. API returns ${chalk.yellow(
          response.status,
        )}`,
      )
      return
    }
    const { tag_name: latestVersion } = (await response.json()) as {
      tag_name: string
    }
    const latest = semver.clean(latestVersion) ?? latestVersion
    if (semver.gt(latest, pkg.version)) {
      logger.warn(
        chalk.yellowBright(
          `[core.selfCheck] your program instance(${chalk.blue(
            'v' + pkg.version,
          )}) is outdated, current latest version is ${chalk.red(
            latestVersion,
          )}, please consider to update. `,
        ),
      )
    } else if (semver.lt(latest, pkg.version)) {
      logger.warn(
        chalk.yellowBright(
          `[core.selfCheck] your running program instance(${chalk.blue(
            'v' + pkg.version,
          )}) is greater than latest version: ${chalk.red(
            latestVersion,
          )}. It might be a experimental version, please NOT use it in production.`,
        ),
      )
    } else {
      logger.verbose('[core.selfCheck] your running instance is up-to-dated.')
    }
  } catch (err) {
    logger.error(chalk.red((err as Error).stack))
    logger.warn(
      chalk.yellow(
        "[core.selfCheck] we can't check the latest version now, skipping this step.",
      ),
    )
  }
}

async function setupWinston() {
  await SetupLogger()
}

type Next = () => unknown

function loadConfig(
  configFile: string,
  next: Next | undefined,
  isChild = false,
  isDev = false,
) {
  // convert old config
  const oldConfigFile = path.join(DATA_DIR, 'config.json')
  if (fs.existsSync(oldConfigFile)) {
    const c = JSON.parse(fs.readFileSync(oldConfigFile, 'utf8'))
    fs.writeFileSync(configFile, yaml.dump(c), 'utf-8')
    fs.unlinkSync(oldConfigFile)
  }

  // check config file while running at docker
  if (!fs.existsSync(configFile)) {
    fs.mkdirSync(path.dirname(configFile), { recursive: true })
    fs.writeFileSync(configFile, fs.readFileSync(asset('config.example.yml')))
  }

  nconf
    .use('memory')
    .env({
      separator: '.',
      lowerCase: true,
      parseValues: true,
    })
    .argv()
    .file({
      file: configFile,
      format: nconfYaml,
    })
    .defaults({
      name: 'hitokoto',
      base_dir: dirname,
      version: pkg.version,
      url: 'https://v1.hitokoto.cn',
      api_name: 'undefined',
      server: {
        host: '127.0.0.1',
        port: 8000,
        compress_body: true,
        accept: 'primary',
      },
      sentences: SENTENCES_DEFAULTS,
      cache: {
        memory_max_entries: 1000,
        memory_max_bytes: 32 * 1024 * 1024,
      },
      workers: 0,
      extensions: {
        netease: true,
      },
      requests: {
        enabled: true,
        save_interval_ms: 10000,
        hosts: [
          'v1.hitokoto.cn',
          'international.v1.hitokoto.cn',
          'api.a632079.me',
          'api.hitokoto.cn',
          'sslapi.hitokoto.cn',
        ],
      },
      telemetry: {
        performance: true,
        error: true,
        usage: true,
        debug: false,
      },
    })
  nconf.set('config_file', configFile)
  nconf.set('dev', isDev)
  if (next && typeof next === 'function') {
    doNext({
      next,
      isChild,
      configFile,
    }).catch((err) => {
      logging.logger.error(err)
      process.exit(1)
    })
  }
}

function doNext(opts: { configFile: string; next: Next; isChild: boolean }) {
  const { configFile, next, isChild } = opts
  return Promise.resolve(next()).then(() => {
    // Print logger
    if (!isChild) {
      logging.logger.verbose(
        '[prestart] * using configuration stored in: %s',
        configFile,
      )
    }
  })
}

function printCopyright() {
  const date = new Date()
  console.log(
    chalk.bgBlue(
      chalk.black(
        ' hitokoto v' +
          pkg.version +
          ' © ' +
          date.getFullYear() +
          ' All Rights Reserved. ',
      ),
    ) +
      '   ' +
      chalk.bgRed(chalk.black(' Powered by teng-koa ')),
  )
  console.log('')
  console.log(
    chalk.bgCyan(
      chalk.black(
        ' 我们一路奋战，不是为了改变世界，而是为了不让世界改变我们。 ',
      ),
    ),
  )
}

function checkNodeVersion() {
  if (!semver.satisfies(process.versions.node, pkg.engines.node)) {
    console.log(
      '[env_check] ' +
        chalk.white('Node.js 版本过旧，无法启动。要求版本为： ') +
        chalk.blue(pkg.engines.node),
    )
    process.exit(1)
  }
}

export function check() {
  checkNodeVersion()
}

export function load(
  configFile?: string | null,
  isChild = false,
  isDev = false,
) {
  const file = configFile || path.join(DATA_DIR, 'config.yml')
  if (!isChild) printCopyright()
  loadConfig(file, setupWinston, isChild, isDev)
}

/** Load the config, then set up the logger it asks for. */
export async function loadAsync(
  configFile?: string | null,
  isChild = false,
  isDev = false,
) {
  const file = configFile || path.join(DATA_DIR, 'config.yml')
  if (!isChild) printCopyright()
  loadConfig(file, undefined, isChild, isDev)
  await doNext({
    configFile: file,
    isChild,
    next: setupWinston,
  })
}
