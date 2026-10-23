import { execSync } from 'node:child_process'
import { resolve } from 'node:path'

/** Build the headless LAN host used by lan.spec.ts. */
export default function globalSetup() {
  execSync('cargo build --release -q -p pc-server', { cwd: resolve(process.cwd(), '../..'), stdio: 'inherit' })
}
