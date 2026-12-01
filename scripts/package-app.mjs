import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { delimiter, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const isWindows = process.platform === 'win32';
const binaryName = isWindows ? 'pingledger.exe' : 'pingledger';
const cargoExecutable = isWindows ? 'cargo.exe' : 'cargo';

/**
 * tauri build 会调用 cargo/rustc。部分终端（或 CI）没有把 ~/.cargo/bin 放进 PATH，
 * 这里先探测 PATH，找不到再回退到 rustup 的默认安装目录。
 */
function resolveCargo() {
  if (spawnSync(cargoExecutable, ['--version'], { stdio: 'ignore' }).status === 0) {
    return { found: true, directory: null };
  }

  const candidates = [];
  if (process.env.CARGO_HOME) {
    candidates.push(join(process.env.CARGO_HOME, 'bin'));
  }
  candidates.push(join(homedir(), '.cargo', 'bin'));

  const directory = candidates.find((candidate) => existsSync(join(candidate, cargoExecutable)));
  return { found: Boolean(directory), directory: directory ?? null };
}

const cargo = resolveCargo();
if (!cargo.found) {
  console.error('[build:app] 找不到 cargo，请先安装 Rust，或把 %USERPROFILE%\\.cargo\\bin 加入 PATH。');
  process.exit(1);
}

const cli = join(root, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
if (!existsSync(cli)) {
  console.error('[build:app] 找不到 @tauri-apps/cli，请先执行 npm install。');
  process.exit(1);
}

console.log('[build:app] 1/2 构建前端并编译 release 可执行文件（tauri build --no-bundle）');
const build = spawnSync(process.execPath, [cli, 'build', '--no-bundle'], {
  cwd: root,
  stdio: 'inherit',
  env: {
    ...process.env,
    PATH: cargo.directory
      ? `${cargo.directory}${delimiter}${process.env.PATH ?? ''}`
      : process.env.PATH,
  },
});
if (build.status !== 0) {
  process.exit(build.status ?? 1);
}

const built = join(root, 'src-tauri', 'target', 'release', binaryName);
if (!existsSync(built)) {
  console.error(`[build:app] 构建结束但没找到产物：${built}`);
  process.exit(1);
}

const outputDirectory = join(root, 'release');
mkdirSync(outputDirectory, { recursive: true });
const target = join(outputDirectory, binaryName);
try {
  copyFileSync(built, target);
} catch (error) {
  if (error.code === 'EBUSY' || error.code === 'EPERM' || error.code === 'EACCES') {
    console.error('[build:app] release/pingledger.exe 正在被占用，无法覆盖。请先从托盘退出 PingLedger 后重试。');
    process.exit(1);
  }
  throw error;
}

const megabytes = (statSync(target).size / 1024 / 1024).toFixed(1);
console.log('[build:app] 2/2 完成：' + target + '（' + megabytes + ' MB）');
console.log('[build:app] 单个 exe 可直接运行；发布 ZIP 用 npm run package:zip 生成。首次运行会在 exe 同级创建 data/pingledger.db。');
