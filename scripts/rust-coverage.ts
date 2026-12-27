/// <reference types="node" />
import { mkdir } from "node:fs/promises"
import { delimiter, dirname, join } from "node:path"
import { rewriteLcovFile } from "./rewrite-lcov-paths.ts"
import { rustTarget } from "./rust-target.ts"
import {
  WORKSPACE_ROOT,
  captureCommand,
  cargoExecutable,
  runCommand,
  runTask
} from "./task-process.ts"

export async function runRustCoverage(
  {
    target,
    workspace = WORKSPACE_ROOT,
    env = process.env
  }: {
    target: string
    workspace?: string
    env?: NodeJS.ProcessEnv
  },
  run = runCommand
): Promise<void> {
  const report = join(workspace, "coverage", "rust", "lcov.info")
  await mkdir(dirname(report), { recursive: true })
  await run(
    cargoExecutable(env),
    [
      "llvm-cov",
      "--locked",
      "--workspace",
      "--features",
      "heron-audio-engine/bench-internals",
      "--target",
      target,
      "--ignore-filename-regex",
      "(/|^)third_party/",
      "--lcov",
      "--output-path",
      report
    ],
    {
      cwd: workspace,
      env: { ...env, CARGO_LLVM_COV_TARGET_DIR: join(workspace, "target-coverage") }
    }
  )
  await rewriteLcovFile(report, workspace)
}

async function main(): Promise<void> {
  if (process.argv.length !== 2) throw new Error("Usage: node scripts/rust-coverage.ts")
  const env = { ...process.env }
  if (process.platform === "win32") {
    // Cargo needs the actual installed binary on PATH, not mise's shell shim.
    const llvmCov = (await captureCommand("mise", ["which", "cargo-llvm-cov"])).trim()
    const pathKey = Object.keys(env).find((key) => key.toUpperCase() === "PATH") ?? "PATH"
    env[pathKey] = `${dirname(llvmCov)}${delimiter}${env[pathKey] ?? ""}`
  }
  await runRustCoverage({ target: await rustTarget({ env }), env })
}

if (import.meta.main) await runTask(main)
