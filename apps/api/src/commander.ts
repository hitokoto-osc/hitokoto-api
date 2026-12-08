import { program } from 'commander'
import pkg from '../package.json' with { type: 'json' }

export interface Options {
  config_file?: string
  dev?: boolean
}

/** Parse the command line of the primary. */
export function parse() {
  program
    .name('node')
    .usage('core [options]')
    .option('-c, --config_file <string>', '指定配置文件路径')
    .option('-D, --dev', '开发者模式')
    .version(pkg.version, '-v, --version', '查看程序版本号')
    .helpOption('-h, --help', '查看程序指令帮助')

  program.on('--help', () => {
    console.log('')
    console.log('你可以像这样启动示例：')
    console.log('  $ pnpm start')
  })
  program.parse(process.argv)
  const opts = program.opts<Options>()
  return { program, opts }
}
