/// <reference types="node" />
import assert from "node:assert/strict"
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import test from "node:test"
import { runRustCoverage } from "./rust-coverage.ts"

await test("coverage runs the workspace on the host target and stages portable LCOV paths", async (t) => {
  const workspace = await mkdtemp(join(tmpdir(), "heron-coverage-"))
  t.after(() => rm(workspace, { recursive: true, force: true }))
  const target = "x86_64-pc-windows-msvc"
  const env = { CARGO: "selected-cargo", CARGO_TARGET_DIR: "custom-target" }
  const report = join(workspace, "coverage", "rust", "lcov.info")
  await runRustCoverage({ workspace, target, env }, async (command, args, options) => {
    assert.equal(command, env.CARGO)
    assert.equal(options?.cwd, workspace)
    assert.equal(options?.env?.CARGO_LLVM_COV_TARGET_DIR, join(workspace, "target-coverage"))
    assert.equal(args[0], "llvm-cov")
    assert.ok(args.includes("--workspace"))
    assert.equal(args[args.indexOf("--target") + 1], target)
    assert.equal(args[args.indexOf("--features") + 1], "heron-audio-engine/bench-internals")
    assert.equal(args[args.indexOf("--output-path") + 1], report)
    await writeFile(report, `SF:${join(workspace, "crates/native-desktop/src/app.rs")}\nDA:7,1\n`)
  })
  assert.equal(await readFile(report, "utf8"), "SF:crates/native-desktop/src/app.rs\nDA:7,1\n")
})
