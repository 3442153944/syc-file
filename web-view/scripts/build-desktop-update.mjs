// 保留已有 pnpm 调用入口，安装包统一由原生桌面构建脚本生成。
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const script = fileURLToPath(new URL('../../desktop/scripts/build-update.py', import.meta.url))
const python = process.platform === 'win32' ? 'python' : 'python3'
const result = spawnSync(python, [script, ...process.argv.slice(2)], { stdio: 'inherit' })
if (result.error) throw result.error
process.exitCode = result.status ?? 1
