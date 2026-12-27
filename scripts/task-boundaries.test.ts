import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import { mkdtempSync, rmSync } from "node:fs"
import { readFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import test, { type TestContext } from "node:test"
import { stripVTControlCharacters } from "node:util"
import { summarizeSccache } from "./ci-sccache-report.ts"

const workspaceRoot = resolve(import.meta.dirname, "..")

await test("sccache diagnostics report failed writes without exposing authenticated URLs", () => {
  const { summary, errors } = summarizeSccache(
    {
      stats: {
        cache_hits: { counts: { Rust: 157, "C/C++": 1 } },
        cache_misses: { counts: { Rust: 873, "C/C++": 4 } },
        cache_writes: 0,
        cache_write_errors: 877,
        cache_read_errors: 0
      }
    },
    "429 Too Many Requests https://cache.example/?token=private-runner-token",
    false
  )
  assert.equal(errors, 877)
  assert.match(summary, /15\.3%/u)
  assert.match(summary, /rate limiting/u)
  assert.doesNotMatch(summary, /private-runner-token|https:\/\//u)
})

await test("read-only sccache misses are not reported as write failures", () => {
  const { summary, errors } = summarizeSccache(
    {
      stats: {
        cache_hits: { counts: {} },
        cache_misses: { counts: { Rust: 20 } },
        cache_writes: 0,
        cache_write_errors: 0,
        cache_read_errors: 0
      }
    },
    "",
    true
  )
  assert.equal(errors, 0)
  assert.match(summary, /READ_ONLY/u)
  assert.match(summary, /0\.0%/u)
})

await test("local sccache fallback is reported without shared GHA mode labels", () => {
  const { summary, errors } = summarizeSccache(
    {
      stats: {
        cache_hits: { counts: { Rust: 2 } },
        cache_misses: { counts: { Rust: 3 } },
        cache_writes: 3,
        cache_write_errors: 0,
        cache_read_errors: 0
      }
    },
    "",
    true,
    false
  )
  assert.equal(errors, 0)
  assert.match(summary, /Local sccache fallback/u)
  assert.match(summary, /job-local disk cache/u)
  assert.doesNotMatch(summary, /READ_ONLY|READ_WRITE/u)
})

const packageManifests = ["package.json", "docs/package.json"]

await test("pnpm scripts remain JavaScript ecosystem leaf tasks", async () => {
  const violations: string[] = []
  const forbidden =
    /\b(?:cargo|rustc|rustup|mise)\b|scripts\/(?:cargo-host|native-build|rust-target|rust-coverage)\.ts/u

  for (const manifest of packageManifests) {
    const source = await readFile(resolve(workspaceRoot, manifest), "utf8")
    const parsed = JSON.parse(source) as { scripts?: Record<string, string> }
    for (const [name, command] of Object.entries(parsed.scripts ?? {})) {
      if (forbidden.test(command)) violations.push(`${manifest}#${name}: ${command}`)
    }
  }

  assert.deepEqual(violations, [])
})

await test("GitHub workflows use mise for repository task execution", async () => {
  const workflows = [
    ".github/workflows/native-desktop.yml",
    ".github/workflows/publish.yml",
    ".github/workflows/ci.yml",
    ".github/workflows/test.yml"
  ]
  const forbidden = [
    "pnpm test:js",
    "pnpm docs:build",
    "pnpm ${{ matrix.check-script }}",
    "cargo build"
  ]
  const violations: string[] = []

  for (const workflow of workflows) {
    const source = await readFile(resolve(workspaceRoot, workflow), "utf8")
    for (const command of forbidden) {
      if (source.includes(command)) violations.push(`${workflow}: ${command}`)
    }
  }

  assert.deepEqual(violations, [])
})

await test("large environment caches save only from main and tag refs", async () => {
  const source = await readFile(
    resolve(workspaceRoot, ".github/actions/setup-build/action.yml"),
    "utf8"
  )
  // The self-saving `actions/cache` form writes a merge-ref copy on every pull
  // request. Those copies spend the repository's 10 GB cache quota and evict the
  // sccache objects that make repeat compiler-cache hits possible.
  assert.doesNotMatch(source, /uses: actions\/cache@/u)
  const steps = source.split(/\n {4}- name: /u).slice(1)
  const saveSteps = steps.filter((step) => step.startsWith("Save "))
  assert.deepEqual(
    saveSteps.map((step) => step.split("\n", 1)[0]),
    ["Save Cargo downloads", "Save pnpm store"]
  )
  for (const step of saveSteps) {
    assert.match(step, /github\.ref == 'refs\/heads\/main'/u)
    assert.match(step, /startsWith\(github\.ref, 'refs\/tags\/'\)/u)
    assert.match(step, /steps\.[a-z-]+\.outputs\.cache-primary-key/u)
  }
  const toolchain = steps.find((step) => step.startsWith("Install locked toolchain"))
  assert.ok(toolchain, "missing the locked toolchain step")
  assert.match(toolchain, /cache_save: \$\{\{ .*github\.ref == 'refs\/heads\/main'/u)
})

function previewTask(context: TestContext, task: string): string {
  const scratch = mkdtempSync(join(tmpdir(), "heron-task-graph-"))
  context.after(() => rmSync(scratch, { recursive: true, force: true }))
  const preview = spawnSync("mise", ["run", "--dry-run", "--force", task], {
    cwd: workspaceRoot,
    env: {
      ...process.env,
      MISE_STATE_DIR: join(scratch, "state"),
      MISE_CACHE_DIR: join(scratch, "cache"),
      MISE_TRUSTED_CONFIG_PATHS: workspaceRoot,
      COLUMNS: "500"
    },
    encoding: "utf8"
  })
  assert.equal(preview.status, 0, preview.stderr)
  return stripVTControlCharacters(`${preview.stdout}\n${preview.stderr}`)
}

await test("default desktop tasks stage the NSH host with the locked plugin suite", (context) => {
  for (const task of ["dev", "build", "pack", "package"]) {
    const commands = previewTask(context, task)
    assert.match(commands, /pnpm plugins:prepare/u, task)
    if (task === "dev") assert.match(commands, /cargo run -p heron-native-desktop/u)
    else assert.equal(commands.match(/native-build\.ts build --profile release/gu)?.length, 1)
    if (task === "pack") assert.match(commands, /cmake --install .*release\/native\/unpacked/u)
    if (task === "package") assert.match(commands, /cpack --config target\/native-package\//u)
  }
})

await test("format and script checks do not build native artifacts; Rust checks do not install JS", (context) => {
  for (const task of [
    "format-check",
    "js:check:configs",
    "check-fast",
    "rust:test",
    "rust:bench:check"
  ]) {
    const commands = previewTask(context, task)
    assert.doesNotMatch(commands, /native-build\.ts/u, task)
    if (["check-fast", "rust:test", "rust:bench:check"].includes(task)) {
      assert.doesNotMatch(commands, /pnpm install/u, task)
    }
  }
})

await test("full checks validate the embedded TSX and run workspace tests once", (context) => {
  const commands = previewTask(context, "check")
  assert.match(commands, /emit_ui_types/u)
  assert.match(commands, /nsh check crates\/native-desktop\/ui/u)
  assert.equal(commands.match(/cargo-host\.ts test --locked --workspace/gu)?.length, 1)
  assert.match(commands, /pnpm test:js/u)
  assert.match(commands, /pnpm docs:build/u)
})
