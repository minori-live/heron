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

await test("macOS packaging has a single task definition and builds each artifact once", async (context) => {
  const scratch = mkdtempSync(join(tmpdir(), "heron-task-graph-"))
  context.after(() => rmSync(scratch, { recursive: true, force: true }))
  const env = {
    ...process.env,
    MISE_STATE_DIR: join(scratch, "state"),
    MISE_CACHE_DIR: join(scratch, "cache"),
    MISE_TRUSTED_CONFIG_PATHS: workspaceRoot,
    CLICOLOR_FORCE: "1",
    NO_COLOR: undefined,
    COLUMNS: "300"
  }
  for (const [task, config] of [
    ["ci:package:macos-universal", "electron-builder.universal.yml"],
    ["ci:package:macos-universal-release", "electron-builder.release.yml"]
  ] as const) {
    const info = spawnSync("mise", ["tasks", "info", task, "--json"], {
      cwd: workspaceRoot,
      env,
      encoding: "utf8"
    })
    assert.equal(info.status, 0, info.stderr)
    const parsed = JSON.parse(info.stdout) as { config_sources: string[] }
    assert.equal(parsed.config_sources.length, 1, `${task} merges multiple task definitions`)

    const preview = spawnSync("mise", ["run", "--dry-run", "--force", task], {
      cwd: workspaceRoot,
      env,
      encoding: "utf8"
    })
    assert.equal(preview.status, 0, preview.stderr)
    // CI may color the dry run, including a reset attached to the final flag.
    const commands = stripVTControlCharacters(`${preview.stdout}\n${preview.stderr}`)
    assert.equal(commands.match(/napi build --platform --release --target /gu)?.length, 2)
    assert.equal(commands.match(/napi universalize/gu)?.length, 1)
    assert.equal(
      commands.match(/node scripts\/native-build\.ts universal-macos --profile release/gu)?.length,
      1
    )
    assert.equal(commands.match(/pnpm build:desktop/gu)?.length, 1)
    const distCommands = [...commands.matchAll(/pnpm --filter @heron\/desktop dist\b([^\r\n]*)/gu)]
    assert.equal(distCommands.length, 1)
    const distArgs = distCommands[0]?.[1]
    assert.ok(distArgs, "Expected packaging arguments on the dist invocation")
    const args = distArgs.trim().split(/\s+/u)
    const configIndex = args.indexOf("--config")
    assert.notEqual(configIndex, -1)
    assert.equal(args[configIndex + 1], config)
    assert.ok(args.includes("--universal"))
  }
  const packageScript = await readFile(
    join(workspaceRoot, "apps/desktop/scripts/package-desktop.ts"),
    "utf8"
  )
  assert.equal(packageScript.match(/require\.resolve\("electron-builder\/cli\.js"\)/gu)?.length, 1)
})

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

const packageManifests = [
  "package.json",
  "apps/design-system/package.json",
  "apps/desktop/package.json",
  "apps/desktop/scripts/vst3-editor-smoke-app/package.json",
  "crates/dsp-node/package.json",
  "docs/package.json",
  "packages/contracts/package.json",
  "packages/project-db/package.json",
  "packages/project-model/package.json",
  "packages/ui/package.json"
]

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
    ".github/workflows/build.yml",
    ".github/workflows/ci.yml",
    ".github/workflows/test.yml"
  ]
  const forbidden = [
    "pnpm build:native",
    "pnpm docs:build",
    "pnpm ${{ matrix.check-script }}",
    "cargo build",
    "cargo truce build",
    "exec electron-builder"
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
    ["Save Cargo downloads", "Save pnpm store", "Save Electron downloads"]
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

await test("format and script checks do not build native artifacts; Rust checks do not install JS", (context) => {
  for (const task of [
    "format-check",
    "js:check:configs",
    "check-fast",
    "rust:test",
    "check:bench"
  ]) {
    const commands = previewTask(context, task)
    assert.doesNotMatch(commands, /napi build|dsp-node build|native-build\.ts/u, task)
    if (["check-fast", "rust:test", "check:bench"].includes(task)) {
      assert.doesNotMatch(commands, /pnpm install/u, task)
    }
  }
})

await test("full checks share one addon build and order Cargo work", (context) => {
  const commands = previewTask(context, "check")
  assert.equal(commands.match(/pnpm --filter @heron\/dsp-node build:debug/gu)?.length, 1)
  const position = (command: string) => {
    const index = commands.indexOf(command)
    assert.notEqual(index, -1, `Missing ${command}`)
    return index
  }
  assert.ok(position("pnpm format:check") < position("[codegen:wire-types]"))
  assert.ok(position("[codegen:wire-types:check]") < position("cargo-host.ts clippy"))
  assert.ok(position("cargo-host.ts clippy") < position("cargo-host.ts test"))
  assert.ok(position("cargo-host.ts test") < position("cargo-host.ts bench"))
})

await test("Linux coverage, static checks, and Electron e2e keep separate build graphs", async (context) => {
  const workflow = await readFile(resolve(workspaceRoot, ".github/workflows/test.yml"), "utf8")
  assert.match(workflow, /^ {2}static:/mu)
  assert.match(workflow, /^ {2}e2e:/mu)
  const coverage = previewTask(context, "ci:check:coverage")
  assert.match(coverage, /rust-coverage\.ts ci/u)
  assert.doesNotMatch(coverage, /dsp-node build|cargo-host\.ts|pnpm lint|pnpm design:/u)
  const checks = previewTask(context, "ci:check:static")
  assert.equal(checks.match(/pnpm --filter @heron\/dsp-node build:debug/gu)?.length, 1)
  assert.match(checks, /cargo-host\.ts clippy/u)
  assert.match(checks, /cargo-host\.ts bench[^\n]*--no-run/u)
  assert.match(checks, /pnpm design:test/u)
  assert.match(checks, /pnpm design:build/u)
})

await test("universal macOS packaging includes only the universal DSP binding", async () => {
  const universalConfig = await readFile(
    resolve(workspaceRoot, "apps/desktop/electron-builder.universal.yml"),
    "utf8"
  )
  const releaseConfig = await readFile(
    resolve(workspaceRoot, "apps/desktop/electron-builder.release.yml"),
    "utf8"
  )
  assert.match(universalConfig, /extends: \.\/electron-builder\.yml/u)
  assert.match(universalConfig, /\*\.darwin-arm64\.node/u)
  assert.match(universalConfig, /\*\.darwin-x64\.node/u)
  assert.match(releaseConfig, /extends: \.\/electron-builder\.universal\.yml/u)
})
